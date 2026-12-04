import type { PdfRunner } from '../../pdf/types.ts';
import type { LayoutOptions } from './layout.ts';
import type { BuildPdfOutput, ImagesInput, ImagesOutput, InspectImageOutput } from './types.ts';

/** The page side of the images worker: typed calls that check the kind of the answer. */

export interface CallOptions {
  readonly signal?: AbortSignal | undefined;
  readonly onProgress?: ((completed: number, total: number) => void) | undefined;
}

export type ImagesRunner = PdfRunner<ImagesInput, ImagesOutput>;

function runOptions(options: CallOptions): {
  signal: AbortSignal | undefined;
  onProgress: (progress: { completed: number; total: number }) => void;
} {
  return {
    signal: options.signal,
    onProgress: (progress) => {
      options.onProgress?.(progress.completed, progress.total);
    },
  };
}

/** Reads the header of `file` in a worker: what the picture is, or why it cannot be used. */
export async function inspectImageFile(
  runner: ImagesRunner,
  file: Blob,
  options: CallOptions = {},
): Promise<InspectImageOutput> {
  const output = await runner.run({ kind: 'inspect', file }, runOptions(options));
  if (output.kind !== 'inspect') {
    throw new TypeError('the worker answered an inspect job with something else');
  }
  return output;
}

/** Makes the PDF of `files` in a worker. */
export async function buildImagesPdf(
  runner: ImagesRunner,
  files: readonly Blob[],
  layout: LayoutOptions,
  options: CallOptions = {},
): Promise<BuildPdfOutput> {
  const output = await runner.run({ kind: 'build', files, options: layout }, runOptions(options));
  if (output.kind !== 'build') {
    throw new TypeError('the worker answered a build job with something else');
  }
  return output;
}
