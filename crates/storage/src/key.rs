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

/// Why a [`SiteKey`], a [`DraftId`] or a [`StoreId`] is not valid.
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
    /// The id of a store is not 32 lower-case hexadecimal digits.
    #[error("the id of the store is not 32 lower-case hexadecimal digits")]
    Store,
}

/// Whether this is the text of 16 bytes.
fn is_id(text: &str) -> bool {
    let digits = text
        .bytes()
        .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'));
    text.len() == 32 && digits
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
        if is_id(text) {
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

/// The id of a store: 16 random bytes that say which database it belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreId(String);

impl StoreId {
    /// The id made of these random bytes.
    #[must_use]
    pub fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(format!("{:032x}", u128::from_be_bytes(bytes)))
    }

    /// Reads an id back from its text.
    ///
    /// # Errors
    ///
    /// [`KeyError::Store`] when it is not 32 lower-case hexadecimal digits.
    pub fn parse(text: &str) -> Result<Self, KeyError> {
        if is_id(text) {
            Ok(Self(text.to_owned()))
        } else {
            Err(KeyError::Store)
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
    use proptest::prelude::*;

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
            assert_eq!(StoreId::parse(bad), Err(KeyError::Store), "{bad:?}");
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
            (
                KeyError::Store,
                "the id of the store is not 32 lower-case hexadecimal digits",
            ),
        ] {
            assert_eq!(error.to_string(), text);
        }
    }

    /// A label by a rule written differently than [`is_label`]: letters, digits and inner hyphens.
    fn label() -> impl Strategy<Value = String> {
        "[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?"
    }

    /// Texts that are nearly right.
    fn text() -> impl Strategy<Value = String> {
        prop_oneof![any::<String>(), "[a-zA-Z0-9./\\\\_-]{0,70}", label()]
    }

    proptest! {
        #[test]
        fn a_site_of_labels_is_taken_as_it_is(
            labels in proptest::collection::vec(label(), 1..4), name in label()
        ) {
            let base = labels.join(".");
            let key = SiteKey::new(&base, &name).unwrap();
            prop_assert_eq!(key.base(), base);
            prop_assert_eq!(key.name(), name);
        }

        // Both are used as the name of one directory.
        #[test]
        fn no_site_leaves_its_directory(base in text(), name in text()) {
            if let Ok(key) = SiteKey::new(&base, &name) {
                prop_assert_eq!((key.base(), key.name()), (base.as_str(), name.as_str()));
                for (part, dots) in [(&base, true), (&name, false)] {
                    prop_assert!((1..=MAX_SITE_BASE_BYTES).contains(&part.len()));
                    prop_assert!(part.starts_with(|c: char| c.is_ascii_alphanumeric()));
                    prop_assert!(part.ends_with(|c: char| c.is_ascii_alphanumeric()));
                    prop_assert!(!part.contains(".."));
                    let plain = part.bytes().all(|byte| {
                        matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'-') || (dots && byte == b'.')
                    });
                    prop_assert!(plain);
                }
            }
        }

        #[test]
        fn a_draft_id_comes_back_from_its_text(bytes in any::<[u8; 16]>(), other in any::<[u8; 16]>()) {
            let id = DraftId::from_bytes(bytes);
            prop_assert_eq!(id.as_str().len(), 32);
            let number = u128::from_str_radix(id.as_str(), 16).unwrap();
            prop_assert_eq!(number.to_be_bytes(), bytes);
            prop_assert_eq!(DraftId::parse(id.as_str()), Ok(id.clone()));
            prop_assert_eq!(DraftId::from_bytes(other) == id, other == bytes);
            let store = StoreId::from_bytes(bytes);
            prop_assert_eq!(store.as_str(), id.as_str());
            prop_assert_eq!(StoreId::parse(id.as_str()), Ok(store));
        }

        #[test]
        fn a_text_is_a_draft_id_only_as_it_is_written(
            text in prop_oneof![any::<String>(), "[0-9a-f]{31,33}", "[0-9a-fA-F]{32}", "[0-9a-g./]{32}"]
        ) {
            match DraftId::parse(&text) {
                Ok(id) => {
                    prop_assert_eq!(id.as_str(), &text);
                    let number = u128::from_str_radix(&text, 16).unwrap();
                    prop_assert_eq!(id, DraftId::from_bytes(number.to_be_bytes()));
                }
                Err(error) => {
                    prop_assert_eq!(error, KeyError::Draft);
                    let number = u128::from_str_radix(&text, 16);
                    let other = number.map_or(true, |number| format!("{number:032x}") != text);
                    prop_assert!(other);
                }
            }
        }
    }
}
