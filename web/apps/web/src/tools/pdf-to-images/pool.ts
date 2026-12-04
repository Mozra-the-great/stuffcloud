import { createWorkerPool, type WorkerPool } from '@stuffcloud/tools';
import type { RenderInput, RenderOutput } from './types.ts';

/** One worker: a job parses the whole file, so a second one would hold a second copy of it for no gain. */
export const POOL_SIZE = 1;

/** Starts the pool when the tool needs it; call `terminate()` when the page goes away. */
export function createRenderPool(): WorkerPool<RenderInput, RenderOutput> {
  return createWorkerPool<RenderInput, RenderOutput>({
    create: () => new Worker(new URL('./render-worker.ts', import.meta.url), { type: 'module' }),
    size: POOL_SIZE,
  });
}
