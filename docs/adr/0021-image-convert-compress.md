# ADR 0021: Image convert and compress: browser codecs first, AVIF and oxipng as WebAssembly, metadata removed by construction

- Status: Partly superseded by [ADR 0028](0028-keep-author-and-copyright.md) (decision 7, no switch to keep metadata; the default stays)
- Date: 2026-12-10
- Decided in: issue [#20](https://github.com/Mozra-the-great/stuffcloud/issues/20) (T-15),
  [SPEC 7](../SPEC.md#7-toolbox)
- Supersedes: nothing. It fills the "open point" of [ADR 0019](0019-image-editing.md) (a WASM codec for convert and compress
  is a later decision) and applies [ADR 0018](0018-pdf-password-and-metadata.md) (how a WebAssembly file is loaded, pinned and
  listed) to two more files.

## Context

T-15 brings the tool "convert, compress, strip EXIF": JPEG, PNG, WebP, GIF, BMP and AVIF in; PNG, JPG, WebP and AVIF out; smaller
files at a quality the visitor sets; no camera, location or other metadata in what comes out; several pictures at once, with a
ZIP. ADR 0019 left the codec question open: the browser's encoders are fast and cost nothing to download, but they are not the best
encoders, and no browser saves AVIF from a canvas. The issue asks to measure first and to add a WebAssembly codec only where it is
clearly better, within the budget rule of `docs/PERFORMANCE.md`. It also asks that "the metadata is gone" is proven by something
that does not share code with the thing that removes it.

## Decision

1. **The browser stays the default codec.** Decode with `createImageBitmap(file, { imageOrientation: "from-image" })`, save PNG,
   JPEG and WebP with `OffscreenCanvas.convertToBlob`, in a worker, through the `src/images/codec.ts` seam of ADR 0019. The tool
   adds no pixel code of its own beyond the comparison (`compare.ts`).
2. **Measured, then two WebAssembly codecs, not four.** A fixed test set (five pictures: grainy photo, clean photo, flat graphic,
   text screenshot, logo with transparency; 640 x 480) was encoded by the browser's encoders (Chromium 159 canvas) and by
   `@jsquash` modules, then compared at equal quality: the size each encoder needs to reach the SSIM, and separately the PSNR, that
   the canvas encoder reaches at its quality 75 and 85 (smaller is better; the canvas file of that point is 100 %).

   | Picture (quality 75 point, SSIM) | canvas JPEG | MozJPEG (default / q0 / q2) | canvas WebP | libwebp WASM (m6) | AVIF (libaom, speed 6), of the canvas WebP |
   | -------------------------------- | ----------- | --------------------------- | ----------- | ----------------- | ---------------------- |
   | grainy photo                     | 27831 B     | 134 % / 109 % / 132 %       | 21038 B     | 98 %              | 72 %                   |
   | clean photo                      | 9904 B      | 119 % / 85 % / 141 %        | 4776 B      | 89 %              | 72 %                   |
   | flat graphic                     | 11651 B     | 97 % / 77 % / 94 %          | 5252 B      | 91 %              | 34 %                   |
   | text screenshot                  | 74396 B     | 89 % / 76 % / 73 %          | 44538 B     | 98 %              | n/a (SSIM not reached) |
   | logo with transparency           |             |                             | 4156 B      | 97 %              | 87 %                   |

   (The AVIF column is the share of the canvas WebP of that row; the text screenshot did not reach the SSIM at any AVIF setting of the
   run. Against the canvas JPEG the AVIF files of the photos and the graphic are 46 to 85 % smaller. The PSNR points and the quality 85
   points give the same picture: MozJPEG is larger than the canvas JPEG in most cells at the same SSIM or PSNR and only smaller on text
   and flat pictures; libwebp WASM is 2 to 11 % smaller than the canvas WebP; AVIF is 13 to 66 % smaller than the canvas WebP, the logo
   with transparency at the low end.) PNG is where the browser is clearly weak: oxipng
   (level 2, lossless, the same pixels) rewrote the canvas PNGs to 77 % (grainy photo), 61 % (clean photo), 55 % (graphic), 8 % (text)
   and 51 % (logo) of their size in 46 to 285 ms for 640 x 480.

   Therefore: **AVIF** (`@jsquash/avif` 2.1.1: libavif and libaom) is added because no browser saves it and it is much smaller;
   **oxipng** (`@jsquash/oxipng` 2.3.0, MIT) is added as an option "smaller PNG files" (on by default) because it is lossless and
   saves 23 to 92 %. **MozJPEG and libwebp are not added**: the gain is within the noise or negative, and the size of the download and
   of the code is not worth it. A later release can revisit this against new numbers; the set and the settings above are what a repeat needs.

3. **How the two files are shipped.** Both are loaded as in ADR 0018: `?url` import of the `.wasm` (a file of the build in `/assets`,
   same origin), `loadAsset(url, { expectedBytes })` with the byte size pinned by a test against the installed package,
   `WebAssembly.compile`, a fresh instance for each picture so that the memory of a large picture is given back and a failed encode
   never leaves a broken module. The AVIF module gets it through the Emscripten glue (`instantiateWasm`; a failed instantiation
   rejects the job and does not hang it). The wasm-bindgen glue of oxipng keeps one instance for the whole worker (its `initSync` returns
   early the second time: the security review found that), so `src/images/oxipng-instance.ts` binds the module's `optimise` export, its
   allocator and its one import to an instance of its own, the part of that glue the call needs, and checks the exports it was written for. They are separate lazy chunks (`import()` in `worker.ts`): a worker that only reads headers or saves
   JPEG never fetches them. The single-threaded builds are used (deep import `@jsquash/avif/codec/enc/avif_enc.js`; of
   oxipng only the `.wasm` file is used), because the `_mt` builds need cross-origin isolation, which the strict-CSP static
   hosting of ADR 0017 does not give, and every emitted `.wasm` counts in the asset budget. `THIRD-PARTY-ASSETS.md` lists both files
   with their sha256 and licences. The first AVIF takes a download of 1.1 MiB gzip, the first optimised PNG of 76 KiB; the page says so
   next to the setting, and the offline service worker keeps the files after the first use (`docs/PERFORMANCE.md`).
4. **Limits that follow from the memory of the two codecs.** libaom needs about 30 bytes a pixel, oxipng about the same, on top of the
   pixels the page holds. Measured on one laptop: 25 MP as AVIF took about 10 s and 0.7 GB, 25 MP through oxipng about 11 s and
   1.4 GB. AVIF output and the PNG optimiser therefore refuse pictures above 25 MP (`MAX_AVIF_PIXELS`, `MAX_OPTIMISE_PIXELS`), checked
   from the header before anything is decoded and once more from the decoded pixels (a file can look smaller than it is: an AVIF
   sequence names one size and the browser decodes another), with a sentence that names the limit and what to do (choose another format, or turn the
   option off). The limits for all image tools (50 MP, 16384 px a side, 128 MiB a file, 512 MiB, 1 GiB of results, 100 files) are
   those of ADR 0019. A `RangeError` or a WebAssembly `RuntimeError` about memory becomes "not enough memory".
5. **AVIF as input has its own header reader.** `src/images/avif.ts` reads the `ftyp` brands and the `ispe` and `irot` properties of
   the ISO base media boxes (largest picture, first rotation as the EXIF-style orientation) with bounds checks at every box, 64-bit and
   zero box sizes handled. The shared `sniffImage` stays without AVIF, so the other image tools do not claim a format they cannot
   save. The browser decodes AVIF (Chromium and Firefox do).
6. **Metadata is removed by construction, and the removal is checked by an independent reader.**
   - Every encoder is given pixels and nothing else, so EXIF (camera, time, GPS position), XMP, comments, IPTC and thumbnails cannot
     get into a file. The EXIF orientation is applied while decoding (`imageOrientation: "from-image"`) and so is not lost: a picture
     stored sideways comes out upright.
   - **The browsers' own encoders add something anyway.** Measured with the reader below: Chromium writes an sRGB colour profile
     (`APP2 ICC_PROFILE`, 472 bytes) into every canvas JPEG and an `ICCP` chunk with a `VP8X` header into every canvas WebP, and
     Firefox writes a private `deBG` chunk into canvas PNGs. A claim "the files carry no metadata" would have been false without the
     next step: every file from a browser encoder, and every optimised PNG (oxipng keeps ancillary chunks, verified), goes through a
     **filter that keeps only what is the picture** (`src/images/strip.ts`): `jpeg-segments.ts` is an allow list: it keeps the frame
     header, the tables (`DHT`, `DAC`, `DQT`, `DRI`, `DNL`), the scans (restart markers and stuffed bytes copied as they are), a plain
     JFIF header without a thumbnail and Adobe's colour flag, and drops every other segment (`APP1` to `APP15`, comments, the reserved
     markers) and everything after the end marker; `png-chunks.ts` keeps `IHDR`, `PLTE`, `tRNS`, `IDAT` and writes the end chunk itself
     (no data), dropping every other chunk and everything after the end; `webp-chunks.ts` keeps `VP8 `, `VP8L` and `ALPH`, drops `ICCP`, `EXIF`, `XMP ` and
     unknown chunks, rewrites the extended header to the transparency flag alone (ten bytes of data exactly) or drops it when nothing needs it,
     and refuses animations. A file the filter cannot read is a failure of that picture ("could not be saved"), never a file passed on. AVIF output has no filter: libavif is
     given pixels only, no Exif or XMP, and the independent reader of the tests checks the real encoder's files (no `Exif` or `mime`
     item, no colour profile) rather than a second parser of the AVIF boxes in the product code.
   - **Colour profiles.** The tool does not keep, add or convert to a profile: the decoder gives the colours as the browser shows them
     (sRGB, after the browser's own colour management), and the file is saved without a profile, which every browser and nearly all
     programs read as sRGB. The page says so ("Colours are converted to sRGB... a picture in another colour space keeps its look in
     browsers but may look slightly different in programs that expect a profile").
   - **The proof.** `tests/metadata-reader.ts` is a separate parser (no import from `src/`) that reads JPEG, PNG, WebP and AVIF bytes and
     reports EXIF, the GPS block, the EXIF thumbnail, XMP, ICC, IPTC, comments, text chunks, time stamps, unknown segments, chunks or
     boxes and trailing data. `tests/metadata-builders.ts` builds files with all of it (a valid TIFF with GPS and an IFD1 thumbnail, an XMP
     packet, an ICC profile, PNG text chunks and `tIME`, WebP `VP8X` with `ICCP`/`EXIF`/`XMP `, AVIF `Exif` and `mime` items). Both sides of the boundary are
     tested: the reader finds every kind in the dirty file, the filter's output is clean and has exactly the same picture (the pixels of a
     decoded PNG are equal, a JPEG or WebP differs from the plain file by nothing). The end-to-end spec uploads real pictures with all
     of it, converts them in Chromium and Firefox (JPEG with orientation 6 on four coloured quarters, PNG, WebP, AVIF both ways, a
     batch) and runs the reader on the downloaded files and the ZIP entries. Property tests with seeded random sets of metadata and
     every prefix of a file cover the filters.
7. **No switch to keep the metadata.** The issue says "strip EXIF", the tool strips it, and there is no setting to leave it in:
   what the tool saves is what the visitor sees. Keeping chosen metadata (for example the copyright field) would need a way to rewrite
   it into the new file and a reader for each format that is correct for untrusted input; it is filed as a follow-up
   ([issue #285](https://github.com/Mozra-the-great/stuffcloud/issues/285)), not half done here.
8. **Batch.** One pool of two workers (`inspect`, `convert`), up to 100 files, a per-file status ("before → after (n % smaller)", the
   reason when it failed, a spinner text while it works), a progress bar for the whole batch in steps (read, saved, compared), a cancel
   button, and one ZIP of the results (`images_converted.zip`, numbered names for equal ones; a result is named `<name>_compressed.<ext>`
   when the format stays and `<name>_converted.<ext>` when it changes, so it never equals the name of the original). One file
   that fails does not stop the others and is counted in the report.
9. **A real comparison.** The picture the visitor looks at (the first, or the one chosen) is converted for real a moment after each change of
   a setting (350 ms after the last change: a slider sends many), in the same job that a batch uses, and the page shows the size of
   the real result, the percentage, a switch between original, result and difference (a grey picture, the largest channel difference
   of each cell eight times stronger, so that small errors can be seen), and the PSNR; the difference compares what the eye sees, with colours weighted by
   opacity. A result that is larger than the original gets a sentence that says so.

## Consequences

- Positive: AVIF and much smaller PNGs for the cost of two lazily loaded files that a visitor who never uses them never downloads
  (shell script +252 B gzip for the name, description and keywords only); the metadata claim is true for every format and tested by an
  independent reader in both browsers; the tool is operable with the keyboard alone and every state passes the axe gate.
- Negative: the first AVIF costs a 1.1 MiB download (3.3 MiB decoded) and a large picture takes seconds; saving AVIF and optimising PNG
  stop at 25 MP; the `.wasm` files and their glue are third-party code that is updated by hand (pinned size, sha256 in
  `THIRD-PARTY-ASSETS.md`); the budget of the tool is large (its `assets` budget is 1367 KiB, almost all of it the AVIF file).
- Enforced elsewhere: the size pins fail when a package update changes a file; the licence gate and `THIRD-PARTY.md` freshness cover
  `@jsquash/*`; the budget check counts both `.wasm` files in the tool's assets; the network scan of `src/images` and `src/tools` keeps
  `fetch` and friends out of tool code (the `.wasm` is loaded through `loadAsset`, a same-origin `GET` of a file of the build).

## Open points

- Keeping chosen metadata (item 7): follow-up issue [#285](https://github.com/Mozra-the-great/stuffcloud/issues/285).
- JPEG XL (`@jsquash/jxl`) and lossy PNG quantisation are not offered; neither is asked for by the issue.

## Alternatives considered

- **MozJPEG and libwebp as WebAssembly** (the other jSquash codecs): measured in item 2; no clear gain, so no download.
- **wasm-vips** (one library): about 7 MB, LGPL parts, threads that need cross-origin isolation (ADR 0019).
- **The multi-threaded AVIF build**: faster on several cores, but needs `SharedArrayBuffer` and so cross-origin isolation, and its
  files add to the asset budget; one picture at a time on one thread took 10 s for 25 MP, which the page announces.
- **Stripping only what a reader can find at build time** (no filter, trust the encoder): this was the first design and the reader
  showed it wrong (item 6).
- **A third-party EXIF library to remove the metadata**: the pictures are decoded to pixels anyway, so the tool never copies bytes of
  the original into the result and has nothing to scrub; a library would add parsing of untrusted input for no benefit.

## Links

- Issue [#20](https://github.com/Mozra-the-great/stuffcloud/issues/20); [ADR 0019](0019-image-editing.md), [ADR 0018](0018-pdf-password-and-metadata.md),
  [ADR 0017](0017-offline-service-worker.md); `docs/PERFORMANCE.md`; `docs/THIRD-PARTY-ASSETS.md`.
