### Fixed

- CI: the full mutation run after a push to `main` has 32 shards instead of 16, because half of them no longer fit into their 60
  minutes. The limit stays; 12 run at once. (#502)
