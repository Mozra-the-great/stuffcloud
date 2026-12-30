//! Feeds the first line as the name of a file and the rest as its content to `stuffcloud_core::site_report`, as `app` reads what `edge` left.
//! Fails on a panic and when something is accepted that `edge` does not write: another spelling, a host that is none, a note with
//! something in it that does not show.
#![no_main]

use libfuzzer_sys::fuzz_target;
use stuffcloud_core::hidden_char::is_hidden_char;
use stuffcloud_core::site_address::SiteAddress;
use stuffcloud_core::site_report::{MAX_FILE_BYTES, Report, ReportId};

fuzz_target!(|data: &[u8]| {
    let at = data.iter().position(|byte| *byte == b'\n').unwrap_or(0);
    let (name, file) = data.split_at(at);
    let file = file.strip_prefix(b"\n").unwrap_or(file);
    if let Ok(name) = std::str::from_utf8(name) {
        if let Some(id) = ReportId::of_file(name) {
            assert_eq!(id.file_name(), name);
            assert_eq!(ReportId::of_new_file(name), None);
            assert!(!name.contains(['/', '\\']) && name.len() == 37);
        }
        if let Some(id) = ReportId::of_new_file(name) {
            assert_eq!(id.new_file_name(), name);
        }
    }
    let Some(report) = Report::from_file(file) else {
        return;
    };
    assert!(file.len() <= MAX_FILE_BYTES);
    assert_eq!(report.to_file(), file);
    assert!(report.at >= 0);
    let address = SiteAddress::parse(&[report.host.as_bytes()]).unwrap();
    assert_eq!(address.host(), report.host);
    assert!(!report.note.chars().any(|c| c != '\n' && is_hidden_char(c)));
});
