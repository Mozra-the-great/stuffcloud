import { serveWorker } from '@stuffcloud/tools';
import { browserCodec } from './codec.ts';
import { createCompressTask, isCompressJob, transferOf } from './task.ts';
import type { CompressJob, CompressResult } from './types.ts';

serveWorker<CompressJob, CompressResult>(createCompressTask({ codec: browserCodec }), {
  accepts: isCompressJob,
  transfer: transferOf,
});
