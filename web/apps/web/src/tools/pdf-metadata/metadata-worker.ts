import { serveWorker } from '@stuffcloud/tools';
import { isMetadataInput, runMetadataTask, transferOf } from './task.ts';
import type { MetadataInput, MetadataOutput } from './types.ts';

serveWorker<MetadataInput, MetadataOutput>(runMetadataTask, {
  accepts: isMetadataInput,
  transfer: transferOf,
});
