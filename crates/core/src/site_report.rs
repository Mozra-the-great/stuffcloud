//! A report about a hosted site (H-11, #55, ADR 0082): the form that a visitor sends to `edge`, and the file in which `edge` hands
//! it on to `app`.
//!
//! - **A report comes from a stranger and proves nothing.** A script of the site itself can send one, and read the page with the form, because it has
//!   the same address. So nobody is asked who they are, and nothing about the sender is in a [`Report`].
//! - **The form is read as strictly as our page writes it** ([`form_of`]): two fields in one order.
//! - **The note is plain text.** What does not show or can turn the text around it becomes [`REPLACED`], where the moderator sees it.
//! - **The file is read as strictly as [`Report::to_file`] writes it**: `app` does not trust `edge`. Another spelling of the same report is
//!   none ([`Report::from_file`]).

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::hidden_char::is_hidden_char;
use crate::list_query::decode;
use crate::site_address::SiteAddress;

/// The path of the page with the form, and of the form.
pub const REPORT_PATH: &str = "/.stuffcloud/report";

/// The names of the two fields, in their order.
pub const REASON_FIELD: &str = "reason";
/// See [`REASON_FIELD`].
pub const NOTE_FIELD: &str = "note";

/// The longest note, in UTF-16 units: a browser counts `maxlength` in them, and a new line as one.
pub const MAX_NOTE_UNITS: usize = 1_000;

/// The longest form with a note that is short enough: a unit takes nine bytes at most, for a character of three bytes that are each written as `%XX`.
pub const MAX_FORM_BYTES: usize =
    REASON_FIELD.len() + 1 + MAX_REASON_BYTES + 1 + NOTE_FIELD.len() + 1 + 9 * MAX_NOTE_UNITS;

/// The longest name of a [`Reason`].
const MAX_REASON_BYTES: usize = 8;

/// The largest file of a report: the longest address, a note of the characters that take the most bytes, and the largest time.
pub const MAX_FILE_BYTES: usize = 3_319;

/// What stands in a note for a character that would not show, or would change how the rest is shown.
pub const REPLACED: char = '\u{FFFD}';

/// What is wrong with the site. A visitor chooses one of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "lowercase")]
pub enum Reason {
    /// It asks for passwords or payment details, or pretends to be somebody else.
    Phishing,
    /// It spreads harmful programs.
    Malware,
    /// Its content is against the law.
    Illegal,
    /// It violates a copyright or the privacy of somebody.
    Rights,
    /// Something else.
    Other,
}

impl Reason {
    /// All of them, in the order of the form.
    pub const ALL: [Self; 5] = [
        Self::Phishing,
        Self::Malware,
        Self::Illegal,
        Self::Rights,
        Self::Other,
    ];

    /// The name in the form, in the file and in the database.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Phishing => "phishing",
            Self::Malware => "malware",
            Self::Illegal => "illegal",
            Self::Rights => "rights",
            Self::Other => "other",
        }
    }

    /// The reason with this name.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|reason| reason.as_str() == name)
    }

    /// What the visitor reads, in English and German.
    #[must_use]
    pub const fn labels(self) -> (&'static str, &'static str) {
        match self {
            Self::Phishing => (
                "It asks for passwords or payment details, or pretends to be somebody else",
                "Sie fragt nach Passwörtern oder Zahlungsdaten oder gibt sich für jemand anderen aus",
            ),
            Self::Malware => (
                "It spreads harmful programs",
                "Sie verbreitet schädliche Programme",
            ),
            Self::Illegal => (
                "Its content is against the law",
                "Ihr Inhalt ist rechtswidrig",
            ),
            Self::Rights => (
                "It violates a copyright or somebody’s privacy",
                "Sie verletzt ein Urheberrecht oder die Privatsphäre von jemandem",
            ),
            Self::Other => ("Something else", "Etwas anderes"),
        }
    }
}

/// A note as it is kept: line feeds only, nothing that does not show, no space around it. `None` when it is too long.
#[must_use]
pub fn note_of(text: &str) -> Option<String> {
    let lines = text.replace("\r\n", "\n").replace('\r', "\n");
    if lines.encode_utf16().count() > MAX_NOTE_UNITS {
        return None;
    }
    let shown: String = lines
        .chars()
        .map(|c| match c {
            '\n' => '\n',
            '\t' => ' ',
            hidden if is_hidden_char(hidden) => REPLACED,
            shown => shown,
        })
        .collect();
    Some(shown.trim().to_owned())
}

/// The reason and the note in the body of the form. `None` when it is not ours.
#[must_use]
pub fn form_of(body: &[u8]) -> Option<(Reason, String)> {
    let (reason, note) = std::str::from_utf8(body)
        .ok()?
        .strip_prefix(REASON_FIELD)?
        .strip_prefix('=')?
        .split_once('&')?;
    let note = note.strip_prefix(NOTE_FIELD)?.strip_prefix('=')?;
    if note.contains(['&', '=']) {
        return None;
    }
    Some((Reason::parse(reason)?, note_of(&decode(note)?)?))
}

/// What a visitor reported. There is nothing in it about the visitor: no address, and not from which side it came.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Report {
    /// The host of the site, `<name>.<site base>`. Whether there is such a site only `app` knows.
    pub host: String,
    /// What is wrong.
    pub reason: Reason,
    /// What the visitor wrote; may be empty ([`note_of`]).
    pub note: String,
    /// When, by the clock of `edge` (Unix milliseconds).
    pub at: i64,
}

/// Leaves the site and the note out: a report never gets into a log.
impl fmt::Debug for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Report")
            .field("reason", &self.reason)
            .finish_non_exhaustive()
    }
}

impl Report {
    /// The content of its file.
    #[must_use]
    pub fn to_file(&self) -> Vec<u8> {
        // A struct of texts and a number has a JSON form; without one the file is empty, which nobody takes for a report.
        serde_json::to_vec(self).unwrap_or_default()
    }

    /// The report in a file. `None` for everything that [`Report::to_file`] does not write for a report that [`form_of`] accepts.
    #[must_use]
    pub fn from_file(bytes: &[u8]) -> Option<Self> {
        if bytes.len() > MAX_FILE_BYTES {
            return None;
        }
        let report: Self = serde_json::from_slice(bytes).ok()?;
        let is_host = SiteAddress::parse(&[report.host.as_bytes()])
            .is_some_and(|address| address.host() == report.host);
        let is_note = note_of(&report.note).as_ref() == Some(&report.note);
        (is_host && is_note && report.at >= 0 && report.to_file() == bytes).then_some(report)
    }
}

/// Bytes in a [`ReportId`].
pub const REPORT_ID_BYTES: usize = 16;

/// Which report it is: random, so that `app` recognises one that it has already taken over.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ReportId(u128);

impl ReportId {
    /// The id of these bytes, which the caller has drawn.
    #[must_use]
    pub const fn from_bytes(bytes: [u8; REPORT_ID_BYTES]) -> Self {
        Self(u128::from_be_bytes(bytes))
    }

    /// The bytes.
    #[must_use]
    pub const fn to_bytes(self) -> [u8; REPORT_ID_BYTES] {
        self.0.to_be_bytes()
    }

    /// The name of its file: 32 hexadecimal digits and `.json`.
    #[must_use]
    pub fn file_name(self) -> String {
        format!("{:032x}.json", self.0)
    }

    /// The name of its file as long as it is not whole.
    #[must_use]
    pub fn new_file_name(self) -> String {
        format!("{:032x}.new", self.0)
    }

    /// The report whose file has this name, in the one form that [`ReportId::file_name`] writes.
    #[must_use]
    pub fn of_file(name: &str) -> Option<Self> {
        Self::with(name, Self::file_name)
    }

    /// The same for the name of a file that is not whole.
    #[must_use]
    pub fn of_new_file(name: &str) -> Option<Self> {
        Self::with(name, Self::new_file_name)
    }

    fn with(name: &str, written: impl Fn(Self) -> String) -> Option<Self> {
        let (digits, _ending) = name.split_once('.')?;
        let id = Self(u128::from_str_radix(digits, 16).ok()?);
        // Upper case, a sign or fewer digits mean the same number, and are not what we write.
        (written(id) == name).then_some(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(body: &str) -> Option<(Reason, String)> {
        form_of(body.as_bytes())
    }

    fn report(note: &str) -> Report {
        Report {
            host: "holiday.example.org".to_owned(),
            reason: Reason::Phishing,
            note: note.to_owned(),
            at: 1_700_000_000_000,
        }
    }

    #[test]
    fn every_reason_has_a_name_and_two_labels() {
        let names = Reason::ALL.map(Reason::as_str);
        assert_eq!(names, ["phishing", "malware", "illegal", "rights", "other"]);
        assert_eq!(
            names.map(str::len).into_iter().max(),
            Some(MAX_REASON_BYTES)
        );
        let mut labels = Vec::new();
        for reason in Reason::ALL {
            assert_eq!(Reason::parse(reason.as_str()), Some(reason));
            assert_eq!(
                serde_json::to_string(&reason).unwrap(),
                format!("\"{}\"", reason.as_str())
            );
            let (english, german) = reason.labels();
            labels.extend([english, german]);
        }
        assert!(labels.iter().all(|label| label.len() > 10));
        labels.sort_unstable();
        labels.dedup();
        assert_eq!(labels.len(), 10);
        for wrong in ["", "Phishing", "spam", "phishing "] {
            assert_eq!(Reason::parse(wrong), None, "{wrong:?}");
        }
    }

    #[test]
    fn a_form_has_a_reason_and_a_note() {
        for (body, reason, note) in [
            ("reason=phishing&note=", Reason::Phishing, ""),
            ("reason=other&note=a+b%26c%3D%25", Reason::Other, "a b&c=%"),
            (
                "reason=rights&note=one%0D%0Atwo%0Athree%0Dfour",
                Reason::Rights,
                "one\ntwo\nthree\nfour",
            ),
            ("reason=illegal&note=+%09%0D%0A+", Reason::Illegal, ""),
            ("reason=malware&note=%C3%A4", Reason::Malware, "\u{e4}"),
        ] {
            assert_eq!(read(body), Some((reason, note.to_owned())), "{body}");
        }
    }

    #[test]
    fn anything_but_our_form_is_refused() {
        for body in [
            "",
            "reason",
            "reason=",
            "reason=phishing",
            "reason=phishing&",
            "reason=phishing&note",
            "reason=phishing&Note=a",
            "reason=phishing&note=a&note=b",
            "reason=phishing&note=a=b",
            "reason=phishing&next=/&note=a",
            "note=a&reason=phishing",
            "note=a",
            "reason=&note=a",
            "reason=spam&note=a",
            "reason=Phishing&note=a",
            "reason=%70hishing&note=a",
            " reason=phishing&note=a",
            "reason=phishing&note=%",
            "reason=phishing&note=%zz",
            "reason=phishing&note=%ff",
        ] {
            assert_eq!(read(body), None, "{body:?}");
        }
        assert_eq!(form_of(b"reason=phishing&note=\xff"), None);
    }

    #[test]
    fn a_note_shows_all_that_is_in_it() {
        assert_eq!(
            note_of("  a\tb\u{0}c\u{1b}d\u{202e}e\u{200b}f\u{2028}g\u{7f}  ").unwrap(),
            "a b\u{fffd}c\u{fffd}d\u{fffd}e\u{fffd}f\u{fffd}g\u{fffd}"
        );
        assert_eq!(note_of("<b>&\"'").unwrap(), "<b>&\"'");
        assert_eq!(note_of("\n\na\n\nb\n").unwrap(), "a\n\nb");
    }

    #[test]
    fn a_note_has_a_longest_length_as_a_browser_counts() {
        let longest = "\u{20ac}".repeat(MAX_NOTE_UNITS);
        assert_eq!(note_of(&longest).unwrap(), longest);
        assert_eq!(note_of(&format!("{longest}a")), None);
        let emoji = "\u{1f600}".repeat(MAX_NOTE_UNITS / 2);
        assert_eq!(note_of(&emoji).unwrap(), emoji);
        assert_eq!(note_of(&format!("{emoji}a")), None);
        // A new line is one unit, however it is written.
        assert!(note_of(&"\r\n".repeat(MAX_NOTE_UNITS)).is_some());
        assert_eq!(note_of(&"\r\n".repeat(MAX_NOTE_UNITS + 1)), None);

        let form = format!("reason=phishing&note={}", "%E2%82%AC".repeat(1_000));
        assert_eq!(form.len(), MAX_FORM_BYTES);
        assert_eq!(MAX_FORM_BYTES, 9_021);
        assert_eq!(read(&form).unwrap().1, longest);
    }

    #[test]
    fn a_file_is_read_as_it_was_written() {
        let report = report("a\n\"b\"");
        let file = report.to_file();
        assert_eq!(
            String::from_utf8(file.clone()).unwrap(),
            r#"{"host":"holiday.example.org","reason":"phishing","note":"a\n\"b\"","at":1700000000000}"#
        );
        assert_eq!(Report::from_file(&file), Some(report));
    }

    #[test]
    fn the_longest_report_fits_into_a_file() {
        let mut host = "a".repeat(63);
        while host.len() < 253 {
            host = format!("{}.{host}", "a".repeat(63.min(252 - host.len())));
        }
        assert_eq!(host.len(), 253);
        for (note, bytes) in [("\u{20ac}", MAX_FILE_BYTES), ("\"", MAX_FILE_BYTES - 1_000)] {
            let longest = Report {
                host: host.clone(),
                note: note.repeat(MAX_NOTE_UNITS),
                at: i64::MAX,
                ..report("")
            };
            let file = longest.to_file();
            assert_eq!(file.len(), bytes);
            assert_eq!(Report::from_file(&file), Some(longest));
        }
    }

    #[test]
    fn another_spelling_is_no_report() {
        for file in [
            "",
            "{}",
            "null",
            r#"["holiday.example.org","phishing","",1]"#,
            r#"{"host":"holiday.example.org","reason":"phishing","note":""}"#,
            r#"{"host":"holiday.example.org","reason":"spam","note":"","at":1}"#,
            r#"{"host":"holiday.example.org","reason":"phishing","note":"","at":-1}"#,
            r#"{"host":"holiday.example.org","reason":"phishing","note":"","at":1.0}"#,
            r#"{"host":"holiday.example.org","reason":"phishing","note":"","at":1,"from":"x"}"#,
            r#"{"host":"holiday.example.org","reason":"phishing","note":"","at":1,"at":1}"#,
            r#"{"reason":"phishing","host":"holiday.example.org","note":"","at":1}"#,
            r#"{"host":"holiday.example.org","reason":"phishing","note":"","at":1} "#,
            r#"{"host":"holiday.example.org","reason":"phishing","note":"\u0061","at":1}"#,
            r#"{"host":"holiday.example.org","reason":"phishing","note":" a","at":1}"#,
            r#"{"host":"holiday.example.org","reason":"phishing","note":"\u0000","at":1}"#,
            r#"{"host":"Holiday.example.org","reason":"phishing","note":"","at":1}"#,
            r#"{"host":"holiday.example.org:80","reason":"phishing","note":"","at":1}"#,
            r#"{"host":"../x","reason":"phishing","note":"","at":1}"#,
        ] {
            assert_eq!(Report::from_file(file.as_bytes()), None, "{file}");
        }
        let zero = r#"{"host":"holiday.example.org","reason":"phishing","note":"","at":0}"#;
        assert_eq!(Report::from_file(zero.as_bytes()).unwrap().at, 0);
        assert_eq!(
            Report::from_file(&report(&"a".repeat(1_001)).to_file()),
            None
        );
        let spaces = [report("").to_file(), vec![b' '; MAX_FILE_BYTES]].concat();
        assert_eq!(Report::from_file(&spaces), None);
    }

    #[test]
    fn no_text_for_a_log_names_the_site_or_the_note() {
        assert_eq!(
            format!("{:?}", report("a secret")),
            "Report { reason: Phishing, .. }"
        );
    }

    #[test]
    fn a_report_has_one_name() {
        let id = ReportId::from_bytes([
            0x00, 0xff, 0x10, 0x20, 0x30, 0x40, 0x50, 0x60, 0x70, 0x80, 0x90, 0xa0, 0xb0, 0xc0,
            0xd0, 0xe0,
        ]);
        let name = "00ff102030405060708090a0b0c0d0e0";
        assert_eq!(id.file_name(), format!("{name}.json"));
        assert_eq!(id.new_file_name(), format!("{name}.new"));
        assert_eq!(ReportId::from_bytes(id.to_bytes()), id);
        assert_eq!(ReportId::of_file(&id.file_name()), Some(id));
        assert_eq!(ReportId::of_new_file(&id.new_file_name()), Some(id));
        assert_eq!(ReportId::of_new_file(&id.file_name()), None);
        for wrong in [
            String::new(),
            name.to_owned(),
            format!("{name}."),
            format!("{name}.new"),
            format!("{name}.JSON"),
            format!("{name}.json.json"),
            format!("{}.json", name.to_uppercase()),
            format!("{}.json", name.trim_start_matches('0')),
            format!("0{name}.json"),
            format!("+0{}.json", name.trim_start_matches('0')),
            format!("../{name}.json"),
            "g.json".to_owned(),
        ] {
            assert_eq!(ReportId::of_file(&wrong), None, "{wrong:?}");
        }
    }
}
