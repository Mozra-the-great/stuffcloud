import { createWorkerPool, type WorkerPool } from '@stuffcloud/tools';
import type { CompressJob, CompressResult } from './types.ts';

/** One worker: a job holds the whole file and the pixels of a picture, and nothing runs next to it. */
export const POOL_SIZE = 1;

/** Starts the pool when the tool needs it; call `terminate()` when the page goes away. */
export function createCompressPool(): WorkerPool<CompressJob, CompressResult> {
  return createWorkerPool<CompressJob, CompressResult>({
    create: () => new Worker(new URL('./worker.ts', import.meta.url), { type: 'module' }),
    size: POOL_SIZE,
  });
}
