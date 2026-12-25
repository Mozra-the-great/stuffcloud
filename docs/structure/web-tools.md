# Web app: tools

How to add a tool: CLAUDE.md, "Tools", and ADR 0012.

- `web/apps/web/src/images`: what the image tools share, see below
- `web/apps/web/src/pdf`: what the PDF tools share, see below
- `web/apps/web/src/tools/<id>/`: one directory per tool: `manifest.ts` + `Tool.svelte`
- `web/apps/web/src/wasm`: loads a WebAssembly file of the build, the one place of the tools that reads a file over the
  network; ADR 0018
- `web/apps/web/tools.config.json`: disabled tools

## `web/apps/web/src/pdf`

ADR 0013; the network scan covers it like `src/tools`.

- `engine.ts`: engine on pdf-lib
- `ops-worker.ts`, `runners.ts`, `thumbs-worker.ts`: workers + pools
- `PageGrid.svelte`: page grid on kern's SelectGrid
- `thumbnails.ts`: pictures on pdf.js
- `zip.ts`: ZIP writer, for the upload to a site too

## `web/apps/web/src/images`

ADR 0019, ADR 0021; scanned and mutated like `src/tools`.

- `*-credits.ts`: read author and copyright from the blocks; ADR 0029
- `attach-exif.ts`: writes a new EXIF block; ADR 0029
- `avif-encoder.ts`: the AVIF encoder; ADR 0021
- `avif.ts`: the AVIF header reader; ADR 0021
- `codec.ts`: the browser codec; ADR 0019
- `formats.ts`: formats; ADR 0019
- `limits.ts`: limits; ADR 0019
- `metadata-blocks.ts`: finds the blocks of author and copyright, which are kept on request; ADR 0029
- `png-optimiser.ts`: the PNG optimiser (jSquash WASM); ADR 0021
- `raster.ts`: the RGBA `Raster`; ADR 0019
- `sniff.ts`: sniffing the header; ADR 0019
- `strip.ts`: the per-format metadata filters; ADR 0021

## `web/packages/tools`

- `src/capabilities.ts`: capabilities
- `src/define.ts`: `defineTool`
- `src/manifest.ts`, `src/schema.ts`: manifest schema
- `src/serve-worker.ts`: `serveWorker`, the worker's side of the pool
- `src/stickers.ts`: stickers
- `src/worker-pool.ts`: worker pool, `createWorkerPool`
