import { createWorkerPool, type WorkerPool } from '@stuffcloud/tools';
import { MAX_PIXELS } from '../../images/limits.ts';
import type { EditJob, EditResult } from './types.ts';

/** Workers for reading headers, drawing the preview and editing. Two: a header never waits behind a large picture and small pictures go through side by side; every worker holds the picture it works on. */
export const POOL_SIZE = 2;

/**
 * The pixels of the pictures that are in memory at once, whatever the number of workers: two jobs run side by side
 * when their pictures together are no larger than the largest one the tool takes (`MAX_PIXELS`), so two small
 * pictures go through at the same time and two of 50 MP one after the other. Measured in
 * `docs/PERFORMANCE.md` ("Memory of two large edits"): two 50 MP edits at once needed about twice the memory of one.
 */
export const POOL_CAPACITY = MAX_PIXELS;

/** Starts the pool when the tool needs it; call `terminate()` when the page goes away. */
export function createEditPool(): WorkerPool<EditJob, EditResult> {
  return createWorkerPool<EditJob, EditResult>({
    create: () => new Worker(new URL('./worker.ts', import.meta.url), { type: 'module' }),
    size: POOL_SIZE,
    capacity: POOL_CAPACITY,
  });
}
