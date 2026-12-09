import { serveWorker } from '@stuffcloud/tools';
import { loadQpdf } from './load.ts';
import { createProtectTask, isProtectInput, transferOf } from './task.ts';
import { randomOwner } from './owner.ts';
import type { ProtectInputMessage, ProtectOutputMessage } from './types.ts';

serveWorker<ProtectInputMessage, ProtectOutputMessage>(
  createProtectTask({ load: loadQpdf, randomOwner }),
  { accepts: isProtectInput, transfer: transferOf },
);
