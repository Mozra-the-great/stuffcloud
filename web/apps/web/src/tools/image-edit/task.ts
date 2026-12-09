import { isSelectionRect } from '@mozra-the-great/kern';
import type { TaskContext } from '@stuffcloud/tools';
import { OUTPUT_FORMATS, type OutputFormat } from '../../images/formats.ts';
import { MAX_SIDE } from '../../images/limits.ts';
import { editFile, inspectFile, previewFile, type EditDeps } from './edit.ts';
import { isOrientation } from './geometry.ts';
import { MAX_PERCENT } from './limits.ts';
import type { CropSetting, EditJob, EditResult, EditSettings, ResizeSetting } from './types.ts';

function isRecord(value: unknown): value is Readonly<Record<string, unknown>> {
  return typeof value === 'object' && value !== null;
}

function isWhole(value: unknown, low: number, high: number): value is number {
  return Number.isInteger(value) && (value as number) >= low && (value as number) <= high;
}

function isCrop(value: unknown): value is CropSetting {
  if (!isRecord(value)) {
    return false;
  }
  if (value['kind'] === 'none') {
    return true;
  }
  if (value['kind'] === 'rect') {
    return isSelectionRect(value['rect']);
  }
  const { ratio } = value;
  return (
    value['kind'] === 'ratio' &&
    isRecord(ratio) &&
    isWhole(ratio['width'], 1, MAX_SIDE) &&
    isWhole(ratio['height'], 1, MAX_SIDE)
  );
}

function isSide(value: unknown): boolean {
  return value === null || isWhole(value, 1, MAX_SIDE);
}

function isResize(value: unknown): value is ResizeSetting {
  if (!isRecord(value)) {
    return false;
  }
  if (value['mode'] === 'none') {
    return true;
  }
  if (value['mode'] === 'percent') {
    return isWhole(value['percent'], 1, MAX_PERCENT);
  }
  return (
    value['mode'] === 'pixels' &&
    isSide(value['width']) &&
    isSide(value['height']) &&
    typeof value['lock'] === 'boolean'
  );
}

function isSettings(value: unknown): value is EditSettings {
  if (!isRecord(value)) {
    return false;
  }
  const { orientation, crop, resize, format, quality } = value;
  return (
    isOrientation(orientation) &&
    isCrop(crop) &&
    isResize(resize) &&
    (format === 'same' || OUTPUT_FORMATS.includes(format as OutputFormat)) &&
    isWhole(quality, 1, 100)
  );
}

/** What arrives through `postMessage` is only typed by trust: check its shape before using it. */
export function isEditJob(value: unknown): value is EditJob {
  if (!isRecord(value) || !(value['file'] instanceof Blob)) {
    return false;
  }
  switch (value['kind']) {
    case 'inspect':
      return true;
    case 'preview':
      return isWhole(value['maxSide'], 1, MAX_SIDE);
    case 'edit':
      return isSettings(value['settings']);
    default:
      return false;
  }
}

/** The work of the worker: runs one job and reports progress in steps. */
export function createEditTask(
  deps: EditDeps,
): (input: EditJob, context: TaskContext) => Promise<EditResult> {
  return async (input, context) => {
    switch (input.kind) {
      case 'inspect':
        return inspectFile(input);
      case 'preview':
        return previewFile(input, deps);
      case 'edit':
        return editFile(input, deps, context);
    }
  };
}

/** The pixels of a finished preview, moved to the page instead of copied. */
export function transferOf(output: EditResult): object[] {
  return output.kind === 'preview' && output.ok ? [output.raster.data.buffer] : [];
}
