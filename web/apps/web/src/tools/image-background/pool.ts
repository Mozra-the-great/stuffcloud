import { createWorkerPool, type WorkerPool } from '@stuffcloud/tools';
import type { CutJob, CutResult } from './types.ts';

/** Workers for reading headers, drawing the preview and cutting. Two: a preview must not wait behind a cut, and the model lives in the worker that cut. */
export const POOL_SIZE = 2;

/** Starts the pool when the tool needs it; call `terminate()` when the page goes away. */
export function createCutPool(): WorkerPool<CutJob, CutResult> {
  return createWorkerPool<CutJob, CutResult>({
    create: () => new Worker(new URL('./worker.ts', import.meta.url), { type: 'module' }),
    size: POOL_SIZE,
  });
}
