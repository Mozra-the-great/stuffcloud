//! Feeds arbitrary bytes to `stuffcloud_core::site_report::form_of`. Fails on a panic and when an accepted form breaks a rule: it is
//! not longer than the longest, its note has nothing that does not show, and the report made of it gets through its file unchanged.
#![no_main]

use libfuzzer_sys::fuzz_target;
use stuffcloud_core::hidden_char::is_hidden_char;
use stuffcloud_core::site_report::{MAX_FORM_BYTES, MAX_NOTE_UNITS, Report, form_of};

fuzz_target!(|data: &[u8]| {
    let Some((reason, note)) = form_of(data) else {
        return;
    };
    assert!(data.len() <= MAX_FORM_BYTES);
    assert!(data.starts_with(format!("reason={}&note=", reason.as_str()).as_bytes()));
    assert_eq!(data.iter().filter(|byte| **byte == b'&').count(), 1);
    assert!(note.encode_utf16().count() <= MAX_NOTE_UNITS);
    assert!(!note.chars().any(|c| c != '\n' && is_hidden_char(c)));
    let report = Report {
        host: "a.example.org".to_owned(),
        reason,
        note,
        at: 1,
    };
    assert_eq!(Report::from_file(&report.to_file()), Some(report));
});
