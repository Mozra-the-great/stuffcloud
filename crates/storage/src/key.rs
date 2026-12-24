//! The names of trees: sites and drafts.

use std::fmt;

/// Longest site base in bytes (the longest DNS name).
pub const MAX_SITE_BASE_BYTES: usize = 253;

/// Longest DNS label in bytes.
const MAX_LABEL_BYTES: usize = 63;

/// The address of a site: its site base (`example.com`, `web.example.com`) and its name below it.
///
/// Both become a directory name, so both are checked here, whoever calls: lower-case DNS labels cannot
/// leave a directory, cannot be hidden (`.work` is the store's own) and cannot differ only in case. The list
/// of reserved names is not asked: a name that is reserved later must still be found and removed.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SiteKey {
    base: String,
    name: String,
}

/// Why a [`SiteKey`] or a [`DraftId`] is not valid.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum KeyError {
    /// The site base is not a lower-case DNS name.
    #[error("the site base is not a lower-case DNS name")]
    Base,
    /// The name of the site is not a lower-case DNS label.
    #[error("the site name is not a lower-case DNS label")]
    Name,
    /// The id of a draft is not 32 lower-case hexadecimal digits.
    #[error("the draft id is not 32 lower-case hexadecimal digits")]
    Draft,
}

fn is_label(label: &str) -> bool {
    !label.is_empty()
        && label.len() <= MAX_LABEL_BYTES
        && !label.starts_with('-')
        && !label.ends_with('-')
        && label
            .bytes()
            .all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'-'))
}

impl SiteKey {
    /// The site `name` below `base`.
    ///
    /// # Errors
    ///
    /// [`KeyError::Base`] or [`KeyError::Name`] when a part is not made of lower-case DNS labels.
    pub fn new(base: &str, name: &str) -> Result<Self, KeyError> {
        if base.len() > MAX_SITE_BASE_BYTES || !base.split('.').all(is_label) {
            return Err(KeyError::Base);
        }
        if !is_label(name) {
            return Err(KeyError::Name);
        }
        Ok(Self {
            base: base.to_owned(),
            name: name.to_owned(),
        })
    }

    /// The site base.
    #[must_use]
    pub fn base(&self) -> &str {
        &self.base
    }

    /// The name below the site base.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }
}

/// The id of a draft: 16 bytes the caller draws at random and never uses twice.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DraftId(String);

impl DraftId {
    /// The id made of these random bytes.
    #[must_use]
    pub fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(format!("{:032x}", u128::from_be_bytes(bytes)))
    }

    /// Reads an id back from its text.
    ///
    /// # Errors
    ///
    /// [`KeyError::Draft`] when it is not 32 lower-case hexadecimal digits.
    pub fn parse(text: &str) -> Result<Self, KeyError> {
        let digits = text
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'));
        if text.len() == 32 && digits {
            Ok(Self(text.to_owned()))
        } else {
            Err(KeyError::Draft)
        }
    }

    /// The text of the id.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for DraftId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_site_has_a_base_and_a_name() {
        let key = SiteKey::new("web.example.com", "my-site-1").unwrap();
        assert_eq!(key.base(), "web.example.com");
        assert_eq!(key.name(), "my-site-1");
        // One label is a base too (a development address such as `localhost`).
        assert!(SiteKey::new("localhost", "a").is_ok());
    }

    #[test]
    fn a_base_or_a_name_that_is_no_dns_name_is_refused() {
        for bad in [
            "",
            ".",
            "..",
            "../x",
            "a/b",
            "a\\b",
            "/etc",
            ".work",
            "example.com.",
            "example..com",
            "Example.com",
            "-a.example.com",
            "a-.example.com",
            "a b",
            "a_b",
            "\u{e4}.example.com",
            "a\0",
            "lost+found",
        ] {
            assert_eq!(SiteKey::new(bad, "site"), Err(KeyError::Base), "{bad:?}");
            assert_eq!(
                SiteKey::new("example.com", bad),
                Err(KeyError::Name),
                "{bad:?}"
            );
        }
        assert_eq!(SiteKey::new("example.com", "a.b"), Err(KeyError::Name));
    }

    #[test]
    fn lengths_are_inclusive() {
        let label = "a".repeat(MAX_LABEL_BYTES);
        assert!(SiteKey::new("example.com", &label).is_ok());
        assert_eq!(
            SiteKey::new("example.com", &format!("{label}a")),
            Err(KeyError::Name)
        );
        // Three labels of 63 and one of 61, with their dots: 253.
        let base = format!("{label}.{label}.{label}.{}", "b".repeat(61));
        assert_eq!(base.len(), MAX_SITE_BASE_BYTES);
        assert!(SiteKey::new(&base, "site").is_ok());
        assert_eq!(
            SiteKey::new(&format!("{base}b"), "site"),
            Err(KeyError::Base)
        );
    }

    #[test]
    fn a_draft_id_is_its_bytes_in_hexadecimal() {
        let mut bytes = [0; 16];
        bytes[1] = 0xab;
        bytes[15] = 1;
        let id = DraftId::from_bytes(bytes);
        assert_eq!(id.as_str(), "00ab0000000000000000000000000001");
        assert_eq!(id.to_string(), id.as_str());
        assert_eq!(DraftId::parse(id.as_str()), Ok(id));
        let digits = "0123456789abcdef0123456789abcdef";
        assert!(DraftId::parse(digits).is_ok());
        for bad in [
            "",
            "..",
            digits.trim_start_matches('0'),
            &format!("{digits}0"),
            "0123456789ABCDEF0123456789abcdef",
            "0123456789abcdeg0123456789abcdef",
            "../3456789abcdef0123456789abcdef",
        ] {
            assert_eq!(DraftId::parse(bad), Err(KeyError::Draft), "{bad:?}");
        }
    }

    #[test]
    fn errors_say_what_is_wrong() {
        for (error, text) in [
            (KeyError::Base, "the site base is not a lower-case DNS name"),
            (
                KeyError::Name,
                "the site name is not a lower-case DNS label",
            ),
            (
                KeyError::Draft,
                "the draft id is not 32 lower-case hexadecimal digits",
            ),
        ] {
            assert_eq!(error.to_string(), text);
        }
    }
}
