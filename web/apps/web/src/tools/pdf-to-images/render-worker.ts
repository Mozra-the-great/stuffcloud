import { serveWorker } from '@stuffcloud/tools';
import { createRenderTask, isRenderInput } from './task.ts';
import type { RenderInput, RenderOutput } from './types.ts';

serveWorker<RenderInput, RenderOutput>(
  createRenderTask({
    createCanvas: (width, height) => new OffscreenCanvas(width, height),
    // pdf.js parses in a worker of its own (a file of the app, same origin, no CDN; ADR 0013).
    createParserWorker: () =>
      new Worker(new URL('pdfjs-dist/legacy/build/pdf.worker.min.mjs', import.meta.url), {
        type: 'module',
      }),
  }),
  { accepts: isRenderInput },
);
