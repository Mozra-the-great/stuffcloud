import type { PdfRunner } from '../../pdf/types.ts';
import type { CompressJob, CompressOutput, CompressResult, SurveyOutput } from './types.ts';
import type { PresetId } from './presets.ts';

/** The page side of the compression worker: typed calls that check the kind of the answer. */

export interface CallOptions {
  readonly signal?: AbortSignal | undefined;
  readonly onProgress?: ((completed: number, total: number) => void) | undefined;
}

export type CompressRunner = PdfRunner<CompressJob, CompressResult>;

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

/** Opens `file` in the worker and says what is in it. */
export async function surveyFile(
  runner: CompressRunner,
  file: Blob,
  options: CallOptions = {},
): Promise<SurveyOutput> {
  const output = await runner.run({ kind: 'inspect', file }, runOptions(options));
  if (output.kind !== 'inspect') {
    throw new TypeError('the worker answered an inspect job with something else');
  }
  return output;
}

/** Writes a smaller copy of `file`. */
export async function compressFile(
  runner: CompressRunner,
  file: Blob,
  preset: PresetId,
  options: CallOptions = {},
): Promise<CompressOutput> {
  const output = await runner.run({ kind: 'compress', file, preset }, runOptions(options));
  if (output.kind !== 'compress') {
    throw new TypeError('the worker answered a compress job with something else');
  }
  return output;
}
