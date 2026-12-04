import type { TaskContext } from '@stuffcloud/tools';
import { type EngineDeps, inspectPdf, protectPdf, unlockPdf } from './engine.ts';
import { optionsProblem, PRINT_RIGHTS } from './options.ts';
import type {
  Permissions,
  PrepareOutput,
  PrintRight,
  ProtectInputMessage,
  ProtectOptions,
  ProtectOutputMessage,
} from './types.ts';

function isRecord(value: unknown): value is Readonly<Record<string, unknown>> {
  return typeof value === 'object' && value !== null;
}

function isPermissions(value: unknown): value is Permissions {
  return (
    isRecord(value) &&
    PRINT_RIGHTS.includes(value['print'] as PrintRight) &&
    typeof value['copy'] === 'boolean' &&
    typeof value['edit'] === 'boolean' &&
    typeof value['annotate'] === 'boolean' &&
    typeof value['assemble'] === 'boolean'
  );
}

function isProtectOptions(value: unknown): value is ProtectOptions {
  return (
    isRecord(value) &&
    typeof value['openPassword'] === 'string' &&
    typeof value['ownerPassword'] === 'string' &&
    isPermissions(value['permissions']) &&
    optionsProblem(value as unknown as ProtectOptions) === undefined
  );
}

/** What arrives through `postMessage` is only typed by trust: check its shape before using it. */
export function isProtectInput(value: unknown): value is ProtectInputMessage {
  if (!isRecord(value)) {
    return false;
  }
  switch (value['kind']) {
    case 'prepare':
      return true;
    case 'inspect':
      return value['file'] instanceof Blob;
    case 'protect':
      return value['file'] instanceof Blob && isProtectOptions(value['options']);
    case 'unlock':
      return value['file'] instanceof Blob && typeof value['password'] === 'string';
    default:
      return false;
  }
}

/** The work of the worker: runs one job and reports progress in steps. */
export function createProtectTask(
  deps: EngineDeps,
): (input: ProtectInputMessage, context: TaskContext) => Promise<ProtectOutputMessage> {
  return async (input, { progress }) => {
    switch (input.kind) {
      case 'prepare':
        return prepare(deps, progress);
      case 'inspect':
        return inspectPdf(input.file, deps, progress);
      case 'protect':
        return protectPdf(input.file, input.options, deps, progress);
      case 'unlock':
        return unlockPdf(input.file, input.password, deps, progress);
    }
  };
}

/** Loads the engine and says how far the download is, in bytes (as fractions of one step). */
async function prepare(
  deps: EngineDeps,
  progress: (completed: number, total: number) => void,
): Promise<PrepareOutput> {
  try {
    await deps.load((loaded, total) => {
      progress(loaded / total, 1);
    });
    return { kind: 'prepare', ok: true };
  } catch {
    return { kind: 'prepare', ok: false, issue: 'engine' };
  }
}

/** The buffer of a finished PDF, moved to the page instead of copied. */
export function transferOf(output: ProtectOutputMessage): object[] {
  return (output.kind === 'protect' || output.kind === 'unlock') && output.ok
    ? [output.bytes.buffer]
    : [];
}
