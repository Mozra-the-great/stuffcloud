import type { PdfRunner } from '../../pdf/types.ts';
import type { Fields, MetadataInput, MetadataOutput, ReadOutput, WriteOutput } from './types.ts';

/** The page side of the metadata worker: typed calls that check the kind of the answer. */

export interface CallOptions {
  readonly signal?: AbortSignal | undefined;
}

export type MetadataRunner = PdfRunner<MetadataInput, MetadataOutput>;

/** Reads what `file` says about itself. */
export async function readFile(
  runner: MetadataRunner,
  file: Blob,
  options: CallOptions = {},
): Promise<ReadOutput> {
  const output = await runner.run({ kind: 'read', file }, { signal: options.signal });
  if (output.kind !== 'read') {
    throw new TypeError('the worker answered a read job with something else');
  }
  return output;
}

/** Writes a copy of `file` with `fields`. */
export async function editFile(
  runner: MetadataRunner,
  file: Blob,
  fields: Fields,
  options: CallOptions = {},
): Promise<WriteOutput> {
  const output = await runner.run({ kind: 'edit', file, fields }, { signal: options.signal });
  if (output.kind !== 'edit') {
    throw new TypeError('the worker answered an edit job with something else');
  }
  return output;
}

/** Writes a copy of `file` without its metadata. */
export async function stripFile(
  runner: MetadataRunner,
  file: Blob,
  options: CallOptions = {},
): Promise<WriteOutput> {
  const output = await runner.run({ kind: 'strip', file }, { signal: options.signal });
  if (output.kind !== 'strip') {
    throw new TypeError('the worker answered a strip job with something else');
  }
  return output;
}
