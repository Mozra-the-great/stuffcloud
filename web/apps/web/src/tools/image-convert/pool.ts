import { createWorkerPool, type WorkerPool } from '@stuffcloud/tools';
import type { ConvertJob, ConvertResult } from './types.ts';

/** Workers for reading headers and converting. Two: a live preview must not wait behind a large batch, and every worker holds the pictures it works on. */
export const POOL_SIZE = 2;

/** Starts the pool when the tool needs it; call `terminate()` when the page goes away. */
export function createConvertPool(): WorkerPool<ConvertJob, ConvertResult> {
  return createWorkerPool<ConvertJob, ConvertResult>({
    create: () => new Worker(new URL('./worker.ts', import.meta.url), { type: 'module' }),
    size: POOL_SIZE,
  });
}
