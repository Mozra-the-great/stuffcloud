//! How Caddy finds out about a site: one empty file per site (ADR 0049).
//!
//! `<routes>/<site base>/<name>.<kind>` is there while the site is served; its kind says to whom and
//! how. Caddy looks for it at every request, so a change counts from the next one on, without a restart and
//! also while `app` is down. No file means an unknown name. The file is made, renamed and deleted by `app`,
//! which compares what is there with what should be there ([`changes`], ADR 0050).

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

use crate::hosting::{SiteClass, Visibility};
use crate::subdomain::Subdomain;

/// In the directory of a site base: no warning page before the public sites of the zone (SPEC 5.2). The
/// file has to be there to switch the page off, so losing it only shows a page too many. No name of a site
/// starts with a dot.
pub const NO_INTERSTITIAL: &str = ".no-interstitial";

/// The names of the files that should be there, for each site base that has any.
pub type Routes = BTreeMap<String, BTreeSet<String>>;

/// Who gets a site, and how.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SiteKind {
    visibility: Visibility,
    class: SiteClass,
    protected: bool,
}

impl SiteKind {
    /// Every kind there is. Where two files are left for one site, the stricter kind comes first: `edge` is asked
    /// before nobody is, the LAN alone gets it before the internet does, and what its pages may do comes last.
    pub const ALL: [Self; 14] = [
        Self::of(Visibility::Internal, SiteClass::Text, true),
        Self::of(Visibility::Internal, SiteClass::PicturedText, true),
        Self::of(Visibility::Internal, SiteClass::Anonymous, true),
        Self::of(Visibility::Internal, SiteClass::Account, true),
        Self::of(Visibility::Public, SiteClass::Text, true),
        Self::of(Visibility::Public, SiteClass::PicturedText, true),
        Self::of(Visibility::Public, SiteClass::Account, true),
        Self::of(Visibility::Internal, SiteClass::Text, false),
        Self::of(Visibility::Internal, SiteClass::PicturedText, false),
        Self::of(Visibility::Internal, SiteClass::Anonymous, false),
        Self::of(Visibility::Internal, SiteClass::Account, false),
        Self::of(Visibility::Public, SiteClass::Text, false),
        Self::of(Visibility::Public, SiteClass::PicturedText, false),
        Self::of(Visibility::Public, SiteClass::Account, false),
    ];

    const fn of(visibility: Visibility, class: SiteClass, protected: bool) -> Self {
        Self {
            visibility,
            class,
            protected,
        }
    }

    /// The kind of a site; `protected` when `edge` decides about each request (a password, burn after reading).
    /// `None` for a public site without an owner: there is no such thing, in any zone (ZT-10).
    #[must_use]
    pub const fn new(visibility: Visibility, class: SiteClass, protected: bool) -> Option<Self> {
        match (visibility, class) {
            (Visibility::Public, SiteClass::Anonymous) => None,
            _ => Some(Self::of(visibility, class, protected)),
        }
    }

    /// Who may see the site.
    #[must_use]
    pub const fn visibility(self) -> Visibility {
        self.visibility
    }

    /// Whose site it is.
    #[must_use]
    pub const fn class(self) -> SiteClass {
        self.class
    }

    /// Whether `edge` decides about each request.
    #[must_use]
    pub const fn protected(self) -> bool {
        self.protected
    }

    /// The last part of the file name.
    #[must_use]
    pub const fn suffix(self) -> &'static str {
        use SiteClass::{Account, Anonymous, PicturedText, Text};
        use Visibility::{Internal, Public};
        match (self.visibility, self.class, self.protected) {
            (Internal, Anonymous, false) => "internal-anonymous",
            (Internal, Anonymous, true) => "internal-anonymous-protected",
            (Internal, Account, false) => "internal-account",
            (Internal, Account, true) => "internal-account-protected",
            (Internal, Text, false) => "internal-text",
            (Internal, Text, true) => "internal-text-protected",
            (Internal, PicturedText, false) => "internal-text-pictures",
            (Internal, PicturedText, true) => "internal-text-pictures-protected",
            (Public, Text, false) => "public-text",
            (Public, Text, true) => "public-text-protected",
            (Public, PicturedText, false) => "public-text-pictures",
            (Public, PicturedText, true) => "public-text-pictures-protected",
            // `new` makes no public site without an owner.
            (Public, Account | Anonymous, false) => "public-account",
            (Public, Account | Anonymous, true) => "public-account-protected",
        }
    }

    /// The name of the file of a site, in the directory of its site base.
    #[must_use]
    pub fn file_name(self, name: &Subdomain) -> String {
        format!("{}.{}", name.as_str(), self.suffix())
    }

    /// The kind that a file with this last part switches on.
    #[must_use]
    pub fn of_suffix(suffix: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.suffix() == suffix)
    }

    /// How far a kind opens a site: the internet counts more than a missing password, and both more than what its pages may do.
    const fn openness(self) -> Openness {
        let pages = match self.class {
            SiteClass::Text => 0,
            SiteClass::PicturedText => 1,
            SiteClass::Anonymous => 2,
            SiteClass::Account => 3,
        };
        (
            matches!(self.visibility, Visibility::Public),
            !self.protected,
            pages,
        )
    }
}

/// See [`SiteKind::openness`].
type Openness = (bool, bool, u8);

/// One label of a host name as the web server looks it up: wider than [`Subdomain`], because a file that no
/// site can have would be served all the same.
fn is_label(text: &str) -> bool {
    !text.is_empty()
        && text
            .bytes()
            .all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'-'))
}

/// Whether the web server looks for routes in a directory with this name.
#[must_use]
pub fn is_site_base(name: &str) -> bool {
    name.split('.').all(is_label)
}

/// What a file in the directory of a site base is about: the name of the site and the kind, or the whole zone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Subject<'a> {
    Interstitial,
    Site(&'a str),
}

fn parsed(file: &str) -> Option<(Subject<'_>, Openness)> {
    if file == NO_INTERSTITIAL {
        return Some((Subject::Interstitial, (true, true, 0)));
    }
    let (name, suffix) = file.split_once('.')?;
    let kind = SiteKind::of_suffix(suffix)?;
    is_label(name).then_some((Subject::Site(name), kind.openness()))
}

/// Whether the web server looks for files with this name. Everything else in the directory means nothing to it.
#[must_use]
pub fn is_route_file(name: &str) -> bool {
    parsed(name).is_some()
}

/// What has to change for one site, or for the warning page of a zone.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Change {
    /// Files that have to go, the one that opens the site furthest first. Whoever cannot remove one leaves
    /// the later ones: the web server follows the strictest file that is there.
    pub extra: Vec<String>,
    /// The file that has to be there and is not.
    pub missing: Option<String>,
}

/// What turns the files `found` in the directory of a site base into the ones that are `wanted`. Names that are
/// no route files are left out.
#[must_use]
pub fn changes(wanted: &BTreeSet<String>, found: &BTreeSet<String>) -> Vec<Change> {
    let mut changes: BTreeMap<Subject<'_>, Change> = BTreeMap::new();
    let mut extra: Vec<_> = found
        .difference(wanted)
        .filter_map(|file| parsed(file).map(|(subject, openness)| (openness, subject, file)))
        .collect();
    extra.sort_by_key(|(openness, _, _)| Reverse(*openness));
    for (_, subject, file) in extra {
        changes.entry(subject).or_default().extra.push(file.clone());
    }
    for file in wanted.difference(found) {
        if let Some((subject, _)) = parsed(file) {
            changes.entry(subject).or_default().missing = Some(file.clone());
        }
    }
    changes.into_values().collect()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    #[test]
    fn every_kind_can_be_made_and_has_a_name_of_its_own() {
        let mut names = BTreeSet::new();
        for kind in SiteKind::ALL {
            let made = SiteKind::new(kind.visibility(), kind.class(), kind.protected());
            assert_eq!(made, Some(kind));
            assert!(names.insert(kind.suffix()));
        }
        assert_eq!(
            names.into_iter().collect::<Vec<_>>(),
            [
                "internal-account",
                "internal-account-protected",
                "internal-anonymous",
                "internal-anonymous-protected",
                "internal-text",
                "internal-text-pictures",
                "internal-text-pictures-protected",
                "internal-text-protected",
                "public-account",
                "public-account-protected",
                "public-text",
                "public-text-pictures",
                "public-text-pictures-protected",
                "public-text-protected",
            ]
        );
    }

    #[test]
    fn a_name_says_what_the_kind_is() {
        for kind in SiteKind::ALL {
            let suffix = kind.suffix();
            assert_eq!(
                suffix.starts_with("public-"),
                kind.visibility() == Visibility::Public
            );
            assert_eq!(
                suffix.contains("-anonymous"),
                kind.class() == SiteClass::Anonymous
            );
            assert_eq!(suffix.ends_with("-protected"), kind.protected());
            assert_eq!(
                suffix.contains("-text"),
                matches!(kind.class(), SiteClass::Text | SiteClass::PicturedText)
            );
            assert_eq!(
                suffix.contains("-pictures"),
                kind.class() == SiteClass::PicturedText
            );
        }
    }

    #[test]
    fn a_site_without_an_owner_is_never_public() {
        for protected in [false, true] {
            assert_eq!(
                SiteKind::new(Visibility::Public, SiteClass::Anonymous, protected),
                None
            );
        }
    }

    #[test]
    fn the_stricter_kind_comes_first() {
        let order: Vec<_> = SiteKind::ALL
            .iter()
            .map(|kind| {
                let (public, open, pages) = kind.openness();
                (open, public, pages)
            })
            .collect();
        assert!(order.is_sorted_by(|one, next| one < next));
    }

    #[test]
    fn the_file_is_the_name_and_the_kind() {
        let name = Subdomain::parse("holiday").unwrap();
        let kind = SiteKind::new(Visibility::Public, SiteClass::Account, false).unwrap();
        assert_eq!(kind.file_name(&name), "holiday.public-account");
    }

    fn names(files: &[&str]) -> BTreeSet<String> {
        files.iter().map(|file| (*file).to_owned()).collect()
    }

    #[test]
    fn a_suffix_leads_back_to_its_kind() {
        for kind in SiteKind::ALL {
            assert_eq!(SiteKind::of_suffix(kind.suffix()), Some(kind));
        }
        for text in [
            "",
            "public",
            "public-anonymous",
            "public-account.x",
            "Public-account",
        ] {
            assert_eq!(SiteKind::of_suffix(text), None, "{text}");
        }
    }

    #[test]
    fn directories_the_web_server_looks_into() {
        for name in ["example.org", "a", "a-1.b", "-", "0.9", "xn--a.example"] {
            assert!(is_site_base(name), "{name}");
        }
        for name in [
            "",
            ".",
            "..",
            ".git",
            "a.",
            "a..b",
            "A.b",
            "a_b",
            "lost+found",
            "a/b",
            "ä.b",
            "a\u{fffd}",
        ] {
            assert!(!is_site_base(name), "{name}");
        }
    }

    #[test]
    fn files_the_web_server_looks_for() {
        for name in [
            NO_INTERSTITIAL,
            "holiday.public-account",
            "-.internal-anonymous-protected",
            "a--b.internal-account",
        ] {
            assert!(is_route_file(name), "{name}");
        }
        for name in [
            "",
            "holiday",
            ".public-account",
            "holiday.public",
            "holiday.public-anonymous",
            "holiday.public-account.bak",
            "a.b.public-account",
            "Holiday.public-account",
            ".no-interstitial.x",
            ".keep",
            "stuffcloud.sqlite3",
        ] {
            assert!(!is_route_file(name), "{name}");
        }
    }

    #[test]
    fn nothing_to_do_for_what_is_right() {
        let files = names(&["a.public-account", "b.internal-account", NO_INTERSTITIAL]);
        assert_eq!(changes(&files, &files), []);
        assert_eq!(changes(&names(&[]), &names(&["README.md", "x.txt"])), []);
    }

    #[test]
    fn every_site_has_one_change() {
        let wanted = names(&[
            "new.internal-account",
            "moved.internal-account",
            "same.public-account",
        ]);
        let found = names(&[
            NO_INTERSTITIAL,
            "gone.public-account",
            "moved.public-account",
            "same.public-account",
        ]);
        let change = |extra: &[&str], missing: Option<&str>| Change {
            extra: extra.iter().map(|file| (*file).to_owned()).collect(),
            missing: missing.map(str::to_owned),
        };
        assert_eq!(
            changes(&wanted, &found),
            [
                change(&[NO_INTERSTITIAL], None),
                change(&["gone.public-account"], None),
                change(&["moved.public-account"], Some("moved.internal-account")),
                change(&[], Some("new.internal-account")),
            ]
        );
        assert_eq!(
            changes(&names(&[NO_INTERSTITIAL]), &names(&[])),
            [change(&[], Some(NO_INTERSTITIAL))]
        );
    }

    #[test]
    fn what_opens_a_site_furthest_goes_first() {
        let all: BTreeSet<String> = SiteKind::ALL
            .iter()
            .map(|kind| format!("a.{}", kind.suffix()))
            .collect();
        let [change] = &changes(&names(&[]), &all)[..] else {
            panic!("one site");
        };
        assert_eq!(
            change.extra,
            [
                "a.public-account",
                "a.public-text-pictures",
                "a.public-text",
                "a.public-account-protected",
                "a.public-text-pictures-protected",
                "a.public-text-protected",
                "a.internal-account",
                "a.internal-anonymous",
                "a.internal-text-pictures",
                "a.internal-text",
                "a.internal-account-protected",
                "a.internal-anonymous-protected",
                "a.internal-text-pictures-protected",
                "a.internal-text-protected",
            ]
        );
    }
}
