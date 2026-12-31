### Changed

- CI: the tests of the crate `app` run in two legs of their own per profile. In the release profile building them took up to
  18 of the 20 minutes of the leg `others`, and a pull request that raises a dependency was cut off (#580).
