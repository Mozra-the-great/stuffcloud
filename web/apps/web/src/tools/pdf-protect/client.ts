import type { PdfRunner } from '../../pdf/types.ts';
import type {
  InspectOutput,
  PrepareOutput,
  ProtectInputMessage,
  ProtectOptions,
  ProtectOutputMessage,
  WriteOutput,
} from './types.ts';

/** The page side of the Protect PDF worker: typed calls that check the kind of the answer. */

export interface CallOptions {
  readonly signal?: AbortSignal | undefined;
  readonly onProgress?: ((completed: number, total: number) => void) | undefined;
}

export type ProtectRunner = PdfRunner<ProtectInputMessage, ProtectOutputMessage>;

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

/** Loads the engine in the worker; the progress is the share of the download (0 to 1 of 1). */
export async function prepareEngine(
  runner: ProtectRunner,
  options: CallOptions = {},
): Promise<PrepareOutput> {
  const output = await runner.run({ kind: 'prepare' }, runOptions(options));
  if (output.kind !== 'prepare') {
    throw new TypeError('the worker answered a prepare job with something else');
  }
  return output;
}

/** Reads what protection `file` has. */
export async function inspectProtection(
  runner: ProtectRunner,
  file: Blob,
  options: CallOptions = {},
): Promise<InspectOutput> {
  const output = await runner.run({ kind: 'inspect', file }, runOptions(options));
  if (output.kind !== 'inspect') {
    throw new TypeError('the worker answered an inspect job with something else');
  }
  return output;
}

/** Writes a protected copy of `file`. */
export async function protectFile(
  runner: ProtectRunner,
  file: Blob,
  protection: ProtectOptions,
  options: CallOptions = {},
): Promise<WriteOutput> {
  const output = await runner.run(
    { kind: 'protect', file, options: protection },
    runOptions(options),
  );
  if (output.kind !== 'protect') {
    throw new TypeError('the worker answered a protect job with something else');
  }
  return output;
}

/** Writes a copy of `file` without password and restrictions. */
export async function unlockFile(
  runner: ProtectRunner,
  file: Blob,
  password: string,
  options: CallOptions = {},
): Promise<WriteOutput> {
  const output = await runner.run({ kind: 'unlock', file, password }, runOptions(options));
  if (output.kind !== 'unlock') {
    throw new TypeError('the worker answered an unlock job with something else');
  }
  return output;
}
