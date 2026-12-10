import type { TaskContext } from '@stuffcloud/tools';
import { crc32 } from '../../pdf/crc32.ts';
import { sameFormat, type OutputFormat } from '../../images/formats.ts';
import { checkHeader, previewSize, shownSize } from '../../images/header.ts';
import { imageIssueOf } from '../../images/issues.ts';
import type { Raster } from '../../images/raster.ts';
import { resizeRaster } from '../../images/resample.ts';
import { sniffImage } from '../../images/sniff.ts';
import { orientedSize } from './geometry.ts';
import { fitsResult, resolveCrop, resolveSize, resultSize } from './plan.ts';
import { transformRaster } from './transform.ts';
import type {
  EditInput,
  EditIssue,
  EditOutput,
  EditSettings,
  InspectInput,
  InspectOutput,
  PreviewInput,
  PreviewOutput,
} from './types.ts';

/**
 * What the worker does: reads what a file is (`inspect`), makes a small copy of it for the page
 * (`preview`) and edits it (`edit`). The browser's part, decoding and saving, comes in through
 * `EditDeps`; everything between is pure code on a `Raster` (`transform.ts`, `resample.ts`), so the
 * jobs run in unit tests unchanged.
 */

export interface EditDeps {
  /** Decodes a file the way the browser shows it (the EXIF turn applied); throws when it cannot. */
  decode: (file: Blob) => Promise<Raster>;
  /** Saves pixels as a file; a format without transparency gets them laid on white. */
  encode: (raster: Raster, format: OutputFormat, quality: number) => Promise<Blob>;
}

/** The result of an edit would have more pixels than the memory guard allows. */
export class OutputTooLargeError extends Error {
  constructor() {
    super('the result has too many pixels to make');
    this.name = 'OutputTooLargeError';
  }
}

/** What a failure of decoding, changing or saving is called to the visitor. */
export function issueOf(error: unknown): EditIssue {
  return error instanceof OutputTooLargeError ? 'output-too-large' : imageIssueOf(error);
}

/** Reads a file's header and reports what the picture is, as it will be shown. */
export async function inspectFile(input: InspectInput): Promise<InspectOutput> {
  try {
    const checked = await checkHeader(input.file, sniffImage);
    if (!checked.ok) {
      return { kind: 'inspect', ok: false, issue: checked.issue };
    }
    return { kind: 'inspect', ok: true, format: checked.info.format, ...shownSize(checked.info) };
  } catch (error: unknown) {
    return { kind: 'inspect', ok: false, issue: issueOf(error) };
  }
}

/** A small copy of the picture, as the browser shows it, for the page to draw. */
export async function previewFile(input: PreviewInput, deps: EditDeps): Promise<PreviewOutput> {
  try {
    const checked = await checkHeader(input.file, sniffImage);
    if (!checked.ok) {
      return { kind: 'preview', ok: false, issue: checked.issue };
    }
    const source = await deps.decode(input.file);
    const small = previewSize(source.width, source.height, input.maxSide);
    return {
      kind: 'preview',
      ok: true,
      raster: resizeRaster(source, small.width, small.height),
      width: source.width,
      height: source.height,
    };
  } catch (error: unknown) {
    return { kind: 'preview', ok: false, issue: issueOf(error) };
  }
}

/** The picture turned, cropped and resized as the settings say. */
export function shape(source: Raster, settings: EditSettings): Raster {
  const shown = orientedSize(settings.orientation, source.width, source.height);
  const kept = resolveCrop(settings.crop, shown.width, shown.height);
  const size = resolveSize(settings.resize, kept.width, kept.height);
  if (!fitsResult(size)) {
    throw new OutputTooLargeError();
  }
  return resizeRaster(transformRaster(source, settings.orientation, kept), size.width, size.height);
}

/** Edits the picture of a file and saves it. Reports progress in three steps: read, changed, saved. */
export async function editFile(
  input: EditInput,
  deps: EditDeps,
  { progress }: Pick<TaskContext, 'progress'>,
): Promise<EditOutput> {
  const { settings } = input;
  try {
    const checked = await checkHeader(input.file, sniffImage);
    if (!checked.ok) {
      return { kind: 'edit', ok: false, issue: checked.issue };
    }
    // The size of the result is known from the header: a result that is too large fails before the picture is decoded.
    const shown = shownSize(checked.info);
    if (!fitsResult(resultSize(settings, shown.width, shown.height))) {
      return { kind: 'edit', ok: false, issue: 'output-too-large' };
    }
    const decoded = await deps.decode(input.file);
    progress(1, 3);
    const shaped = shape(decoded, settings);
    progress(2, 3);
    const format = settings.format === 'same' ? sameFormat(checked.info.format) : settings.format;
    const blob = await deps.encode(shaped, format, settings.quality);
    const sum = crc32(new Uint8Array(await blob.arrayBuffer()));
    progress(3, 3);
    return {
      kind: 'edit',
      ok: true,
      blob,
      format,
      width: shaped.width,
      height: shaped.height,
      crc32: sum,
    };
  } catch (error: unknown) {
    return { kind: 'edit', ok: false, issue: issueOf(error) };
  }
}
