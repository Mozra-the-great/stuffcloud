import type { TaskContext } from '@stuffcloud/tools';
import { compressPdf, surveyPdf, type Deps } from './compress.ts';
import { isPresetId } from './presets.ts';
import type { CompressJob, CompressResult } from './types.ts';

function isRecord(value: unknown): value is Readonly<Record<string, unknown>> {
  return typeof value === 'object' && value !== null;
}

/** What arrives through `postMessage` is only typed by trust: check its shape before using it. */
export function isCompressJob(value: unknown): value is CompressJob {
  if (!isRecord(value) || !(value['file'] instanceof Blob)) {
    return false;
  }
  return (
    value['kind'] === 'inspect' || (value['kind'] === 'compress' && isPresetId(value['preset']))
  );
}

/** The work of the worker: runs one job. A compression reports its progress after every picture. */
export function createCompressTask(
  deps: Deps,
): (input: CompressJob, context: Pick<TaskContext, 'progress'>) => Promise<CompressResult> {
  return async (input, { progress }) => {
    if (input.kind === 'inspect') {
      const output = await surveyPdf(input.file);
      progress(1, 1);
      return output;
    }
    return compressPdf(input.file, input.preset, deps, progress);
  };
}

/** The buffer of a finished PDF, moved to the page instead of copied. */
export function transferOf(output: CompressResult): object[] {
  return output.kind === 'compress' && output.ok ? [output.bytes.buffer] : [];
}
