import { serveWorker } from '@stuffcloud/tools';
import { decodeRaster, encodeRaster } from '../../images/codec.ts';
import { createPixelTask, isPixelJob, transferOf } from './task.ts';
import type { PixelJob, PixelResult } from './types.ts';

serveWorker<PixelJob, PixelResult>(
  createPixelTask({ decode: decodeRaster, encode: encodeRaster }),
  {
    accepts: isPixelJob,
    transfer: transferOf,
  },
);
