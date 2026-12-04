import type { PdfRunner } from '../../pdf/types.ts';
import type { RenderInput, RenderOutput } from './types.ts';

export type RenderRunner = PdfRunner<RenderInput, RenderOutput>;

export interface CallOptions {
  readonly signal?: AbortSignal | undefined;
  readonly onProgress?: ((completed: number, total: number) => void) | undefined;
}

/** Draws the pages of `input` in a worker and saves them as pictures. */
export function renderInWorker(
  runner: RenderRunner,
  input: RenderInput,
  options: CallOptions = {},
): Promise<RenderOutput> {
  return runner.run(input, {
    signal: options.signal,
    onProgress: (progress) => {
      options.onProgress?.(progress.completed, progress.total);
    },
  });
}
