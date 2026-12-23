### Fixed

- CI: the optional *Labels* workflow no longer leaves a failed run on every pull request (#303). GitHub refuses the
  `pull_request_target` trigger on public repositories by default, so the trigger is gone; open pull requests are
  labelled by the daily run, or at once by starting the workflow by hand.
