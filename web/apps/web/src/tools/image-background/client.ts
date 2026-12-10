import type { PdfRunner } from '../../pdf/types.ts';
import type {
  CutJob,
  CutOutput,
  CutResult,
  CutSettings,
  InspectOutput,
  PreviewOutput,
} from './types.ts';

/** The page side of the worker: typed calls that check the kind of the answer. */

export interface CallOptions {
  readonly signal?: AbortSignal | undefined;
  readonly onProgress?: ((completed: number, total: number) => void) | undefined;
}

export type CutRunner = PdfRunner<CutJob, CutResult>;

async function call(runner: CutRunner, job: CutJob, options: CallOptions): Promise<CutResult> {
  return runner.run(job, {
    signal: options.signal,
    onProgress: (progress) => {
      options.onProgress?.(progress.completed, progress.total);
    },
  });
}

/** Reads the header of `file` in a worker: what the picture is, or why it cannot be used. */
export async function inspectCutFile(
  runner: CutRunner,
  file: Blob,
  options: CallOptions = {},
): Promise<InspectOutput> {
  const output = await call(runner, { kind: 'inspect', file }, options);
  if (output.kind !== 'inspect') {
    throw new TypeError('the worker answered an inspect job with something else');
  }
  return output;
}

/** A copy of `file` of at most `maxSide` pixels on its longer side, drawn by a worker. */
export async function previewCutFile(
  runner: CutRunner,
  file: Blob,
  maxSide: number,
  options: CallOptions = {},
): Promise<PreviewOutput> {
  const output = await call(runner, { kind: 'preview', file, maxSide }, options);
  if (output.kind !== 'preview') {
    throw new TypeError('the worker answered a preview job with something else');
  }
  return output;
}

/** Cuts the background out of `file` in a worker. */
export async function cutBackground(
  runner: CutRunner,
  file: Blob,
  settings: CutSettings,
  options: CallOptions = {},
): Promise<CutOutput> {
  const output = await call(runner, { kind: 'cut', file, settings }, options);
  if (output.kind !== 'cut') {
    throw new TypeError('the worker answered a cut job with something else');
  }
  return output;
}
