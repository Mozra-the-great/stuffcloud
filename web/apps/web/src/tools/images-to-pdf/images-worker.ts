import { serveWorker } from '@stuffcloud/tools';
import { decodeInBrowser } from './decode.ts';
import { createImagesTask, isImagesInput, transferOf } from './task.ts';
import type { ImagesInput, ImagesOutput } from './types.ts';

serveWorker<ImagesInput, ImagesOutput>(createImagesTask({ decode: decodeInBrowser }), {
  accepts: isImagesInput,
  transfer: transferOf,
});
