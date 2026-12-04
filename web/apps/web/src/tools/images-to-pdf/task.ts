import type { TaskContext } from '@stuffcloud/tools';
import { buildPdf, inspectImage, type BuildDeps } from './build.ts';
import {
  FIT_DPIS,
  MAX_MARGIN_MM,
  ORIENTATIONS,
  PAGE_SIZES,
  type LayoutOptions,
  type OrientationChoice,
  type PageSize,
} from './layout.ts';
import type { ImagesInput, ImagesOutput } from './types.ts';

function isRecord(value: unknown): value is Readonly<Record<string, unknown>> {
  return typeof value === 'object' && value !== null;
}

function isLayoutOptions(value: unknown): value is LayoutOptions {
  if (!isRecord(value)) {
    return false;
  }
  const { size, orientation, marginMm, fitDpi } = value;
  return (
    PAGE_SIZES.includes(size as PageSize) &&
    ORIENTATIONS.includes(orientation as OrientationChoice) &&
    typeof marginMm === 'number' &&
    marginMm >= 0 &&
    marginMm <= MAX_MARGIN_MM &&
    typeof fitDpi === 'number' &&
    FIT_DPIS.includes(fitDpi)
  );
}

/** What arrives through `postMessage` is only typed by trust: check its shape before using it. */
export function isImagesInput(value: unknown): value is ImagesInput {
  if (!isRecord(value)) {
    return false;
  }
  if (value['kind'] === 'inspect') {
    return value['file'] instanceof Blob;
  }
  return (
    value['kind'] === 'build' &&
    Array.isArray(value['files']) &&
    value['files'].every((file) => file instanceof Blob) &&
    isLayoutOptions(value['options'])
  );
}

/** The work of the worker: runs one job and reports progress in steps. */
export function createImagesTask(
  deps: BuildDeps,
): (input: ImagesInput, context: TaskContext) => Promise<ImagesOutput> {
  return async (input, { progress }) => {
    if (input.kind === 'inspect') {
      const output = await inspectImage(input.file);
      progress(1, 1);
      return output;
    }
    return buildPdf(input, deps, progress);
  };
}

/** The buffer of a finished PDF, moved to the page instead of copied. */
export function transferOf(output: ImagesOutput): object[] {
  return output.kind === 'build' && output.ok ? [output.bytes.buffer] : [];
}
