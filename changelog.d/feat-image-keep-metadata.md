### Added

- Image converter: **keep the author and the copyright notice** of the original (#285), two checkboxes, both off by default, so without a
  choice a result carries no metadata, as before. The texts are read from EXIF, XMP, IPTC or the text chunks of a PNG, cleaned, cut at 300
  characters and written into a new EXIF block that holds nothing else, in PNG, JPG, WebP and AVIF; the page shows what was kept of each
  picture and what its original does not have. Location, device, serial number, time, thumbnail and everything else stay out, also when they
  stand in the same block: shown by the independent reader of the tests, which now lists every EXIF entry and every byte that belongs to none.
  A colour profile is not offered, because the saved pixels are in sRGB and the old profile would show wrong colours (measured in Chromium and Firefox).
- Image converter: the place of the comparison is kept while it is made, and a result that arrives while something is pressed waits for the
  release, so a click is not lost to a page that moves. (#285)
