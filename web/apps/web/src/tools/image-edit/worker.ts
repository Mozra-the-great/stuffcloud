import { serveWorker } from '@stuffcloud/tools';
import { decodeRaster, encodeRaster } from '../../images/codec.ts';
import { createEditTask, isEditJob, transferOf } from './task.ts';
import type { EditJob, EditResult } from './types.ts';

serveWorker<EditJob, EditResult>(createEditTask({ decode: decodeRaster, encode: encodeRaster }), {
  accepts: isEditJob,
  transfer: transferOf,
});
