import { createWorkerPool, type WorkerPool } from '@stuffcloud/tools';
import type { PixelJob, PixelResult } from './types.ts';

/** Workers for reading headers, drawing the grid and saving. Two: a preview must not wait behind a big save. */
export const POOL_SIZE = 2;

/** Starts the pool when the tool needs it; call `terminate()` when the page goes away. */
export function createPixelPool(): WorkerPool<PixelJob, PixelResult> {
  return createWorkerPool<PixelJob, PixelResult>({
    create: () => new Worker(new URL('./worker.ts', import.meta.url), { type: 'module' }),
    size: POOL_SIZE,
  });
}
