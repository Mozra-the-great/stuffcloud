### Changed
- CONTRIBUTING says what a Rust build on Windows needs, and how to tell a broken build from a broken command. The
  crash of `openapi` and `permissions` came from replacement linker tools, not from the app; a test now keeps both
  commands within the 1 MiB stack of a Windows program (#427).
