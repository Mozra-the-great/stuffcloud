import type { TaskContext } from '@stuffcloud/tools';
import type { OutputFormat } from '../../images/formats.ts';
import { previewSize } from '../../images/header.ts';
import { imageIssueOf } from '../../images/issues.ts';
import { inspectPicture, previewPicture, readPicture } from '../../images/picture.ts';
import type { Raster } from '../../images/raster.ts';
import { resizeRaster } from '../../images/resample.ts';
import { stripMetadata } from '../../images/strip.ts';
import { AssetError } from '../../wasm/load.ts';
import { DOWNLOAD_BYTES, PREVIEW_SIDE, STEPS } from './limits.ts';
import { cutOut, modelInput, normaliseMatte } from './matte.ts';
import type { Segmenter } from './segmenter.ts';
import type {
  CutInput,
  CutIssue,
  CutOutput,
  InspectInput,
  InspectOutput,
  PreviewInput,
  PreviewOutput,
} from './types.ts';

/**
 * What the worker does: reads what a file is (`inspect`), makes a small copy of it for the page
 * (`preview`) and cuts the background out (`cut`). The browser's part (decoding, saving the PNG)
 * and the model come in through `CutDeps`; everything between is pure code on a `Raster`
 * (`matte.ts`), so the jobs run in unit tests unchanged.
 */

export interface CutDeps {
  /** Decodes a file the way the browser shows it (the EXIF turn applied); throws when it cannot. */
  readonly decode: (file: Blob) => Promise<Raster>;
  /** Saves pixels as a file. */
  readonly encode: (raster: Raster, format: OutputFormat, quality: number) => Promise<Blob>;
  readonly segmenter: Segmenter;
}

/** What a failure of decoding, cutting or saving is called to the visitor. */
export function issueOf(error: unknown): CutIssue {
  return error instanceof AssetError ? 'model-unavailable' : imageIssueOf(error);
}

export async function inspectFile(input: InspectInput): Promise<InspectOutput> {
  const outcome = await inspectPicture(input.file);
  return outcome.ok
    ? { kind: 'inspect', ...outcome }
    : { kind: 'inspect', ok: false, issue: outcome.issue };
}

export async function previewFile(input: PreviewInput, deps: CutDeps): Promise<PreviewOutput> {
  try {
    const outcome = await previewPicture(input.file, input.maxSide, deps.decode);
    return outcome.ok
      ? { kind: 'preview', ...outcome }
      : { kind: 'preview', ok: false, issue: outcome.issue };
  } catch (error: unknown) {
    return { kind: 'preview', ok: false, issue: issueOf(error) };
  }
}

/**
 * Cuts the background out of a file and reports progress: the picture is read (1), the model is
 * downloaded the first time (its bytes, so the bar moves), the subject is found, the matte is laid
 * over the picture, and the PNG is saved. A download adds `DOWNLOAD_BYTES` to the total, so a page
 * can tell the two kinds of job apart by the total (`progress.ts`).
 */
export async function cutFile(
  input: CutInput,
  deps: CutDeps,
  { progress }: Pick<TaskContext, 'progress'>,
): Promise<CutOutput> {
  const { segmenter } = deps;
  try {
    const read = await readPicture(input.file, deps.decode);
    if (!read.ok) {
      return { kind: 'cut', ok: false, issue: read.issue };
    }
    const { raster } = read;
    const download = segmenter.ready() ? 0 : DOWNLOAD_BYTES;
    const total = STEPS + download;
    progress(1, total);
    if (download > 0) {
      await segmenter.load((loaded) => {
        progress(1 + loaded, total);
      });
    }
    const matte = normaliseMatte(await segmenter.run(modelInput(raster)));
    progress(2 + download, total);
    cutOut(raster, matte, input.settings.edges);
    progress(3 + download, total);
    const saved = await deps.encode(raster, 'png', 100);
    // Whatever the browser's encoder wrote besides the pixels goes (ADR 0021).
    const blob = new Blob([stripMetadata(new Uint8Array(await saved.arrayBuffer()), 'png')], {
      type: 'image/png',
    });
    const small = previewSize(raster.width, raster.height, PREVIEW_SIDE);
    const preview = resizeRaster(raster, small.width, small.height);
    progress(4 + download, total);
    return { kind: 'cut', ok: true, blob, width: raster.width, height: raster.height, preview };
  } catch (error: unknown) {
    return { kind: 'cut', ok: false, issue: issueOf(error) };
  }
}
