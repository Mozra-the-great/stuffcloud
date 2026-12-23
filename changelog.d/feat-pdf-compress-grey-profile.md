### Added
- Compress PDF also makes grey pictures with a colour profile (or in `CalGray`) smaller; until now they
  were left as they were. They keep their profile, so the greys stay the same. On generated 300 dpi pages the medium setting saves
  82 to 95 %. The browsers cannot write a JPEG with one component, so the tool has a small encoder of its own; every
  picture it writes is read back and compared before it is used. (#353, ADR 0022 addendum)
