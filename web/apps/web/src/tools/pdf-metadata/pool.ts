import { createWorkerPool, type WorkerPool } from '@stuffcloud/tools';
import type { MetadataInput, MetadataOutput } from './types.ts';

/** One worker is enough: a job holds the whole file and nothing else runs next to it. */
export const POOL_SIZE = 1;

/** Starts the pool when the tool needs it; call `terminate()` when the page goes away. */
export function createMetadataPool(): WorkerPool<MetadataInput, MetadataOutput> {
  return createWorkerPool<MetadataInput, MetadataOutput>({
    create: () => new Worker(new URL('./metadata-worker.ts', import.meta.url), { type: 'module' }),
    size: POOL_SIZE,
  });
}
