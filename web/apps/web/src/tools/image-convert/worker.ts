import { serveWorker } from '@stuffcloud/tools';
import { decodeRaster, encodeRaster } from '../../images/codec.ts';
import { createConvertTask, isConvertJob, transferOf } from './task.ts';
import type { ConvertJob, ConvertResult } from './types.ts';

// The two WebAssembly codecs are separate chunks that load on their first use (ADR 0021): a worker
// that only reads headers or saves JPEG never fetches them.
serveWorker<ConvertJob, ConvertResult>(
  createConvertTask({
    decode: decodeRaster,
    encode: encodeRaster,
    encodeAvif: async (raster, quality) =>
      (await import('../../images/avif-encoder.ts')).encodeAvif(raster, quality),
    optimisePng: async (png) => (await import('../../images/png-optimiser.ts')).optimisePng(png),
  }),
  { accepts: isConvertJob, transfer: transferOf },
);
