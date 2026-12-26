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

/// What a visitor has to do before the web server sends a page of the site.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Guard {
    /// `edge` alone answers, and Caddy sends the page of the text once ([`crate::read_once`]). Nothing of it is served by its path.
    Once,
    /// `edge` decides about each request (a password).
    Edge,
    /// Nothing.
    None,
}

/// Who gets a site, and how.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SiteKind {
    visibility: Visibility,
    class: SiteClass,
    guard: Guard,
}

impl SiteKind {
    /// Every kind there is. Where two files are left for one site, the stricter kind comes first: a text that is
    /// read once before a password, `edge` is asked before nobody is, the LAN alone gets it before the internet does, and what its pages may do comes last.
    pub const ALL: [Self; 18] = [
        Self::of(Visibility::Internal, SiteClass::Text, Guard::Once),
        Self::of(Visibility::Internal, SiteClass::PicturedText, Guard::Once),
        Self::of(Visibility::Public, SiteClass::Text, Guard::Once),
        Self::of(Visibility::Public, SiteClass::PicturedText, Guard::Once),
        Self::of(Visibility::Internal, SiteClass::Text, Guard::Edge),
        Self::of(Visibility::Internal, SiteClass::PicturedText, Guard::Edge),
        Self::of(Visibility::Internal, SiteClass::Anonymous, Guard::Edge),
        Self::of(Visibility::Internal, SiteClass::Account, Guard::Edge),
        Self::of(Visibility::Public, SiteClass::Text, Guard::Edge),
        Self::of(Visibility::Public, SiteClass::PicturedText, Guard::Edge),
        Self::of(Visibility::Public, SiteClass::Account, Guard::Edge),
        Self::of(Visibility::Internal, SiteClass::Text, Guard::None),
        Self::of(Visibility::Internal, SiteClass::PicturedText, Guard::None),
        Self::of(Visibility::Internal, SiteClass::Anonymous, Guard::None),
        Self::of(Visibility::Internal, SiteClass::Account, Guard::None),
        Self::of(Visibility::Public, SiteClass::Text, Guard::None),
        Self::of(Visibility::Public, SiteClass::PicturedText, Guard::None),
        Self::of(Visibility::Public, SiteClass::Account, Guard::None),
    ];

    const fn of(visibility: Visibility, class: SiteClass, guard: Guard) -> Self {
        Self {
            visibility,
            class,
            guard,
        }
    }

    /// The kind of a site. `None` for what there is not: a public site without an owner, in any zone (ZT-10), and a site other than
    /// a text that is read once.
    #[must_use]
    pub const fn new(visibility: Visibility, class: SiteClass, guard: Guard) -> Option<Self> {
        match (visibility, class, guard) {
            (Visibility::Public, SiteClass::Anonymous, _)
            | (_, SiteClass::Anonymous | SiteClass::Account, Guard::Once) => None,
            _ => Some(Self::of(visibility, class, guard)),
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

    /// What a visitor has to do first.
    #[must_use]
    pub const fn guard(self) -> Guard {
        self.guard
    }

    /// The last part of the file name.
    #[must_use]
    pub const fn suffix(self) -> &'static str {
        use SiteClass::{Account, Anonymous, PicturedText, Text};
        use Visibility::{Internal, Public};
        match (self.visibility, self.class, self.guard) {
            (Internal, Anonymous, Guard::None) => "internal-anonymous",
            (Internal, Anonymous, Guard::Edge | Guard::Once) => "internal-anonymous-protected",
            (Internal, Account, Guard::None) => "internal-account",
            (Internal, Account, Guard::Edge | Guard::Once) => "internal-account-protected",
            (Internal, Text, Guard::None) => "internal-text",
            (Internal, Text, Guard::Edge) => "internal-text-protected",
            (Internal, Text, Guard::Once) => "internal-text-once",
            (Internal, PicturedText, Guard::None) => "internal-text-pictures",
            (Internal, PicturedText, Guard::Edge) => "internal-text-pictures-protected",
            (Internal, PicturedText, Guard::Once) => "internal-text-pictures-once",
            (Public, Text, Guard::None) => "public-text",
            (Public, Text, Guard::Edge) => "public-text-protected",
            (Public, Text, Guard::Once) => "public-text-once",
            (Public, PicturedText, Guard::None) => "public-text-pictures",
            (Public, PicturedText, Guard::Edge) => "public-text-pictures-protected",
            (Public, PicturedText, Guard::Once) => "public-text-pictures-once",
            // `new` makes no public site without an owner, and none of these that is read once.
            (Public, Account | Anonymous, Guard::None) => "public-account",
            (Public, Account | Anonymous, Guard::Edge | Guard::Once) => "public-account-protected",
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
            self.guard,
            pages,
        )
    }
}

/// See [`SiteKind::openness`].
type Openness = (bool, Guard, u8);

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
        return Some((Subject::Interstitial, (true, Guard::None, 0)));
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
            let made = SiteKind::new(kind.visibility(), kind.class(), kind.guard());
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
                "internal-text-once",
                "internal-text-pictures",
                "internal-text-pictures-once",
                "internal-text-pictures-protected",
                "internal-text-protected",
                "public-account",
                "public-account-protected",
                "public-text",
                "public-text-once",
                "public-text-pictures",
                "public-text-pictures-once",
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
            assert_eq!(suffix.ends_with("-protected"), kind.guard() == Guard::Edge);
            assert_eq!(suffix.ends_with("-once"), kind.guard() == Guard::Once);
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
        for guard in [Guard::None, Guard::Edge, Guard::Once] {
            assert_eq!(
                SiteKind::new(Visibility::Public, SiteClass::Anonymous, guard),
                None
            );
        }
    }

    #[test]
    fn only_a_text_is_read_once() {
        for visibility in [Visibility::Internal, Visibility::Public] {
            for class in [SiteClass::Anonymous, SiteClass::Account] {
                assert_eq!(SiteKind::new(visibility, class, Guard::Once), None);
            }
            for class in [SiteClass::Text, SiteClass::PicturedText] {
                let kind = SiteKind::new(visibility, class, Guard::Once).unwrap();
                assert_eq!(kind.guard(), Guard::Once);
            }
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
        let kind = SiteKind::new(Visibility::Public, SiteClass::Account, Guard::None).unwrap();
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
                "a.public-text-pictures-once",
                "a.public-text-once",
                "a.internal-account",
                "a.internal-anonymous",
                "a.internal-text-pictures",
                "a.internal-text",
                "a.internal-account-protected",
                "a.internal-anonymous-protected",
                "a.internal-text-pictures-protected",
                "a.internal-text-protected",
                "a.internal-text-pictures-once",
                "a.internal-text-once",
            ]
        );
    }
}
