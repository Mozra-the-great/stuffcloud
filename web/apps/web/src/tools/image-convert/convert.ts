import type { TaskContext } from '@stuffcloud/tools';
import { sniffAnyImage } from '../../images/avif.ts';
import { attachExif } from '../../images/attach-exif.ts';
import type { Credits } from '../../images/credits.ts';
import { writeExifCredits } from '../../images/exif-credits.ts';
import { checkHeader, shownSize } from '../../images/header.ts';
import { imageIssueOf } from '../../images/issues.ts';
import type { OutputFormat } from '../../images/formats.ts';
import { readCredits } from '../../images/read-credits.ts';
import { stripMetadata } from '../../images/strip.ts';
import type { Raster } from '../../images/raster.ts';
import { crc32 } from '../../pdf/crc32.ts';
import { compareRasters } from './compare.ts';
import {
  CONVERT_FORMAT_INFO,
  sameConvertFormat,
  type ConvertFormat,
  type InputFormat,
} from './formats.ts';
import { fitsAvif, fitsOptimiser } from './limits.ts';
import type {
  Comparison,
  ConvertInput,
  ConvertIssue,
  ConvertOutput,
  ConvertSettings,
  InspectInput,
  InspectOutput,
} from './types.ts';

/**
 * What the worker does: reads what a file is (`inspect`) and converts it (`convert`). The
 * browser's part (decoding, and saving PNG, JPEG and WebP) and the two WebAssembly codecs (AVIF,
 * the PNG optimiser) come in through `ConvertDeps`; everything between is code on a `Raster`, so
 * the jobs run in unit tests unchanged.
 *
 * Metadata never gets into the result by itself: the file is decoded to pixels and the encoders are given
 * pixels and nothing else. EXIF (camera, time, GPS position), XMP, comments and colour profiles
 * stay behind. The decoder has turned a picture that was stored sideways upright and converted its
 * colours to sRGB before that, so the result shows what the original showed (ADR 0021). When the visitor
 * asked to keep the author or the copyright notice, these texts are read from the original and written into
 * a new block of the finished file (ADR 0028); nothing else of the original is looked at.
 */

export interface ConvertDeps {
  /** Decodes a file the way the browser shows it (the EXIF turn applied, colours in sRGB); throws when it cannot. */
  readonly decode: (file: Blob) => Promise<Raster>;
  /** Saves pixels as PNG, JPEG or WebP; a format without transparency gets them laid on white. */
  readonly encode: (raster: Raster, format: OutputFormat, quality: number) => Promise<Blob>;
  /** Saves pixels as AVIF (quality 1 to 100). */
  readonly encodeAvif: (raster: Raster, quality: number) => Promise<Uint8Array<ArrayBuffer>>;
  /** Rewrites a PNG file with the same pixels and fewer bytes. */
  readonly optimisePng: (png: Uint8Array) => Promise<Uint8Array<ArrayBuffer>>;
}

/** Reads a file's header and reports what the picture is, as it will be shown. */
export async function inspectFile(input: InspectInput): Promise<InspectOutput> {
  try {
    const checked = await checkHeader(input.file, sniffAnyImage);
    if (!checked.ok) {
      return { kind: 'inspect', ok: false, issue: checked.issue };
    }
    return { kind: 'inspect', ok: true, format: checked.info.format, ...shownSize(checked.info) };
  } catch (error: unknown) {
    return { kind: 'inspect', ok: false, issue: imageIssueOf(error) };
  }
}

/** The format a file is saved as. */
export function targetFormat(settings: ConvertSettings, input: InputFormat): ConvertFormat {
  return settings.format === 'same' ? sameConvertFormat(input) : settings.format;
}

/** Why a picture of this size cannot go to the WebAssembly codec the settings ask for (their memory is the limit), or `undefined`. */
function codecRefusal(
  format: ConvertFormat,
  settings: ConvertSettings,
  width: number,
  height: number,
): ConvertIssue | undefined {
  if (format === 'avif' && !fitsAvif(width, height)) {
    return 'avif-too-large';
  }
  if (format === 'png' && settings.optimisePng && !fitsOptimiser(width, height)) {
    return 'optimise-too-large';
  }
  return undefined;
}

/** The bytes of the result, the picture and nothing else. */
async function save(
  raster: Raster,
  format: ConvertFormat,
  settings: ConvertSettings,
  deps: ConvertDeps,
): Promise<Uint8Array<ArrayBuffer>> {
  if (format === 'avif') {
    return deps.encodeAvif(raster, settings.quality);
  }
  const saved = await deps.encode(raster, format, settings.quality);
  const written = new Uint8Array(await saved.arrayBuffer());
  // Only a PNG goes through the optimiser. It never makes a file larger on purpose; if it did, the browser's file is the result.
  const optimised =
    format === 'png' && settings.optimisePng ? await deps.optimisePng(written) : written;
  const smaller = optimised.length < written.length ? optimised : written;
  // Whatever the browser's encoder or the optimiser wrote besides the pixels goes (ADR 0021).
  return stripMetadata(smaller, format);
}

/** What the visitor wants to keep of the original; its bytes are only read when there is something to look for. */
async function creditsToKeep(
  file: Blob,
  format: InputFormat,
  { keep }: ConvertSettings,
): Promise<Credits> {
  return keep.author || keep.copyright
    ? readCredits(new Uint8Array(await file.arrayBuffer()), format, keep)
    : {};
}

/** Reads the result back and compares it with what the encoder was given; a result that cannot be read back has no comparison. */
async function compare(
  raster: Raster,
  saved: Blob,
  maxSide: number,
  deps: ConvertDeps,
): Promise<Comparison | undefined> {
  // Stryker disable BlockStatement: the empty form of the `catch` block below is equivalent to it (it too leaves the function with `undefined`); the directive covers this function and no more (restored after it).
  try {
    return compareRasters(raster, await deps.decode(saved), maxSide);
  } catch {
    return undefined;
  }
}

// Stryker restore BlockStatement
/** Converts a file and reports progress in three steps: read, saved, compared. */
export async function convertFile(
  input: ConvertInput,
  deps: ConvertDeps,
  { progress }: Pick<TaskContext, 'progress'>,
): Promise<ConvertOutput> {
  const { settings } = input;
  try {
    const checked = await checkHeader(input.file, sniffAnyImage);
    if (!checked.ok) {
      return { kind: 'convert', ok: false, issue: checked.issue };
    }
    const format = targetFormat(settings, checked.info.format);
    const shown = shownSize(checked.info);
    // The memory the two WebAssembly codecs need is known from the header: refuse before anything is decoded.
    const early = codecRefusal(format, settings, shown.width, shown.height);
    if (early !== undefined) {
      return { kind: 'convert', ok: false, issue: early };
    }
    const raster = await deps.decode(input.file);
    // A file can look smaller than it is (an AVIF sequence names one size and the browser decodes another): the pixels are counted again.
    const late = codecRefusal(format, settings, raster.width, raster.height);
    if (late !== undefined) {
      return { kind: 'convert', ok: false, issue: late };
    }
    progress(1, 3);
    const picture = await save(raster, format, settings, deps);
    const kept = await creditsToKeep(input.file, checked.info.format, settings);
    const exif = writeExifCredits(kept);
    const bytes = exif === undefined ? picture : attachExif(picture, format, exif, raster);
    const blob = new Blob([bytes], { type: CONVERT_FORMAT_INFO[format].mime });
    progress(2, 3);
    const sum = crc32(bytes);
    const comparison =
      input.compare === null ? undefined : await compare(raster, blob, input.compare, deps);
    progress(3, 3);
    return {
      kind: 'convert',
      ok: true,
      blob,
      format,
      width: raster.width,
      height: raster.height,
      crc32: sum,
      kept,
      comparison,
    };
  } catch (error: unknown) {
    return { kind: 'convert', ok: false, issue: imageIssueOf(error) };
  }
}
