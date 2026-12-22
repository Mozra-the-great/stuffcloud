import type { PdfRunner } from '../../pdf/types.ts';
import type {
  EditJob,
  EditOutput,
  EditResult,
  EditSettings,
  InspectOutput,
  PreviewOutput,
} from './types.ts';

/** The page side of the edit worker: typed calls that check the kind of the answer. */

export interface CallOptions {
  readonly signal?: AbortSignal | undefined;
  readonly onProgress?: ((completed: number, total: number) => void) | undefined;
}

export type EditRunner = PdfRunner<EditJob, EditResult>;

async function call(runner: EditRunner, job: EditJob, options: CallOptions): Promise<EditResult> {
  return runner.run(job, {
    signal: options.signal,
    onProgress: (progress) => {
      options.onProgress?.(progress.completed, progress.total);
    },
  });
}

/** Reads the header of `file` in a worker: what the picture is, or why it cannot be used. */
export async function inspectImageFile(
  runner: EditRunner,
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
export async function previewImageFile(
  runner: EditRunner,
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

/** Edits `file` in a worker. */
export async function editImageFile(
  runner: EditRunner,
  file: Blob,
  settings: EditSettings,
  options: CallOptions = {},
): Promise<EditOutput> {
  const output = await call(runner, { kind: 'edit', file, settings }, options);
  if (output.kind !== 'edit') {
    throw new TypeError('the worker answered an edit job with something else');
  }
  return output;
}
