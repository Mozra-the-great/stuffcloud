import type { PdfRunner } from '../../pdf/types.ts';
import type {
  ConvertJob,
  ConvertOutput,
  ConvertResult,
  ConvertSettings,
  InspectOutput,
} from './types.ts';

/** The page side of the convert worker: typed calls that check the kind of the answer. */

export interface CallOptions {
  readonly signal?: AbortSignal | undefined;
  readonly onProgress?: ((completed: number, total: number) => void) | undefined;
}

export type ConvertRunner = PdfRunner<ConvertJob, ConvertResult>;

async function call(
  runner: ConvertRunner,
  job: ConvertJob,
  options: CallOptions,
): Promise<ConvertResult> {
  return runner.run(job, {
    signal: options.signal,
    onProgress: (progress) => {
      options.onProgress?.(progress.completed, progress.total);
    },
  });
}

/** Reads the header of `file` in a worker: what the picture is, or why it cannot be used. */
export async function inspectImageFile(
  runner: ConvertRunner,
  file: Blob,
  options: CallOptions = {},
): Promise<InspectOutput> {
  const output = await call(runner, { kind: 'inspect', file }, options);
  if (output.kind !== 'inspect') {
    throw new TypeError('the worker answered an inspect job with something else');
  }
  return output;
}

/**
 * Converts `file` in a worker. With `compare` (the longest side of the pictures to draw on the
 * page) the answer also holds the original, the result and their difference.
 */
export async function convertImageFile(
  runner: ConvertRunner,
  file: Blob,
  settings: ConvertSettings,
  compare: number | null,
  options: CallOptions = {},
): Promise<ConvertOutput> {
  const output = await call(runner, { kind: 'convert', file, settings, compare }, options);
  if (output.kind !== 'convert') {
    throw new TypeError('the worker answered a convert job with something else');
  }
  return output;
}
