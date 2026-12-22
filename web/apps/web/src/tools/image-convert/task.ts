import type { TaskContext } from '@stuffcloud/tools';
import { CREDIT_FIELDS } from '../../images/credits.ts';
import { MAX_SIDE } from '../../images/limits.ts';
import { convertFile, inspectFile, type ConvertDeps } from './convert.ts';
import { CONVERT_FORMATS } from './formats.ts';
import type { ConvertFormat } from './formats.ts';
import type { ConvertJob, ConvertResult, ConvertSettings } from './types.ts';

function isRecord(value: unknown): value is Readonly<Record<string, unknown>> {
  return typeof value === 'object' && value !== null;
}

function isWhole(value: unknown, low: number, high: number): value is number {
  return Number.isInteger(value) && (value as number) >= low && (value as number) <= high;
}

function isSettings(value: unknown): value is ConvertSettings {
  if (!isRecord(value)) {
    return false;
  }
  const { format, quality, optimisePng, keep } = value;
  return (
    (format === 'same' || CONVERT_FORMATS.includes(format as ConvertFormat)) &&
    isWhole(quality, 1, 100) &&
    typeof optimisePng === 'boolean' &&
    isRecord(keep) &&
    CREDIT_FIELDS.every((field) => typeof keep[field] === 'boolean')
  );
}

/** What arrives through `postMessage` is only typed by trust: check its shape before using it. */
export function isConvertJob(value: unknown): value is ConvertJob {
  if (!isRecord(value) || !(value['file'] instanceof Blob)) {
    return false;
  }
  switch (value['kind']) {
    case 'inspect':
      return true;
    case 'convert':
      return (
        isSettings(value['settings']) &&
        (value['compare'] === null || isWhole(value['compare'], 1, MAX_SIDE))
      );
    default:
      return false;
  }
}

/** The work of the worker: runs one job and reports progress in steps. */
export function createConvertTask(
  deps: ConvertDeps,
): (input: ConvertJob, context: TaskContext) => Promise<ConvertResult> {
  return async (input, context) => {
    switch (input.kind) {
      case 'inspect':
        return inspectFile(input);
      case 'convert':
        return convertFile(input, deps, context);
    }
  };
}

/** The pixels of a finished comparison, moved to the page instead of copied. */
export function transferOf(output: ConvertResult): object[] {
  // Stryker disable next-line ConditionalExpression,LogicalOperator: the two first tests narrow the type; a failed result and an inspect result have no `comparison`, so the third test alone decides at run time.
  if (output.kind !== 'convert' || !output.ok || output.comparison === undefined) {
    return [];
  }
  const { original, result, difference } = output.comparison;
  return [original.data.buffer, result.data.buffer, difference.data.buffer];
}
