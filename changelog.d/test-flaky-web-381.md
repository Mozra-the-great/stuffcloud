### Changed
- The JSON reader of the JSON formatter and the converter (JSON, YAML, XML) needs fewer steps per character, and the
  converter refuses a JSON document with too many values while it reads it, not afterwards. (#381)
- Tests that took more than half of their time limit in CI are cheaper or split, with the same checks: the document with
  too many values, the long SQL statement, the grey JPEG pictures, the pixel-art grid and the large JSON document in the
  browser. A test holds that a failed browser test leaves its trace. (#381)

### Fixed
- In Firefox the app could stop opening pages shortly after the first visit: the offline worker waited for
  `clients.claim()`, which sometimes does not end there when a page is opening at that moment. It does not wait any
  more. This was also the navigation that Firefox seemed never to start in the browser tests. (#381)
