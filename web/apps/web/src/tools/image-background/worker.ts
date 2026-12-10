import { serveWorker } from '@stuffcloud/tools';
import { decodeRaster, encodeRaster } from '../../images/codec.ts';
import { createCutTask, isCutJob, transferOf } from './task.ts';
import { segmenter } from './runtime.ts';
import type { CutJob, CutResult } from './types.ts';

serveWorker<CutJob, CutResult>(
  createCutTask({ decode: decodeRaster, encode: encodeRaster, segmenter }),
  { accepts: isCutJob, transfer: transferOf },
);
