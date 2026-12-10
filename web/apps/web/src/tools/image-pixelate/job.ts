import type { TaskContext } from '@stuffcloud/tools';
import type { OutputFormat } from '../../images/formats.ts';
import { imageIssueOf } from '../../images/issues.ts';
import { inspectPicture, readPicture } from '../../images/picture.ts';
import type { Raster } from '../../images/raster.ts';
import { stripMetadata } from '../../images/strip.ts';
import { enlarge, fitsOutput, renderGrid } from './pixelate.ts';
import type {
  InspectInput,
  InspectOutput,
  PixelIssue,
  RenderInput,
  RenderOutput,
  SaveInput,
  SaveOutput,
} from './types.ts';

/**
 * What the worker does: reads what a file is (`inspect`), makes the grid of cells for the page to
 * draw (`render`) and makes the PNG the visitor saves (`save`). The browser's part, decoding and saving
 * the PNG, comes in through `PixelDeps`; everything between is pure code on a `Raster`
 * (`pixelate.ts`), so the jobs run in unit tests unchanged.
 */

export interface PixelDeps {
  /** Decodes a file the way the browser shows it (the EXIF turn applied); throws when it cannot. */
  readonly decode: (file: Blob) => Promise<Raster>;
  /** Saves pixels as a file. */
  readonly encode: (raster: Raster, format: OutputFormat, quality: number) => Promise<Blob>;
}

/** The result would have more pixels than the memory guard allows. */
export class OutputTooLargeError extends Error {
  constructor() {
    super('the result has too many pixels to make');
    this.name = 'OutputTooLargeError';
  }
}

/** What a failure of decoding, changing or saving is called to the visitor. */
export function issueOf(error: unknown): PixelIssue {
  return error instanceof OutputTooLargeError ? 'output-too-large' : imageIssueOf(error);
}

export async function inspectFile(input: InspectInput): Promise<InspectOutput> {
  const outcome = await inspectPicture(input.file);
  return outcome.ok
    ? { kind: 'inspect', ...outcome }
    : { kind: 'inspect', ok: false, issue: outcome.issue };
}

export async function renderFile(input: RenderInput, deps: PixelDeps): Promise<RenderOutput> {
  try {
    const read = await readPicture(input.file, deps.decode);
    if (!read.ok) {
      return { kind: 'render', ok: false, issue: read.issue };
    }
    const { grid, colours } = renderGrid(read.raster, input.settings);
    return { kind: 'render', ok: true, grid, colours };
  } catch (error: unknown) {
    return { kind: 'render', ok: false, issue: issueOf(error) };
  }
}

/** Makes the PNG of `settings` and reports progress in three steps: read, pixelated, saved. */
export async function saveFile(
  input: SaveInput,
  deps: PixelDeps,
  { progress }: Pick<TaskContext, 'progress'>,
): Promise<SaveOutput> {
  const { settings } = input;
  try {
    const read = await readPicture(input.file, deps.decode);
    if (!read.ok) {
      return { kind: 'save', ok: false, issue: read.issue };
    }
    const { raster } = read;
    if (!fitsOutput(settings, raster.width, raster.height)) {
      throw new OutputTooLargeError();
    }
    progress(1, 3);
    const { grid, colours } = renderGrid(raster, settings);
    const made = enlarge(grid, settings.scale, raster.width, raster.height);
    progress(2, 3);
    const saved = await deps.encode(made, 'png', 100);
    // Whatever the browser's encoder wrote besides the pixels goes (ADR 0021).
    const blob = new Blob([stripMetadata(new Uint8Array(await saved.arrayBuffer()), 'png')], {
      type: 'image/png',
    });
    progress(3, 3);
    return { kind: 'save', ok: true, blob, width: made.width, height: made.height, colours };
  } catch (error: unknown) {
    return { kind: 'save', ok: false, issue: issueOf(error) };
  }
}
