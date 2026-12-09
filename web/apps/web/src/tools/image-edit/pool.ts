import { createWorkerPool, type WorkerPool } from '@stuffcloud/tools';
import type { EditJob, EditResult } from './types.ts';

/** Workers for reading headers, drawing the preview and editing. Two: a preview must not wait behind a big edit, and every worker holds the picture it works on. */
export const POOL_SIZE = 2;

/** Starts the pool when the tool needs it; call `terminate()` when the page goes away. */
export function createEditPool(): WorkerPool<EditJob, EditResult> {
  return createWorkerPool<EditJob, EditResult>({
    create: () => new Worker(new URL('./worker.ts', import.meta.url), { type: 'module' }),
    size: POOL_SIZE,
  });
}
