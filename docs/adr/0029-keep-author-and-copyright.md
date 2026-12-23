# ADR 0029: The image converter keeps author and copyright notice when asked, in a block of its own, and no colour profile

- Status: Accepted
- Date: 2026-12-23
- Decided in: issue [#285](https://github.com/Mozra-the-great/stuffcloud/issues/285), [SPEC 7](../SPEC.md#7-toolbox)
- Supersedes: decision 7 of [ADR 0021](0021-image-convert-compress.md) ("no switch to keep the metadata"). Everything else of that
  record stays, above all decision 6: without a choice of the visitor a result carries no metadata, by construction.

## Context

The converter removes all metadata. Some visitors want their name and their copyright notice to stay in a picture they publish, without
the place and the device that stand next to them. Issue #285 also names the colour profile. ADR 0021 left this open because it needs a
reader for files nobody can trust and a writer for each format, and because "nothing else crosses over" has to be shown, not said.

## Decision

1. **Two choices, both off: author and copyright notice.** Nothing is read from the metadata of the original unless one of them is ticked;
   the default path is the one of ADR 0021, unchanged, and so are its proofs. There is no choice for anything else.
2. **Text is read and written anew; no block is copied.** `src/images/metadata-blocks.ts` finds the blocks, `exif-credits.ts`,
   `xmp-credits.ts` and `iptc-credits.ts` take the two texts out, `credits.ts` cleans them (one line, no control characters, no invisible
   format characters, at most 300 characters) and `exif-credits.ts` writes a new EXIF block with one directory and only these entries
   (`Artist` 0x013B, `Copyright` 0x8298). What stands next to them in the old block (GPS position, make, serial number, time, thumbnail,
   notes, city) cannot come along, because no byte of the old block is used.
3. **What is read.** The first place that names a field wins, in this order:

   | Place                    | Author               | Copyright notice   | In                    |
   | ------------------------ | -------------------- | ------------------ | --------------------- |
   | EXIF, first directory    | 0x013B               | 0x8298             | JPEG, PNG, WebP, AVIF |
   | XMP                      | `dc:creator`, joined | `dc:rights`, first | JPEG, PNG, WebP, AVIF |
   | IPTC (Photoshop segment) | 2:80, joined         | 2:116              | JPEG                  |
   | Text chunks              | `Author`             | `Copyright`        | PNG                   |

   GIF and BMP are not searched. Compressed PNG text (`zTXt`, compressed `iTXt`), the continuation segments of a large XMP packet and AVIF
   items in several pieces are not read; the page then says that the original names nothing, so a visitor sees it before publishing.

4. **What is written: EXIF, in all four formats.** One kind of block, so there is one writer to check, and every format has a place for it:

   | Result | Where                                                                       | Kept |
   | ------ | --------------------------------------------------------------------------- | ---- |
   | JPEG   | `APP1` after the start marker or the JFIF header                            | both |
   | PNG    | `eXIf` after the header chunk                                               | both |
   | WebP   | `EXIF` at the end; a plain file gets the extended header it needs           | both |
   | AVIF   | an `Exif` item with its `cdsc` link, the data in a new `mdat` box at the end | both |

   No target format is unable to carry them, so there is no warning about one. The AVIF encoder has no option for EXIF, so `avif-exif.ts`
   rewrites the item lists of the one layout libavif writes and moves the offsets of the picture data; it refuses any other layout, and a
   picture that cannot get its block is reported as failed, never saved without it. The text is UTF-8 under the ASCII type, which is what other
   programs write and read; the UTF-8 type of EXIF 3.0 is read, not written, because most programs do not know it.

5. **The page shows what was kept, word for word**, for each picture and in the live region, and says what an original does not have. The two
   fields are free text: if somebody wrote an address into the copyright notice, the visitor sees it there.
6. **No colour profile.** A profile says what the stored colour numbers mean. The converter saves other numbers: the browser converts to sRGB
   while decoding. Measured in Chromium and Firefox with one colour stored for the primaries of Display P3
   (`e2e/specs/image-convert-colour.spec.ts`, both browsers give the same numbers):

   | Picture                              | Numbers in the file | Shown as (sRGB) |
   | ------------------------------------ | ------------------- | --------------- |
   | Original with its profile            | 200, 80, 60         | 218, 67, 47     |
   | Result as the converter saves it     | 218, 67, 47         | 218, 67, 47     |
   | Result with the old profile put back | 218, 67, 47         | 238, 44, 25     |

   So the result shows the colour of the original, and with the old profile it would not. The page says so. (Playwright's Firefox is built with
   colour management off; the spec switches on what a real Firefox has. A visitor who turned it off sees and saves the stored numbers.)

7. **Files nobody can trust.** Every read is checked against the end of the bytes, every loop moves forward by at least the size of a header,
   only the first block of a kind counts, a block over 1 MiB is not read, no pointer from one directory to the next is followed, an AVIF item
   has exactly one piece, and the lists of an AVIF file are looked for in the first 4 MiB only (what `checkHeader` read). XML goes through the
   converter's own reader (no DTD, no entities, a nesting limit). Damage gives what stands before it, or nothing; never an exception.
8. **Late results wait for a press.** A finished conversion adds a line, a button or the ZIP link above other controls. The place of the
   comparison is kept from the start, and what a worker answers is shown only after the mouse button, pen or finger is up (`press.ts`), so a
   click is not lost to a control that moved. A slider is the exception: it is held while its effect is watched, and it needs no click.

## Consequences

- Positive: a photographer can publish a small file with the name in it and without the place; the default promise is as strong as before.
- Negative: more code reads untrusted bytes (only after a choice, in the worker); the converter's script and worker grow
  (`docs/PERFORMANCE.md`); a program that reads only XMP or IPTC does not see the two texts.
- The proof does not come from the code that writes. `tests/metadata-reader.ts` shares no code with the product and now lists every entry of
  every EXIF directory and counts the bytes that belong to none; the results of both browsers have exactly the two entries, zero stray bytes and
  nothing else in the file, and none of the private texts that stood in the same blocks. The other bytes of a JPEG or PNG are those of the file without the choice.
- Enforced elsewhere: seeded property tests change and cut files at random; StrykerJS covers every new file (`src/images`, `src/tools`).

## Open points

None.

## Alternatives considered

- **Copy the block and delete what is not wanted**: a list of what to delete is never complete (maker notes, unknown tags, gaps between values).
- **Decode without conversion (`colorSpaceConversion: "none"`) and keep the profile**: both browsers give the stored numbers then (measured), so
  the colours would be right. Rejected: the profile would be a copied block of the original with room for a device name, a serial number and a date, and
  the comparison, the transparency on white and the other settings would work on numbers of an unknown colour space.
- **Write an sRGB profile**: true for the result, but it keeps nothing of the original, and programs read a file without a profile as sRGB.
- **Write XMP or IPTC as well**: more programs would see the texts, but it means more writers, and the same text in two places can contradict itself later.
- **Leave AVIF out and say so**: less code, but the smallest format is the one people publish; the layout to rewrite is that of one pinned encoder.
- **An EXIF library**: reads far more than two texts from untrusted files, and none writes a block for all four formats.

## Links

- Issue [#285](https://github.com/Mozra-the-great/stuffcloud/issues/285); [ADR 0021](0021-image-convert-compress.md);
  [ADR 0019](0019-image-editing.md); `docs/PERFORMANCE.md`.
