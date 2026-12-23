### Fixed
- Compress PDF keeps the colour profile of a picture it makes smaller, so photographs in a wide colour space (Display P3, Adobe
  RGB) no longer look duller in the copy. A profile inside a JPEG no longer shifts the colours either: in a PDF only the one the
  document names counts. Grey pictures with a profile, and pictures whose profile does not fit or cannot be read, are left as they
  are and counted in the report, because their colours could not be kept for certain. (#345)
