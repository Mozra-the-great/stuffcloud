import type { TaskContext } from '@stuffcloud/tools';
import { editMetadata, readMetadata, stripMetadata } from './metadata.ts';
import { FIELD_NAMES, MAX_FIELD_CHARS, type MetadataInput, type MetadataOutput } from './types.ts';

function isRecord(value: unknown): value is Readonly<Record<string, unknown>> {
  return typeof value === 'object' && value !== null;
}

function isFields(value: unknown): boolean {
  return (
    isRecord(value) &&
    FIELD_NAMES.every((name) => {
      const text = value[name];
      return typeof text === 'string' && Array.from(text).length <= MAX_FIELD_CHARS;
    })
  );
}

/** What arrives through `postMessage` is only typed by trust: check its shape before using it. */
export function isMetadataInput(value: unknown): value is MetadataInput {
  if (!isRecord(value) || !(value['file'] instanceof Blob)) {
    return false;
  }
  switch (value['kind']) {
    case 'read':
    case 'strip':
      return true;
    case 'edit':
      return isFields(value['fields']);
    default:
      return false;
  }
}

/** The work of the worker: runs one job. A job is one step (the file is opened, changed and written inside it). */
export async function runMetadataTask(
  input: MetadataInput,
  { progress }: Pick<TaskContext, 'progress'>,
): Promise<MetadataOutput> {
  const output =
    input.kind === 'read'
      ? await readMetadata(input.file)
      : input.kind === 'edit'
        ? await editMetadata(input)
        : await stripMetadata(input);
  progress(1, 1);
  return output;
}

/** The buffer of a finished PDF, moved to the page instead of copied. */
export function transferOf(output: MetadataOutput): object[] {
  return output.kind !== 'read' && output.ok ? [output.bytes.buffer] : [];
}
