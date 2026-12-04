import { createWorkerPool, type WorkerPool } from '@stuffcloud/tools';
import type { ImagesInput, ImagesOutput } from './types.ts';

/** Workers for reading image headers and building the PDF. Two: a build must not wait behind a header check. */
export const POOL_SIZE = 2;

/** Starts the pool when the tool needs it; call `terminate()` when the page goes away. */
export function createImagesPool(): WorkerPool<ImagesInput, ImagesOutput> {
  return createWorkerPool<ImagesInput, ImagesOutput>({
    create: () => new Worker(new URL('./images-worker.ts', import.meta.url), { type: 'module' }),
    size: POOL_SIZE,
  });
}
