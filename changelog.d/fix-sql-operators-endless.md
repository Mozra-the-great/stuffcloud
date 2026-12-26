### Changed
- The SQL formatter looks its operators up by their length (#467). What it reads stays the same. In the mutation run an empty entry in the
  old list kept the tokenizer in an endless loop that took the memory of the runner.
