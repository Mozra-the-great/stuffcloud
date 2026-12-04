import { createWorkerPool, type WorkerPool } from '@stuffcloud/tools';
import type { ProtectInputMessage, ProtectOutputMessage } from './types.ts';

/** One worker: a job holds the whole file in the memory of its qpdf instance, and the engine is downloaded once per worker. */
export const POOL_SIZE = 1;

/** Starts the pool when the tool needs it; call `terminate()` when the page goes away. */
export function createProtectPool(): WorkerPool<ProtectInputMessage, ProtectOutputMessage> {
  return createWorkerPool<ProtectInputMessage, ProtectOutputMessage>({
    create: () => new Worker(new URL('./protect-worker.ts', import.meta.url), { type: 'module' }),
    size: POOL_SIZE,
  });
}
