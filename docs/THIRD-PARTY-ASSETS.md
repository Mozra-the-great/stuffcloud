# Third-party assets (not in a package manager)

`THIRD-PARTY.md` lists what Cargo and pnpm resolve, and the license gates (`cargo deny`,
`scripts/ci/license_gate.py`) check exactly that. Some things stuffcloud ships or loads
are in neither tree: WASM modules built from native libraries, machine-learning model
weights, bundled data files and fonts. They bypass both gates, so each one is
recorded here by hand, with the license checked at adoption (`docs/SPEC.md`, section 3).

## Rules

- **Check the license of the exact artifact, not of the project name.** A WASM build can
  carry other licenses than its npm wrapper (the wrapper may be MIT while the compiled
  library is LGPL or AGPL), and a model's code license says nothing about its weights.
  Re-check at every version bump.
- **Only GPLv3-compatible licenses**, the same set as `deny.toml` (SPEC, section 3).
  Copyleft WASM builds are decided case by case (Ghostscript is AGPL: SPEC, section 7,
  only as an optional lazily loaded extra, if at all) and need an entry below with the
  reason it is acceptable.
- **Pin and verify.** Every entry names the exact version and a SHA-256 of the file in
  the repository or the build input, so a swapped file is noticed.
- **Self-hosted.** Assets load from our own origin (SPEC, section 7 and 12); no CDN, no
  external font requests.
- **One row per file or file set**, added in the same PR that adds the asset. A PR that
  adds an asset without a row here is not complete.
- Original artwork (pixel-art stickers, mascots, easter eggs, `docs/design/`) is ours and
  GPL-3.0-or-later like the code (SPEC, section 12); it is not listed. The app now serves its copy
  from the kern package (`assets/code`, same licence; ADR 0014), so it is not an asset of its own.
- No list of common or leaked passwords is shipped. The words in `crates/core/src/easy_password.rs` were chosen
  for stuffcloud and are GPL-3.0-or-later like the code. Part of them was added after a look at what the rules missed on two
  public lists; ADR 0076 says how, and why none of these lists is used.

## Register

| Asset | Kind | Version | SHA-256 | License | Source | Used by |
|---|---|---|---|---|---|---|
| `inter-latin-ext-wght-normal.woff2` (Inter variable (wght), Latin Extended) | font | 5.3.0 (Inter v20) | `34b9c504cab7a73e37b746343a449132e56cf7b5481af2cb81dc74dcff25c956` | OFL-1.1 (Copyright 2016 The Inter Project Authors; text in `web/apps/web/src/assets/fonts/OFL-*.txt`) | npm tarball of `@fontsource-variable/inter`, unmodified woff2 | UI text and long copy; `web/apps/web/src/styles/fonts.css` |
| `inter-latin-wght-normal.woff2` (Inter variable (wght), Latin) | font | 5.3.0 (Inter v20) | `3100e775e8616cd2611beecfa23a4263d7037586789b43f035236a2e6fbd4c62` | OFL-1.1 (Copyright 2016 The Inter Project Authors; text in `web/apps/web/src/assets/fonts/OFL-*.txt`) | npm tarball of `@fontsource-variable/inter`, unmodified woff2 | UI text and long copy; `web/apps/web/src/styles/fonts.css` |
| `jetbrains-mono-latin-ext-wght-normal.woff2` (JetBrains Mono variable (wght), Latin Extended) | font | 5.3.0 | `79bfdab9ba467e26eea4122e6f2567e188dd8a09a8c730d501fc487c4ab99c6e` | OFL-1.1 (Copyright 2020 The JetBrains Mono Project Authors; text in `web/apps/web/src/assets/fonts/OFL-*.txt`) | npm tarball of `@fontsource-variable/jetbrains-mono`, unmodified woff2 | labels and code; `web/apps/web/src/styles/fonts.css` |
| `jetbrains-mono-latin-wght-normal.woff2` (JetBrains Mono variable (wght), Latin) | font | 5.3.0 | `18be452724bfdc236c074ca94a249a7f41a86752c7d04ab258ce9ed5651f6a7e` | OFL-1.1 (Copyright 2020 The JetBrains Mono Project Authors; text in `web/apps/web/src/assets/fonts/OFL-*.txt`) | npm tarball of `@fontsource-variable/jetbrains-mono`, unmodified woff2 | labels and code; `web/apps/web/src/styles/fonts.css` |
| `silkscreen-latin-400-normal.woff2` (Silkscreen Regular, Latin) | font | 5.3.0 | `e6c72ea4702249202bcdd79d3343057e4e25ef1f04e3fcffd8602ab53b40b4cc` | OFL-1.1 (Copyright 2001 The Silkscreen Project Authors; text in `web/apps/web/src/assets/fonts/OFL-*.txt`) | npm tarball of `@fontsource/silkscreen`, unmodified woff2 | wordmark and console headings; `web/apps/web/src/styles/fonts.css` |
| `silkscreen-latin-700-normal.woff2` (Silkscreen Bold, Latin) | font | 5.3.0 | `5741b7f01a127f40ed70281fa2f686e8fc2cfe241930a120e4d1a1cebe78f995` | OFL-1.1 (Copyright 2001 The Silkscreen Project Authors; text in `web/apps/web/src/assets/fonts/OFL-*.txt`) | npm tarball of `@fontsource/silkscreen`, unmodified woff2 | wordmark and console headings; `web/apps/web/src/styles/fonts.css` |
| `qpdf.wasm` (qpdf 12.2.0 with zlib and libjpeg-turbo, built with Emscripten 3.1.74; the file of `@neslinesli93/qpdf-wasm` 0.3.1, 1 334 286 bytes, 439 KiB gzip) | WASM | package 0.3.1, qpdf 12.2.0 | `69a17eecb26ef73e6b853487500802b18523c7b453382de0063bb2d387edb6bd` | qpdf: Apache-2.0; zlib: Zlib; libjpeg-turbo: BSD-3-Clause, IJG and Zlib; the npm wrapper `@neslinesli93/qpdf-wasm` (glue `qpdf.js`): ISC (all on the allow list; the wrapper is in `THIRD-PARTY.md` as an npm package) | npm `@neslinesli93/qpdf-wasm@0.3.1` (SLSA provenance attestation on the registry), built by https://github.com/neslinesli93/qpdf-wasm (its `Dockerfile` pins the commits of qpdf, zlib and libjpeg-turbo); the file is taken unmodified from the package by Vite (`?url`) into `/assets` | Protect PDF (`pdf-protect`, ADR 0018): password and permissions, AES-256; random bytes from `/dev/random` = `crypto.getRandomValues` |
| `avif_enc.wasm` (libavif with libaom, single-threaded build, the file of `@jsquash/avif` 2.1.1, 3 485 872 bytes, 1 090 KiB gzip) | WASM | package 2.1.1 | `d9f2a95164362af48558d176e619becfd49dd97b50b86c679b47100860522b3d` | npm wrapper `@jsquash/avif` (glue `avif_enc.js`): Apache-2.0 (on the allow list; in `THIRD-PARTY.md` as an npm package); libavif: BSD-2-Clause; libaom: BSD-2-Clause with the AOMedia Patent License 1.0 (a royalty-free patent grant, no copyleft) | npm `@jsquash/avif@2.1.1`, built by https://github.com/jamsinclair/jSquash from the Squoosh codec sources; the file is taken unmodified from the package by Vite (`?url`) into `/assets`; the glue is reached through a deep import of `codec/enc/avif_enc.js` (the single-threaded build: the `_mt` files need cross-origin isolation and are not shipped) | Convert and compress images (`image-convert`, ADR 0021): saving AVIF; loaded in the worker only when AVIF is chosen |
| `squoosh_oxipng_bg.wasm` (oxipng with its lossless deflate back ends, the file of `@jsquash/oxipng` 2.3.0, 164 172 bytes, 75 KiB gzip) | WASM | package 2.3.0 | `5ea3e53c0b4fc1b4e8d1511d35b89329d9376bec75a9c4d3c054774487e5f9a3` | npm package `@jsquash/oxipng`: Apache-2.0 (on the allow list; in `THIRD-PARTY.md`; only its `.wasm` file is used, the binding is `src/images/oxipng-instance.ts`); oxipng: MIT; its Rust dependencies as compiled in (libdeflater/libdeflate: MIT, zopfli: Apache-2.0, and the other crates of the Squoosh build: MIT or Apache-2.0, all on the allow list) | npm `@jsquash/oxipng@2.3.0`, built by https://github.com/jamsinclair/jSquash; the file is taken unmodified from the package by Vite (`?url`) into `/assets` | Convert and compress images (`image-convert`, ADR 0021): the option "smaller PNG files"; loaded in the worker only when a PNG is saved with it on |
| `openjpeg.wasm` (OpenJPEG, the JPEG 2000 reader, as pdf.js builds it with Emscripten, the file of `pdfjs-dist` 6.5.438, 220 817 bytes, 69 KiB gzip) | WASM | package 6.5.438 | `7ea4b2b04613370ad4e9c1162da750cc88b4b176eac0d0c164b3caff23fc0a46` | OpenJPEG: BSD-2-Clause (`wasm/LICENSE_OPENJPEG` of the package); the wrapper code of the pdf.js build: BSD-2-Clause (`wasm/LICENSE_PDFJS_OPENJPEG`); both on the allow list, and the npm package `pdfjs-dist` (Apache-2.0) is in `THIRD-PARTY.md` | npm `pdfjs-dist@6.5.438`, built by https://github.com/mozilla/pdf.js.openjpeg; the file is taken unmodified from the package by Vite (`?url`) into `/assets`; the glue of pdf.js is not used, the calls are `src/tools/pdf-compress/openjpeg-instance.ts` | `pdf-compress`: pictures in JPEG 2000, loaded by its worker when a document has one (ADR 0022, addendum on #294) |
| `u2netp.onnx` (U²-Netp, the small U²-Net salient-object model, ONNX, 4 574 861 bytes, 4 138 KiB gzip) | model weights | U²-Net `u2netp` (2020), the ONNX conversion of rembg release `v0.0.0` | `309c8469258dda742793dce0ebea8e6dd393174f89934733ecc8b14c76f4ddd8` | Apache-2.0 (https://github.com/xuebinqin/U-2-Net, the licence of the code and of the published weights; the text is `web/apps/web/src/assets/models/LICENSE-u2net-apache-2.0.txt`). The converter that made the ONNX file (rembg, MIT) is not part of the file and not shipped. | the weights of https://github.com/xuebinqin/U-2-Net (`u2netp.pth`), as converted to ONNX and published by https://github.com/danielgatis/rembg in its release `v0.0.0` (`u2netp.onnx`, the file `rembg` itself downloads); committed unmodified in `web/apps/web/src/assets/models/` and taken by Vite (`?url`) into `/assets` | Remove image background (`image-background`, ADR 0024): the subject finder; fetched in the worker only when the first picture is cut, then kept by the service worker (ADR 0017) |
| `ort-wasm-simd-threaded.wasm` (ONNX Runtime WebAssembly build with the CPU execution provider, run with one thread, the file of `onnxruntime-web` 1.31.1, 14 848 852 bytes, 3 711 KiB gzip) | WASM | package 1.31.1 | `4b884c203b0fa48d057be3332c65513ff85aa3c5bddd6946acc0fab7ecda001d` | ONNX Runtime: MIT (Microsoft; the `ThirdPartyNotices.txt` of the ONNX Runtime repository, which lists the libraries it is built from, names Apache-2.0, MIT, BSD-2-Clause, BSD-3-Clause, BSL-1.0, ISC, Zlib and MPL-2.0 components and no GPL, LGPL or AGPL one; the only copyleft among them is the file-level MPL-2.0, which is on the allow list); the npm package `onnxruntime-web` (glue `ort.wasm.bundle.min.mjs`): MIT (in `THIRD-PARTY.md`) | npm `onnxruntime-web@1.31.1` (https://github.com/microsoft/onnxruntime); the file is taken unmodified from the package by Vite (`?url`, deep import `onnxruntime-web/ort-wasm-simd-threaded.wasm`) into `/assets`; the glue is the `wasm` build (`onnxruntime-web/wasm`), which needs no threads and so no cross-origin isolation | Remove image background (`image-background`, ADR 0024): runs the model; passed to the runtime as `env.wasm.wasmBinary` after `loadAsset` read it, so the runtime fetches nothing itself |
| `webauthn-level-3.json` (the example ceremonies of the specification, copied into JSON) | test data, not shipped | Web Authentication Level 3, Candidate Recommendation Snapshot of 26 May 2026 | `95d0e50bf650703f21150b250fd58356717e2112b67657396cda3e8b9594aa6c` | W3C Software and Document License (permissive, GPL-compatible) | https://www.w3.org/TR/webauthn-3/, section 16 | `crates/passkey/tests/vectors/` |

The fonts are the Google Fonts builds of the three families the design chose
(`docs/design/README.md`), taken unmodified from the Fontsource npm tarballs (Latin and Latin
Extended subsets, variable fonts for Inter and JetBrains Mono, Silkscreen in regular and
bold). They sit in the repository, not in `package.json`, so the npm license gate does not see
them: the OFL-1.1 check is this table plus the OFL texts next to the files. OFL-1.1 is not in the `deny.toml` list
(that list is for code that is linked into the GPL-3.0-or-later program); it is accepted here
because the fonts are separate data files the browser loads, an aggregate with the program and
not a combined work, and issue #9 names OFL as the license of all three. The OFL allows
bundling and redistribution with software; the fonts are not sold on their own and are not
renamed, and none of the three declares a Reserved Font Name. A unit
test (`web/apps/web/tests/fonts.test.ts`) fails when a file's SHA-256 differs from its row or
a font file has no row. The qpdf row is checked the same way by `web/apps/web/tests/tools/pdf-protect-load.test.ts`
(the SHA-256 of the installed file, the version and the size); the two jSquash rows by `web/apps/web/tests/images-wasm-codecs.test.ts`
(the SHA-256, the size and the package version of each installed file); the OpenJPEG row by `web/apps/web/tests/tools/pdf-compress-jpeg2000.test.ts` (the SHA-256, the size and the package version); the two files of the background remover by `web/apps/web/tests/tools/image-background-assets.test.ts` (the SHA-256 and the size of the model and of the runtime file, the version of `onnxruntime-web`, and the licence text next to the model).

## Candidates (not adopted, license not yet verified)

These come from SPEC section 7. They are not dependencies; each needs a row above and a
license check of the exact artifact before use.

| Candidate | Kind | What to verify | Planned for |
|---|---|---|---|
| wasm-vips | WASM | libvips is LGPL: linking terms of the WASM build; codec licenses (libwebp, libavif, mozjpeg); not adopted (ADR 0019, ADR 0021); the jSquash AVIF and oxipng files are in the register above | image tools |
| Ghostscript (WASM) | WASM | AGPL-3.0: only as an optional extra, decided in spike T-13 | PDF compression |
| BiRefNet-lite | model weights | MIT per SPEC; confirm for the exact weights file. Measured in ADR 0024: the 114 MB fp16 file does not run in the single-thread WebAssembly runtime (wasm32 runs out of memory at its fixed 1024 x 1024 input), so it needs another runtime (WebGPU) and stays a follow-up | background removal (opt-in, follow-up) |

## Not shipped on purpose

| Data | Why not | What the app does instead |
|---|---|---|
| IEEE OUI lists (`oui.csv`, `mam.csv`, `oui36.csv`) | IEEE names no licence for the files ("all rights reserved") and has said it does not authorise redistribution by third parties (decision SF17, option c). A snapshot in this public repository or in the build would be a redistribution. | The MAC address tool (T-20, #25) ships no vendor data and fetches none. A visitor downloads the lists from the IEEE Registration Authority and chooses the files in the page; they are read in a worker, kept in memory only and never sent anywhere. A bundled snapshot and its CI refresh stay open in #25 until the licence is clear. |
