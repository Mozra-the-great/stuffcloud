import type { PdfRunner } from '../../pdf/types.ts';
import type {
  InspectOutput,
  PixelJob,
  PixelResult,
  PixelSettings,
  RenderOutput,
  SaveOutput,
} from './types.ts';

/** The page side of the worker: typed calls that check the kind of the answer. */

export interface CallOptions {
  readonly signal?: AbortSignal | undefined;
  readonly onProgress?: ((completed: number, total: number) => void) | undefined;
}

export type PixelRunner = PdfRunner<PixelJob, PixelResult>;

async function call(
  runner: PixelRunner,
  job: PixelJob,
  options: CallOptions,
): Promise<PixelResult> {
  return runner.run(job, {
    signal: options.signal,
    onProgress: (progress) => {
      options.onProgress?.(progress.completed, progress.total);
    },
  });
}

/** Reads the header of `file` in a worker: what the picture is, or why it cannot be used. */
export async function inspectPixelFile(
  runner: PixelRunner,
  file: Blob,
  options: CallOptions = {},
): Promise<InspectOutput> {
  const output = await call(runner, { kind: 'inspect', file }, options);
  if (output.kind !== 'inspect') {
    throw new TypeError('the worker answered an inspect job with something else');
  }
  return output;
}

/** The grid of cells of `file` for `settings`, made by a worker. */
export async function renderPixelFile(
  runner: PixelRunner,
  file: Blob,
  settings: PixelSettings,
  options: CallOptions = {},
): Promise<RenderOutput> {
  const output = await call(runner, { kind: 'render', file, settings }, options);
  if (output.kind !== 'render') {
    throw new TypeError('the worker answered a render job with something else');
  }
  return output;
}

/** The PNG of `file` for `settings`, made by a worker. */
export async function savePixelFile(
  runner: PixelRunner,
  file: Blob,
  settings: PixelSettings,
  options: CallOptions = {},
): Promise<SaveOutput> {
  const output = await call(runner, { kind: 'save', file, settings }, options);
  if (output.kind !== 'save') {
    throw new TypeError('the worker answered a save job with something else');
  }
  return output;
}
