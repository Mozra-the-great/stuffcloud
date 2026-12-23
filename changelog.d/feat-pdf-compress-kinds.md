### Added
- Compress PDF also makes pictures in JPEG 2000, indexed pictures (2, 4 and 8 bits) and CMYK pictures stored as samples smaller
  (#294, ADR 0022 addendum). On generated 300 dpi pages the medium setting saves 20 to 92 % on JPEG 2000, 88 to 95 % on indexed
  photographs and 76 % on CMYK, which keeps its inks and its colour space. Black-and-white scans (CCITT, JBIG2), CMYK
  in a JPEG and drawings stay as they are: measured, a new version would be larger or show other colours. The JPEG 2000 reader
  (OpenJPEG, from the pdf.js package already in use) is downloaded only when a document needs it.

### Fixed
- Compress PDF stops a picture that inflates to more than its size allows and leaves it as it is, instead of
  running out of memory and losing the whole document. The report says that pictures left alone may also have been unreadable. (#294)
