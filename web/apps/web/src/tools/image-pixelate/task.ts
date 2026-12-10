import type { TaskContext } from '@stuffcloud/tools';
import { inspectFile, renderFile, saveFile, type PixelDeps } from './job.ts';
import {
  COLOUR_LIMITS,
  DITHERS,
  MAX_COLUMNS,
  MIN_COLUMNS,
  SCALES,
  type Dither,
  type Scale,
} from './limits.ts';
import type { PixelJob, PixelResult, PixelSettings } from './types.ts';

function isRecord(value: unknown): value is Readonly<Record<string, unknown>> {
  return typeof value === 'object' && value !== null;
}

function isSettings(value: unknown): value is PixelSettings {
  if (!isRecord(value)) {
    return false;
  }
  const { columns, colours, dither, scale } = value;
  return (
    Number.isInteger(columns) &&
    (columns as number) >= MIN_COLUMNS &&
    (columns as number) <= MAX_COLUMNS &&
    COLOUR_LIMITS.includes(colours as number) &&
    DITHERS.includes(dither as Dither) &&
    SCALES.includes(scale as Scale)
  );
}

/** What arrives through `postMessage` is only typed by trust: check its shape before using it. */
export function isPixelJob(value: unknown): value is PixelJob {
  if (!isRecord(value) || !(value['file'] instanceof Blob)) {
    return false;
  }
  switch (value['kind']) {
    case 'inspect':
      return true;
    case 'render':
    case 'save':
      return isSettings(value['settings']);
    default:
      return false;
  }
}

/** The work of the worker: runs one job and reports progress in steps. */
export function createPixelTask(
  deps: PixelDeps,
): (input: PixelJob, context: TaskContext) => Promise<PixelResult> {
  return async (input, context) => {
    switch (input.kind) {
      case 'inspect':
        return inspectFile(input);
      case 'render':
        return renderFile(input, deps);
      case 'save':
        return saveFile(input, deps, context);
    }
  };
}

/** The pixels of a finished grid, moved to the page instead of copied. */
export function transferOf(output: PixelResult): object[] {
  return output.kind === 'render' && output.ok ? [output.grid.data.buffer] : [];
}
