### Fixed
- The end-to-end tests in Firefox no longer lose a click now and then: the browser's memory of form entries
  is off in the tests. With it on, a click shortly after filling in a remembered name could reach the page
  without its `mousedown` (#381).
