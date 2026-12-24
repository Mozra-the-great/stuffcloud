//! How Caddy finds out about a site: one empty file per site (ADR 0049).
//!
//! `<routes>/<site base>/<name>.<kind>` is there while the site is served; its kind says to whom and
//! how. Caddy looks for it at every request, so a change counts from the next one on, without a restart and
//! also while `app` is down. No file means an unknown name. The file is made, renamed and deleted by `app`.

use crate::hosting::{SiteClass, Visibility};
use crate::subdomain::Subdomain;

/// In the directory of a site base: no warning page before the public sites of the zone (SPEC 5.2). The
/// file has to be there to switch the page off, so losing it only shows a page too many. No name of a site
/// starts with a dot.
pub const NO_INTERSTITIAL: &str = ".no-interstitial";

/// Who gets a site, and how.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SiteKind {
    visibility: Visibility,
    class: SiteClass,
    protected: bool,
}

impl SiteKind {
    /// Every kind there is. Where two files are left for one site, the stricter kind comes first: `edge` is asked
    /// before nobody is, and the LAN alone gets it before the internet does.
    pub const ALL: [Self; 6] = [
        Self::of(Visibility::Internal, SiteClass::Anonymous, true),
        Self::of(Visibility::Internal, SiteClass::Account, true),
        Self::of(Visibility::Public, SiteClass::Account, true),
        Self::of(Visibility::Internal, SiteClass::Anonymous, false),
        Self::of(Visibility::Internal, SiteClass::Account, false),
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
        match (self.visibility, self.class, self.protected) {
            (Visibility::Internal, SiteClass::Anonymous, false) => "internal-anonymous",
            (Visibility::Internal, SiteClass::Anonymous, true) => "internal-anonymous-protected",
            (Visibility::Internal, SiteClass::Account, false) => "internal-account",
            (Visibility::Internal, SiteClass::Account, true) => "internal-account-protected",
            // `new` makes no public site without an owner.
            (Visibility::Public, _, false) => "public-account",
            (Visibility::Public, _, true) => "public-account-protected",
        }
    }

    /// The name of the file of a site, in the directory of its site base.
    #[must_use]
    pub fn file_name(self, name: &Subdomain) -> String {
        format!("{}.{}", name.as_str(), self.suffix())
    }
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
                "public-account",
                "public-account-protected",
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
        let order: Vec<(bool, bool)> = SiteKind::ALL
            .iter()
            .map(|kind| (!kind.protected(), kind.visibility() == Visibility::Public))
            .collect();
        assert!(order.is_sorted());
    }

    #[test]
    fn the_file_is_the_name_and_the_kind() {
        let name = Subdomain::parse("holiday").unwrap();
        let kind = SiteKind::new(Visibility::Public, SiteClass::Account, false).unwrap();
        assert_eq!(kind.file_name(&name), "holiday.public-account");
    }
}
