//! Properties of a report about a site (H-11, #55, ADR 0082).

#![expect(
    clippy::unwrap_used,
    reason = "clippy.toml allows this inside #[test] functions; proptest runs the bodies in closures"
)]

use proptest::prelude::*;
use stuffcloud_core::hidden_char::is_hidden_char;
use stuffcloud_core::site_report::{
    MAX_FILE_BYTES, MAX_FORM_BYTES, MAX_NOTE_UNITS, Reason, Report, ReportId, form_of, note_of,
};

fn reason() -> impl Strategy<Value = Reason> {
    prop::sample::select(Reason::ALL.to_vec())
}

/// As a browser writes a form: a new line has two characters, and every byte but letters and digits is escaped.
fn form(reason: Reason, note: &str) -> String {
    let note: String = note
        .replace('\n', "\r\n")
        .bytes()
        .map(|byte| match byte {
            b' ' => "+".to_owned(),
            byte if byte.is_ascii_alphanumeric() => char::from(byte).to_string(),
            byte => format!("%{byte:02X}"),
        })
        .collect();
    format!("reason={}&note={note}", reason.as_str())
}

proptest! {
    #[test]
    fn a_note_that_is_short_enough_gets_from_the_form_into_the_file(
        reason in reason(),
        typed in prop::collection::vec(any::<char>(), 0..600),
        at in 0..i64::MAX,
    ) {
        let typed: String = typed.into_iter().filter(|c| *c != '\r').collect();
        let sent = form(reason, &typed);
        let short = typed.encode_utf16().count() <= MAX_NOTE_UNITS;
        let read = form_of(sent.as_bytes());
        prop_assert_eq!(read.is_some(), short);
        if let Some((chosen, note)) = read {
            prop_assert!(sent.len() <= MAX_FORM_BYTES);
            prop_assert_eq!(chosen, reason);
            prop_assert!(!note.chars().any(|c| c != '\n' && is_hidden_char(c)));
            prop_assert_eq!(note.trim(), &note);
            // Cleaning a clean note changes nothing.
            prop_assert_eq!(note_of(&note).as_ref(), Some(&note));
            let report = Report { host: "a.example.org".to_owned(), reason, note, at };
            let file = report.to_file();
            prop_assert!(file.len() <= MAX_FILE_BYTES);
            prop_assert_eq!(Report::from_file(&file), Some(report));
        }
    }

    #[test]
    fn a_damaged_file_is_none_or_another_whole_report(
        at in any::<prop::sample::Index>(),
        byte in any::<u8>(),
        cut in any::<bool>(),
    ) {
        let report = Report {
            host: "a.example.org".to_owned(),
            reason: Reason::Rights,
            note: "It is \u{e4} copy.\nLook!".to_owned(),
            at: 1_700_000_000_000,
        };
        let mut file = report.to_file();
        let at = at.index(file.len());
        if cut {
            file.truncate(at);
        } else {
            *file.get_mut(at).unwrap() = byte;
        }
        if let Some(read) = Report::from_file(&file) {
            prop_assert_eq!(read.to_file(), file);
        }
    }

    #[test]
    fn a_name_belongs_to_one_report(bytes in any::<[u8; 16]>(), text in "[0-9a-fA-F+.]{0,40}(json|new)?") {
        let id = ReportId::from_bytes(bytes);
        prop_assert_eq!(ReportId::of_file(&id.file_name()), Some(id));
        prop_assert_eq!(ReportId::of_new_file(&id.new_file_name()), Some(id));
        prop_assert_eq!(ReportId::of_file(&id.new_file_name()), None);
        if let Some(id) = ReportId::of_file(&text) {
            prop_assert_eq!(id.file_name(), text);
        }
    }
}
