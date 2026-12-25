//! The response headers of the app and of hosted sites (`docs/security/hosting.md` section 6).
//!
//! This is the one place in code that has them: the Caddy configuration is generated from here
//! ([`crate::caddy`]) and `edge` answers with them. A test reads the sets in that document and
//! compares them in full, so neither can change alone.

/// Stands in the policy of a site for who may frame it: the site itself, and on the LAN listener
/// the app (its preview). The tunnel listener never names the app address.
pub const FRAME_ANCESTORS: &str = "{frame_ancestors}";

/// Which complete set of headers an answer carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeaderSet {
    /// A site without an owner: no scripts, nothing from elsewhere.
    SiteAnonymous,
    /// A site of an account: loads from anywhere, sends only to itself (ADR 0032).
    SiteAccount,
    /// A text of an account: nothing runs and nothing is loaded. Its styles are in the page, which has a policy with their hash.
    SiteText,
    /// The same with pictures from anywhere (ADR 0068).
    SiteTextPictures,
    /// A page stuffcloud writes on a site address, without a form.
    Page,
    /// The same with a form (password, burn confirmation, report).
    PageForm,
    /// The static files of the app itself.
    App,
}

const CSP_SITE_ANONYMOUS: &str = "default-src 'none'; script-src 'none'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; font-src 'self' data:; media-src 'self'; frame-src 'self'; connect-src 'none'; worker-src 'none'; object-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors {frame_ancestors}";
const CSP_SITE_ACCOUNT: &str = "default-src 'self' https: data: blob:; script-src 'self' https: blob: 'unsafe-inline' 'unsafe-eval'; style-src 'self' https: data: blob: 'unsafe-inline'; connect-src 'self' data: blob:; worker-src 'self' blob:; object-src 'none'; base-uri 'self'; form-action 'self'; frame-ancestors {frame_ancestors}";
const CSP_SITE_TEXT: &str = "default-src 'none'; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'; frame-ancestors {frame_ancestors}";
const CSP_SITE_TEXT_PICTURES: &str = "default-src 'none'; style-src 'unsafe-inline'; img-src https:; base-uri 'none'; form-action 'none'; frame-ancestors {frame_ancestors}";
const CSP_PAGE: &str = "default-src 'none'; style-src 'unsafe-inline'; img-src data:; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";
const CSP_PAGE_FORM: &str = "default-src 'none'; style-src 'unsafe-inline'; img-src data:; base-uri 'none'; form-action 'self'; frame-ancestors 'none'";
const CSP_APP: &str = "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self' data: blob:; font-src 'self'; connect-src 'self' blob:; worker-src 'self'; manifest-src 'self'; frame-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

/// Hardware, payment and passkeys off.
const PERMISSIONS_NONE: &str = "bluetooth=(), camera=(), display-capture=(), geolocation=(), hid=(), identity-credentials-get=(), local-network-access=(), microphone=(), midi=(), otp-credentials=(), payment=(), publickey-credentials-create=(), publickey-credentials-get=(), serial=(), usb=()";
/// The same, but the app itself uses passkeys.
const PERMISSIONS_APP: &str = "bluetooth=(), camera=(), display-capture=(), geolocation=(), hid=(), identity-credentials-get=(), local-network-access=(), microphone=(), midi=(), otp-credentials=(), payment=(), publickey-credentials-create=(self), publickey-credentials-get=(self), serial=(), usb=()";

/// HTTPS only, for this name alone; also the one header Caddy adds to the answers of the API.
pub const STRICT_TRANSPORT_SECURITY: (&str, &str) =
    ("Strict-Transport-Security", "max-age=31536000");

const NO_INDEX: (&str, &str) = ("X-Robots-Tag", "noindex");
const NO_FRAME: (&str, &str) = ("X-Frame-Options", "DENY");
/// What a site says about caches, unless it is protected: ask before each use.
pub const REVALIDATE: (&str, &str) = ("Cache-Control", "private, no-cache");

/// Never kept by anybody: every page of ours, and what replaces the `Cache-Control` of a site for
/// protected content (section 6.3).
pub const NO_STORE: (&str, &str) = ("Cache-Control", "no-store");

impl HeaderSet {
    /// Every set.
    pub const ALL: [Self; 7] = [
        Self::SiteAnonymous,
        Self::SiteAccount,
        Self::SiteText,
        Self::SiteTextPictures,
        Self::Page,
        Self::PageForm,
        Self::App,
    ];

    /// The name of the set in `docs/security/hosting.md`.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::SiteAnonymous => "site-anonymous",
            Self::SiteAccount => "site-account",
            Self::SiteText => "site-text",
            Self::SiteTextPictures => "site-text-pictures",
            Self::Page => "page",
            Self::PageForm => "page-form",
            Self::App => "app",
        }
    }

    /// The headers of the set, name and value. [`FRAME_ANCESTORS`] in the policy of a site is still to be replaced.
    #[must_use]
    pub fn headers(self) -> Vec<(&'static str, &'static str)> {
        let (policy, permissions, referrer) = match self {
            Self::SiteAnonymous => (CSP_SITE_ANONYMOUS, PERMISSIONS_NONE, "no-referrer"),
            Self::SiteAccount => (CSP_SITE_ACCOUNT, PERMISSIONS_NONE, "no-referrer"),
            Self::SiteText => (CSP_SITE_TEXT, PERMISSIONS_NONE, "no-referrer"),
            Self::SiteTextPictures => (CSP_SITE_TEXT_PICTURES, PERMISSIONS_NONE, "no-referrer"),
            Self::Page => (CSP_PAGE, PERMISSIONS_NONE, "no-referrer"),
            // Under `no-referrer` a form sends `Origin: null`, which `edge` could not check.
            Self::PageForm => (CSP_PAGE_FORM, PERMISSIONS_NONE, "same-origin"),
            Self::App => (CSP_APP, PERMISSIONS_APP, "no-referrer"),
        };
        let mut set = vec![
            ("Content-Security-Policy", policy),
            ("Cross-Origin-Opener-Policy", "same-origin"),
            ("Cross-Origin-Resource-Policy", "same-origin"),
            ("Origin-Agent-Cluster", "?1"),
            ("Permissions-Policy", permissions),
            ("Referrer-Policy", referrer),
            STRICT_TRANSPORT_SECURITY,
            ("X-Content-Type-Options", "nosniff"),
        ];
        set.extend_from_slice(match self {
            Self::SiteAnonymous | Self::SiteAccount | Self::SiteText | Self::SiteTextPictures => {
                &[NO_INDEX, REVALIDATE]
            }
            Self::Page | Self::PageForm => &[NO_FRAME, NO_INDEX, NO_STORE],
            Self::App => &[NO_FRAME],
        });
        set
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    const DOCUMENT: &str = include_str!("../../../docs/security/hosting.md");

    /// The lines of the code block with this info string, sorted.
    fn block(info: &str) -> Vec<&'static str> {
        let (_, rest) = DOCUMENT.split_once(&format!("\n```{info}\n")).unwrap();
        let (block, _) = rest.split_once("\n```").unwrap();
        let mut lines: Vec<&str> = block.lines().collect();
        lines.sort_unstable();
        lines
    }

    #[test]
    fn every_set_is_the_one_in_the_document() {
        for set in HeaderSet::ALL {
            let mut lines: Vec<String> = set
                .headers()
                .iter()
                .map(|(name, value)| format!("{name}: {value}"))
                .collect();
            lines.sort();
            assert_eq!(lines, block(&format!("http headers:{}", set.id())));
        }
    }

    #[test]
    fn the_document_has_no_set_the_code_does_not_know() {
        let known: BTreeSet<&str> = HeaderSet::ALL.iter().map(|set| set.id()).collect();
        let documented: BTreeSet<&str> = DOCUMENT
            .lines()
            .filter_map(|line| line.strip_prefix("```http headers:"))
            .collect();
        assert_eq!(documented, known);
    }

    #[test]
    fn protected_content_replaces_the_cache_rule() {
        let (name, value) = NO_STORE;
        assert_eq!(
            block("http override:protected"),
            [format!("{name}: {value}")]
        );
    }

    #[test]
    fn a_name_appears_once_in_a_set() {
        for set in HeaderSet::ALL {
            let headers = set.headers();
            let names: BTreeSet<&str> = headers.iter().map(|(name, _)| *name).collect();
            assert_eq!(names.len(), headers.len(), "{}", set.id());
        }
    }

    #[test]
    fn only_the_sites_say_who_may_frame_them() {
        for set in HeaderSet::ALL {
            let open = set
                .headers()
                .iter()
                .any(|(_, value)| value.contains(FRAME_ANCESTORS));
            assert_eq!(open, set.id().starts_with("site-"), "{}", set.id());
        }
    }
}
