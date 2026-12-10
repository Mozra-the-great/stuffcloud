import type { TaskContext } from '@stuffcloud/tools';
import { MAX_SIDE } from '../../images/limits.ts';
import { cutFile, inspectFile, previewFile, type CutDeps } from './cut.ts';
import { EDGES, type Edges } from './limits.ts';
import type { CutJob, CutResult } from './types.ts';

function isRecord(value: unknown): value is Readonly<Record<string, unknown>> {
  return typeof value === 'object' && value !== null;
}

/** What arrives through `postMessage` is only typed by trust: check its shape before using it. */
export function isCutJob(value: unknown): value is CutJob {
  if (!isRecord(value) || !(value['file'] instanceof Blob)) {
    return false;
  }
  switch (value['kind']) {
    case 'inspect':
      return true;
    case 'preview': {
      const { maxSide } = value;
      return (
        Number.isInteger(maxSide) && (maxSide as number) >= 1 && (maxSide as number) <= MAX_SIDE
      );
    }
    case 'cut': {
      const { settings } = value;
      return isRecord(settings) && EDGES.includes(settings['edges'] as Edges);
    }
    default:
      return false;
  }
}

/** The work of the worker: runs one job and reports progress in steps. */
export function createCutTask(
  deps: CutDeps,
): (input: CutJob, context: TaskContext) => Promise<CutResult> {
  return async (input, context) => {
    switch (input.kind) {
      case 'inspect':
        return inspectFile(input);
      case 'preview':
        return previewFile(input, deps);
      case 'cut':
        return cutFile(input, deps, context);
    }
  };
}

/** The pixels of a finished preview or cut, moved to the page instead of copied. */
export function transferOf(output: CutResult): object[] {
  if (!output.ok) {
    return [];
  }
  switch (output.kind) {
    case 'preview':
      return [output.raster.data.buffer];
    case 'cut':
      return [output.preview.data.buffer];
    case 'inspect':
      return [];
  }
}
