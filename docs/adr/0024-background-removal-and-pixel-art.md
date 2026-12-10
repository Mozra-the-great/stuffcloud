# ADR 0024: Background removal and pixel-art filter: U²-Netp on ONNX Runtime Web (one thread), fetched on first use from our own origin; BiRefNet-lite measured, not shipped

- Status: Accepted
- Date: 2026-12-10
- Decided in: issue [#21](https://github.com/Mozra-the-great/stuffcloud/issues/21) (T-16),
  [SPEC 7](../SPEC.md#7-toolbox) and SPEC 16.4
- Supersedes: nothing. It settles the "U²-Netp by default, BiRefNet-lite opt-in" line of SPEC 7 and 16.4 with numbers, and applies
  [ADR 0012](0012-tool-registry-and-worker-pool.md) (one directory per tool, workers), [ADR 0017](0017-offline-service-worker.md) (the service worker's
  runtime cache), [ADR 0018](0018-pdf-password-and-metadata.md) (a WebAssembly file read by `loadAsset`) and
  [ADR 0019](0019-image-editing.md) / [ADR 0021](0021-image-convert-compress.md) (the image pipeline in `src/images`).

## Context

T-16 asks for two image tools: one that removes the background of a picture with a model that runs in the browser, and a pixel-art filter.
The background remover needs a model, and a model is the one kind of asset that bypasses both licence gates (`cargo deny` and
`scripts/ci/license_gate.py` see packages, not weights), so the issue asks for a spike first: choose a model whose **weights and code** are
GPL-3.0-compatible, compare candidates by size, quality, time and memory, and decide how the file is delivered (lazily, with progress,
cached, from our own origin, never from a third-party CDN; the privacy check of the end-to-end suite lets nothing else through). If no
candidate is acceptable, the ADR says so and the removal is deferred. The pixel-art filter needs no model, only a decision about what
"deterministic" means for a palette and for dithering.

Candidates, from SPEC 7:

| Candidate | Weights | Code of the model | Size | Verdict before measuring |
| --- | --- | --- | --- | --- |
| U²-Netp | Apache-2.0 | Apache-2.0 (https://github.com/xuebinqin/U-2-Net) | 4.57 MB (`u2netp.onnx`) | on the allow list; the ONNX file is a conversion made by the rembg project (MIT; the converter is not shipped) |
| BiRefNet-lite | MIT (https://huggingface.co/ZhengPeng7/BiRefNet_lite) | MIT | 114.5 MB (fp16 ONNX of `onnx-community/BiRefNet_lite-ONNX`) | on the allow list |
| `@imgly/background-removal` | its own licence (GPL/AGPL with a commercial dual licence, SPEC 7) | | | excluded by SPEC 7 |
| MODNet | conflicting licence statements (SPEC 7) | | | excluded by SPEC 7 |

The runtime is ONNX Runtime Web (`onnxruntime-web` 1.31.1, MIT). Its WebAssembly file is 14.8 MB (3.6 MiB gzip).

## The test set and how it was measured

There is no licence-clean set of photographs in the repository, and a downloaded one would need its own licence check per picture. The set is
therefore **generated** (`web/apps/web/perf/background-set.ts`, seeded random numbers, nothing third-party in it): five pictures of
512 x 384 pixels, an object of a known shape (blob, star, rounded rectangle, ring, figure) with a textured fill on a gradient, noisy or
checkered background. The truth is the mask of the shape. Quality is the **overlap of the found area with the truth** (intersection over union
at an alpha of 50 %, "IoU") and the mean absolute difference of the alpha from the truth. `web/apps/web/perf/background-models.ts` runs a model
over the set (`node perf/background-models.ts --model <file> --kind u2netp|birefnet-lite`) and prints one JSON object; the numbers below are
from it. Environment: Windows 11, x64, Node 24.16, `onnxruntime-web` 1.31.1 with the `wasm` build, one thread, SIMD; the browser numbers are
Chromium 159 (Playwright's) against the production build served from `localhost`.

A generated set says whether the pipeline is right and how the models compare on clean shapes; it does **not** say how well a model cuts out a
dog on a lawn. The spike therefore decides on licence, size and cost, which are exact, and uses the quality numbers to rule out a pipeline
error, not to promise a result on photographs.

## Measurements

| | U²-Netp | BiRefNet-lite (fp16) |
| --- | --- | --- |
| File | 4,574,861 B (4.4 MiB), 4,237,634 B gzip | 114,538,221 B (109 MiB) |
| Input | 320 x 320, any picture is stretched to it | 1024 x 1024 fixed (the file has no dynamic axes; 512 and 768 are refused by the model) |
| Load (Node, WebAssembly) | 258 ms | 4,435 ms |
| One picture (Node) | 1,379 ms mean (1,350 to 1,432) | does not run |
| Peak memory (Node RSS) | 327 MiB | 3,954 MiB, then `std::bad_alloc` in `OrtRun` |
| IoU on the five pictures | 0.996, 0.986, 0.995 (blob, star, rounded rectangle), 0.747 (ring), 0.139 (figure on a checkered ground); mean 0.773 | none |
| One cut in Chromium, 512 x 384, from the click to the result | 2.4 s the first time (with the 19 MB download from `localhost`), 1.9 s after that | not measured |

What the numbers say:

- **U²-Netp is cheap and good on clean shapes** and weak where the background has the same structure as the subject (the checkered ground:
  0.139). That is the known limit of a 4.6 MB salient-object model; the page says that it works best with one clear subject.
- **BiRefNet-lite does not run in the runtime this app can ship.** The WebAssembly build is wasm32 (at most 4 GiB of memory) and runs on
  the CPU provider; at its fixed 1024 x 1024 input the model needs more than that and the run fails with `std::bad_alloc` after reaching
  3.9 GiB. The float16 `Sub` nodes of the file also have no CPU kernel in this build (the runtime warns "could not find a CPU kernel and
  hence can't constant fold" while loading), so the file is not made for this provider. It is 114.5 MB, and the other model and WebAssembly files of the register are committed: a file this size
  would be in every clone. A run on the GPU (WebGPU, the `webgpu` build of the runtime) might work; it is
  not measured here, and WebGPU is not available in every browser.
- **One thread.** The multi-threaded build needs `SharedArrayBuffer` and so cross-origin isolation (`COOP`/`COEP`), which would change the
  headers of every page of the app; the single-thread run of U²-Netp takes about 1.4 s, which is acceptable. The page never
  asks the runtime for a thread (`env.wasm.numThreads = 1`, `proxy = false`).

## Decision

1. **U²-Netp is the model**, `u2netp.onnx` (SHA-256 `309c8469…ddd8`) committed in `web/apps/web/src/assets/models/` with the Apache-2.0 text next
   to it, registered in `docs/THIRD-PARTY-ASSETS.md` with its source, version and hash, and pinned by `tests/tools/image-background-assets.test.ts`.
   The runtime is `onnxruntime-web` 1.31.1 (exact version), its `wasm` build (no threads) and its file `ort-wasm-simd-threaded.wasm`, registered
   the same way.
2. **BiRefNet-lite is not shipped** and the opt-in of SPEC 7 stays open as a follow-up: it needs another runtime (WebGPU), a delivery that
   is not a 114 MB file in the repository (an operator-provided file from the admin settings is the likely shape) and a licence check of the
   exact file at that time. Issue [#298](https://github.com/Mozra-the-great/stuffcloud/issues/298) tracks it.
3. **Two tools, `image-background` and `image-pixelate`**, because they share nothing but the picture: one needs the model and a download, the
   other is pure code and needs no download at all, and a visitor who wants only the pixel filter should not load a 19 MB runtime. They share the
   picture reading (`src/images/picture.ts`).
4. **Delivery of the model.** Nothing is downloaded when the page opens, and nothing when a picture is added: the model and the runtime are
   fetched **by the worker when the first picture is cut**, from our own origin (`/assets/<name>-<hash>.onnx|wasm`, immutable), by `loadAsset`: a plain `GET`,
   no credentials, no redirect, size-pinned, with the bytes read reported as progress. The page shows the size before (about 7.7 MiB gzip: what the
   server sends) and says so after the cut ("the model is already in this browser"). **It is cached by the service worker**
   (ADR 0017: `/assets/<file>`, one path segment, cache-first at runtime), so the second visit and an offline visit need no network; the
   end-to-end spec `image-background-offline.spec.ts` stops the server after the first cut and cuts again. The runtime is handed the
   WebAssembly bytes (`env.wasm.wasmBinary`) so it fetches nothing on its own, and the privacy check sees exactly two `GET`s of `/assets/`.
   Cancelling a cut ends the worker (the pool's cancel is a `terminate`), so the next cut loads the model again, from the cache.
5. **The pipeline.** The picture is stretched to 320 x 320, laid on white where it is transparent, divided by its brightest value and
   normalised per channel with the ImageNet mean and spread, which is what the U²-Net authors trained with (`matte.ts`); the output
   (`d1`, after a sigmoid) is normalised to its own minimum and maximum and stretched over the picture with bilinear interpolation to become
   the alpha. **Edges** are a setting: *soft* keeps the model's gradient, *sharp* steepens it around 0.5 by a slope that grows with the size of
   the picture, so the edge stays about a pixel wide whatever the resolution. The result is a PNG without metadata (the filter of ADR 0021)
   and the colours of the picture are not touched, only the alpha.
6. **The pixel-art filter** (`image-pixelate`) is pure code in a worker, **deterministic by construction**: no random numbers, no floating point in a
   decision that sorts or compares, ties broken by a fixed rule. The picture is divided into a grid of the chosen number of cells across
   (2 to 512; rows follow from the aspect ratio) and each cell takes the **average colour of the pixels it covers** (alpha below 128 makes
   the cell transparent). The **palette** (none, or 2 to 256 colours) is built by **median cut** over the histogram of the grid's colours (a
   box is cut where it is widest, at the median of its pixels, ties to the lower channel and the lower value) and every cell takes the nearest
   palette colour (the first one wins a tie). **Dithering** is *none*, *ordered* (a 4 x 4 Bayer matrix with an integer spread of about the
   distance between two palette colours) or *error diffusion* (Floyd and Steinberg in sixteenths, left to right and top to bottom, in integers);
   it is applied only when the colours were reduced, so a picture that needs no palette is never dithered. The result is the grid, each cell
   a block of 1, 2, 4, 8 or 16 pixels or as large as the original, saved as a PNG; the size is checked against the 50 MP guard **before** the
   work starts. The same picture and settings give the same file, byte for byte, and the end-to-end spec downloads it twice to check.
7. **Budgets** by the rule of `docs/PERFORMANCE.md` (the larger of the two builds plus 140 B, rounded up): `image-background` 24 KiB script and
   7,904 KiB assets (worker code, the model and the runtime, gzip: 7.7 MiB, what a visitor can download); `image-pixelate` 26 KiB script and 7 KiB
   assets. The shell does not change except for the tools' names and descriptions in its catalogue.

## Consequences

- Positive: a transparent PNG from a picture, without a server and without a third party seeing it, with a model that is on the allow list
  (weights and code), a download that happens once and only when it is needed, works offline afterwards. The pixel filter costs nothing to
  download and gives the same file every time.
- Negative: **19.4 MB (7.7 MiB gzip) at the first cut**, and a runtime that takes a second or two per picture on one thread. U²-Netp is not
  a state-of-the-art model: hair, fur and a background like the subject give rough results (the page says so; BiRefNet is the follow-up).
  `protobufjs`, a dependency of the runtime, has an install script that is turned off (`allowBuilds` in `pnpm-workspace.yaml`); nothing in
  the build runs third-party install code.
- Enforced elsewhere: unit, property and mutation tests of both tool directories; the real model runs inside the unit tests (the
  segmenter test and the worker test load `u2netp.onnx` and the runtime from disk); `tests/tools/image-background-assets.test.ts` (sizes, hashes,
  register rows, the version of `onnxruntime-web`, the licence text); the end-to-end specs of both tools (Chromium and Firefox, axe, keyboard-only,
  320 px, reduced motion, the privacy check) and `image-background-offline.spec.ts`; the budget check; the licence gate.

## Open points

- BiRefNet-lite as an opt-in (WebGPU or an operator-provided file): [#298](https://github.com/Mozra-the-great/stuffcloud/issues/298).
- The quality of U²-Netp on photographs is not measured: there is no licence-clean set of photographs in the repository. A set with the
  licence of each picture checked would let this ADR (and the page's text) say more.
- Re-check the licence of the exact weights when the model is replaced, and the runtime's third-party notices when `onnxruntime-web` is bumped.

## Alternatives considered

- **BiRefNet-lite as the default**: measured, does not run (above).
- **The full U²-Net** (176 MB): the same family as U²-Netp, forty times the file for a modest gain; not measured.
- **`@imgly/background-removal`**: GPL/AGPL with a commercial dual licence, excluded by SPEC 7; **MODNet**: conflicting licence statements, excluded by SPEC 7.
- **The multi-threaded runtime**: needs cross-origin isolation for the whole app; the single-thread run is fast enough for U²-Netp.
- **The WebGPU runtime for U²-Netp**: not needed at 1.4 s, not available in every browser.
- **Fetching the model from a CDN or from Hugging Face**: forbidden by the privacy rule (own origin only) and by SPEC 7.
- **One tool with two tabs**: a visitor who wants the pixel filter would load the model's code; the two share only `picture.ts`.
- **A random-seeded palette (k-means) or a diffusion with random error**: not deterministic; median cut and the fixed matrices are.

## Links

- Issue [#21](https://github.com/Mozra-the-great/stuffcloud/issues/21); [ADR 0012](0012-tool-registry-and-worker-pool.md),
  [ADR 0017](0017-offline-service-worker.md), [ADR 0018](0018-pdf-password-and-metadata.md), [ADR 0019](0019-image-editing.md),
  [ADR 0021](0021-image-convert-compress.md); `docs/THIRD-PARTY-ASSETS.md`; `docs/PERFORMANCE.md`;
  `web/apps/web/perf/background-set.ts`, `web/apps/web/perf/background-models.ts`.
