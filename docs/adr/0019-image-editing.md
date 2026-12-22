# ADR 0019: Image editing: the browser decodes and saves, own code changes the pixels

- Status: Accepted
- Date: 2026-12-09
- Decided in: issue [#19](https://github.com/Mozra-the-great/stuffcloud/issues/19) (T-14),
  [SPEC 7](../SPEC.md#7-toolbox)
- Supersedes: nothing. It applies [ADR 0004](0004-client-side-tools.md) (client-side tools) and
  [ADR 0012](0012-tool-registry-and-worker-pool.md) (registry, worker pool) to the first image
  editor, and builds on the image decoding of [ADR 0013](0013-pdf-tools.md) (addendum, T-11).

## Context

T-14 brings the tool "resize, crop, rotate" for pictures: JPEG, PNG, WebP, GIF and BMP in, a picture
of the same kind or PNG, JPEG or WebP out. A visitor turns and flips the picture, crops it freely or
to a ratio, sets a size in pixels or in percent, chooses the format and the quality, and gets the
file. Several pictures go through the same settings and come back as a ZIP. The issue lists "Canvas,
wasm-vips" as candidates. The tool has to keep the privacy promise of ADR 0004 (nothing leaves the
browser), stay usable on a phone, work with the keyboard alone (WCAG 2.2, 2.5.7: a drag needs a
single-pointer alternative), and be testable to the standard of the repository (mutation tests with
no surviving mutant, coverage floor of 95 %). More image tools (T-15, #20: convert, compress, strip EXIF; T-16, #21: background removal and
pixel-art filter) will follow and want the same pieces.

## Decision

1. **The browser decodes and saves; stuffcloud's code changes the pixels.** A worker reads the file
   with `createImageBitmap(file, { imageOrientation: "from-image" })`, draws it once on an
   `OffscreenCanvas` and takes the RGBA bytes (`src/images/codec.ts`, the only file of the image
   tools that touches a canvas). It saves the result with `OffscreenCanvas.convertToBlob` as PNG,
   JPEG or WebP. In between, everything is pure TypeScript on a `Raster` (width, height, RGBA bytes,
   `src/images/raster.ts`): the turn, flip and crop in one pass (`transform.ts`, the eight
   orientations of a rectangle, written as "mirror, then quarter turns") and the resize
   (`resample.ts`). No new dependency, no WASM, no model file.
2. **The resize is exact, separable and independent of the browser.** Shrinking uses the area
   average (every source pixel gives its share to the new pixel it covers, so a flat colour stays
   that colour and nothing is lost to aliasing); enlarging uses Catmull-Rom, with the taps past an
   edge folded onto the edge pixel. Colours are weighted by opacity, so a clear pixel with a stray
   colour does not tint its neighbours; a picture without transparency takes a faster path with the
   same numbers. Weights are computed once per axis; the pass that makes the picture smaller goes
   first, so the intermediate image never exceeds the larger of the two. Because the arithmetic is
   ours, a unit test can compare every result against a plain reference implementation, and the
   output is the same in Chromium and Firefox. (`drawImage` scaling is not: the interpolation of a
   canvas is left to the browser and differs between engines and `imageSmoothingQuality` levels.)
3. **What the browser's decoder does is part of the behaviour.** The EXIF orientation is applied at
   decode, so the picture the visitor sees, the size the tool reports and the saved file agree (the
   size comes from the header with the orientation, `src/images/sniff.ts`). Colours are converted to
   sRGB by the decoder; an animated GIF or WebP gives its first frame; metadata (EXIF, GPS,
   thumbnails, colour profiles) is gone from the result because a canvas re-encode does not write
   it. The tool says nothing more than that in its description; the unit and end-to-end tests assert
   the orientation and the absence of the input's metadata.
4. **Formats.** PNG, JPEG, WebP are written; the picture's own format is kept for JPEG and WebP, and
   GIF and BMP become PNG (`sameFormat`). A browser that answers a request for WebP with PNG
   (Safari before 17 on some paths) is detected by the type of the returned blob and reported as
   "this browser cannot save WebP" (`FormatUnsupportedError`), never saved under the wrong name.
   A JPEG has no transparency: transparent pixels are laid on white before the encoder sees them,
   and the page says so next to the format choice. The quality (1 to 100) is shown for the lossy
   formats only.
5. **Limits, because a decoded picture is four bytes a pixel.** One picture: 50 megapixels and 16384
   pixels on a side (`src/images/limits.ts`); the same limit applies to the result, which is
   computed from the header before the picture is decoded, so an impossible request fails at once
   with a sentence. One file: 128 MiB; one job: 100 files, 512 MiB together; results: 1 GiB
   together. An edit holds the source, the changed copy and the encoder's own copy at the same time
   (up to about 600 MB for a 50 MP picture) and two workers may run, which is why the pool has two
   workers (a preview must not wait behind a large edit) and no more. A memory error of the browser
   (`RangeError` "allocation failed") becomes the sentence "not enough memory", not a stack trace.
6. **The tool's pieces.** One pool of two workers with three jobs (`inspect`: header only, no
   decoding; `preview`: a copy that fits 1024 pixels, drawn on a canvas of the page; `edit`). Every
   job message is checked by `isEditJob` before it is used, as `serveWorker` requires. The page
   holds no pixels of the full picture. The checksum the ZIP writer needs is computed in the worker,
   where the bytes are.
7. **A crop is operable without a pointer.** The frame over the preview is kern's `SelectionFrame`
   (kern 0.18.0, kern#233; its rectangle geometry `clampRect`, `setSide`, `centredRatioRect`, `isSelectionRect`
   is kern's too) and can be dragged by pointer; the way that needs no dragging is four number fields
   (left, top, width, height) next to it, plus presets (free, original, 1:1, 4:3, 3:2, 16:9). Both
   change the same rectangle. The frame is used with `decorative`: it has no tab stop and no keyboard
   route of its own and is hidden from assistive technology (`aria-hidden`), so there is exactly one
   keyboard route per action, the fields, and a change is announced in the tool's live region. With a
   ratio, typing one side moves the other. A batch can only use a ratio (centred on each picture),
   because pixel numbers belong to one picture. A worker that imports kern's geometry makes the
   worker build run the Svelte plugin too (`worker.plugins` in `vite.config.ts`), because kern's index
   file re-exports the components; the bundler drops what the worker does not use.
8. **Shared code lives in `src/images/`.** `sniff.ts` (from `images-to-pdf`), `formats.ts` (from
   `pdf-to-images`), `limits.ts`, `raster.ts`, `codec.ts`. `src/images` is in the scope of the
   StrykerJS run (every mutant caught) and in the scan that keeps network APIs out of tool code.
   The tool-specific code is in `src/tools/image-edit/` (the orientation group D4, the presets, the plan,
   the resampling); the generic selection frame and its geometry come from kern.

## Consequences

- Positive: no dependency, no download beyond the tool's own few KiB of script, same result in every
  browser (the pixel code is ours and tested against references and properties: four quarter turns
  are the identity, a constant picture stays constant, a crop lies inside the frame, the flip group
  laws hold); the keyboard route has no weaker functions than the pointer route; the next image
  tools (convert, compress) start from a tested decode/encode seam and replace only `codec.ts` if
  they need a codec of another kind (AVIF, MozJPEG through WASM).
- Negative: the quality and the speed of the encoders are the browser's (a canvas JPEG is not
  MozJPEG; there is no control over chroma subsampling, no progressive JPEG, no lossless WebP, no
  AVIF); the browser's decoder decides which pictures can be read (a CMYK JPEG fails in Chromium
  and Firefox, and the tool says so); CPU time is JavaScript, not SIMD: the resize of a 20 MP
  picture was measured at the numbers in `docs/PERFORMANCE.md`. A 50 MP picture needs a few hundred
  MB, which a phone may refuse; the sentence for that is tested.
- Enforced elsewhere: the end-to-end spec uploads real pictures made in the browser and checks the
  pixels of the downloaded files (turned, cropped, resized, flattened onto white for JPEG) and that
  no request carries a piece of an upload; the axe gate and the keyboard walk run for every state.

## Open points

None. A WASM codec (wasm-vips, jSquash) is a later decision for the convert and compress tool
(T-15, #20), which can replace `src/images/codec.ts` without touching the pixel code.

Addendum (2026-12-10): decided in [ADR 0021](0021-image-convert-compress.md): the browser stays the codec for PNG, JPEG and WebP;
AVIF output and PNG optimisation come from two jSquash WebAssembly modules, loaded only when used.
The resampling (`resample.ts`), described under decision 8 as tool-specific code of `src/tools/image-edit/`, now lives in
`src/images/` with the other shared code, because the converter's comparison uses it too.

Addendum (2026-12-22, issue #279): follow-ups of the first review, none of which changes a decision above.

- **The frame and the finger (decision 7).** The frame uses `touch-action: none` on its whole box, so with a free crop (the whole
  picture) a swipe over the preview could not scroll the page. Starting without a frame was already so (no crop is the default), and
  letting only the corner handles take the finger needs a change in kern. So on a device with a touch screen (`(any-pointer: coarse)`)
  the frame is shown but does not take a finger until the visitor ticks "Move the frame by touch" (a checkbox with a hint, a tab stop,
  off by default); the presets and the number fields stay the way to set it without dragging. A mouse or a pen drags it at once, as
  before: while one hovers over the preview the frame takes the pointer (`pointer.ts`), so a laptop with both loses neither. A
  batch never drags it.
- **The status of a turn (decision 7).** The live region said the same words at every press of "Rotate right", and some screen
  readers do not read an unchanged text again. Every turn and flip now says where the picture stands as well ("Rotated right. Now turned
  90° clockwise." / "... Now mirrored and turned 180° clockwise."); one button pressed twice always changes the orientation, so two
  presses never give the same text (a unit test goes through all eight orientations and all four buttons, in both languages).
- **The place of the preview (decision 6).** The preview took no room until it was drawn and then pushed everything below it down. A
  button that was being pressed at that moment moved away from the pointer and lost its click (reproduced in Chromium and Firefox; the
  same symptom as #325 in the PDF tools). The size is known from the header, so the place is kept from the start.
- **Memory (decision 5).** The measurement is in `docs/PERFORMANCE.md` ("Memory of two large edits", `perf/image-memory.ts`):
  an edit of 50 MP needs about 0.45 to 0.5 GiB, two at once 1.1 GiB. So previews and edits pass a gate in front of the pool
  (`gate.ts`): pictures that together have at most 50 megapixels, the size of the largest one, are worked on at the same time,
  larger ones one after the other. The pool still has two workers, so small pictures go through side by side, and a header, which
  holds no pixels, does not pass the gate. The gate is the editor's own and not an option of the shared `WorkerPool`: that was tried
  and cost every tool with a pool 100 to 160 B, which took `hash` and `pdf-merge` past their budgets.

## Alternatives considered

- **wasm-vips** (the second candidate of the issue): one library for decode, resize and encode with
  excellent quality and speed. Rejected for this tool: about 7 MB of WASM to download for a crop,
  LGPL-licensed libvips parts that need a per-version licence check and attribution, a worker that
  needs cross-origin isolation for threads (conflicts with the strict-CSP/static hosting setup of
  ADR 0017) and an API that is hard to mutation-test. Its strengths (AVIF, quality) matter for
  convert and compress, where it can come back through the `codec.ts` seam.
- **jSquash** (per-codec WASM from the Squoosh project): small modules per format, but each format is
  a separate download, and the pixel work (resize, rotate) is still ours to write: it would add the
  weight without removing the work.
- **`drawImage` for turning and resizing** (pure Canvas): the least code, but the interpolation
  depends on the browser, a large reduction in one step aliases, `imageSmoothingQuality` is not
  honoured everywhere, and the result cannot be unit-tested without a browser. It would also leave the
  crop, the flip and the size computations without a reference to test against.
- **`createImageBitmap` with `resizeWidth`/`resizeHeight`**: the same dependence on the browser, and
  the option set differs between engines.
- **Decoding on the main thread**: simpler, but a 20 MP picture blocks the page for seconds, and the
  worker pool already exists (ADR 0012).

## Links

- [SPEC 7](../SPEC.md#7-toolbox), [ADR 0004](0004-client-side-tools.md),
  [ADR 0012](0012-tool-registry-and-worker-pool.md), [ADR 0013](0013-pdf-tools.md),
  [ADR 0017](0017-offline-service-worker.md), [`docs/PERFORMANCE.md`](../PERFORMANCE.md),
  [`docs/ACCESSIBILITY.md`](../ACCESSIBILITY.md)
- Issues [#19](https://github.com/Mozra-the-great/stuffcloud/issues/19) (this tool), #20
  (convert, compress, strip EXIF), kern#233 (selection frame, kern 0.18.0)
