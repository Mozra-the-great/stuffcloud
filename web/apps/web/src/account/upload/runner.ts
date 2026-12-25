import { createWorkerPool, type WorkerPool } from '@stuffcloud/tools';
import type { Bundle, SiteFile } from './bundle.ts';

export type BundleRunner = Pick<WorkerPool<readonly SiteFile[], Bundle>, 'run' | 'terminate'>;

/** One worker: a second archive is never made at the same time. It starts with the first folder. */
export function createBundleRunner(): BundleRunner {
  return createWorkerPool<readonly SiteFile[], Bundle>({
    create: () => new Worker(new URL('./bundle-worker.ts', import.meta.url), { type: 'module' }),
    size: 1,
  });
}
