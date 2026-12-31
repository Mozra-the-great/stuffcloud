//! The settings group `blocklist` (H-11, #55, ADR 0084): how many entries of each kind the list of what no site may have can hold.
//!
//! Every publish reads the whole list and compares every file with it. So each number has a bound that no admin can lift. What it costs at
//! the bounds is in ADR 0084.

use serde::{Deserialize, Serialize};

use crate::blocklist::EntryKind;
use crate::body::{Rule, Writable};
use crate::field::{FieldError, FieldErrorCode, JsonPointer};

/// Settings group `blocklist`: the most entries of each kind. A group that was never written means the defaults.
///
/// A number below what the list has now takes nothing away. It only refuses new entries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct BlocklistLimits {
    /// The most hashes of files (1 to 100000, default 10000). A site that is taken down adds up to 200.
    #[cfg_attr(
        feature = "openapi",
        schema(example = 10_000, minimum = 1, maximum = 100_000)
    )]
    pub hashes: u32,
    /// The most patterns for the paths of files (1 to 1000, default 100).
    #[cfg_attr(
        feature = "openapi",
        schema(example = 100, minimum = 1, maximum = 1000)
    )]
    pub paths: u32,
    /// The most texts that no file may contain (1 to 200, default 50).
    #[cfg_attr(feature = "openapi", schema(example = 50, minimum = 1, maximum = 200))]
    pub texts: u32,
}

impl Default for BlocklistLimits {
    fn default() -> Self {
        Self {
            hashes: 10_000,
            paths: 100,
            texts: 50,
        }
    }
}

impl BlocklistLimits {
    /// Name of the settings group in URLs and configuration files.
    pub const GROUP: &'static str = "blocklist";

    /// The most entries of a kind.
    #[must_use]
    pub const fn of(&self, kind: EntryKind) -> u32 {
        match kind {
            EntryKind::Sha256 => self.hashes,
            EntryKind::Path => self.paths,
            EntryKind::Text => self.texts,
        }
    }

    fn check(&self) -> Vec<FieldError> {
        [
            ("hashes", EntryKind::Sha256),
            ("paths", EntryKind::Path),
            ("texts", EntryKind::Text),
        ]
        .into_iter()
        .filter(|(_field, kind)| !(1..=kind.bound()).contains(&self.of(*kind)))
        .map(|(field, kind)| {
            FieldError::new(
                JsonPointer::root().key(field),
                FieldErrorCode::InvalidValue,
                format!(
                    "{} entries: the blocklist may have 1 to {} of this kind, because every publish is compared with all of them",
                    self.of(kind),
                    kind.bound()
                ),
            )
        })
        .collect()
    }
}

impl Writable for BlocklistLimits {
    const FIELDS: &'static [&'static str] = &["hashes", "paths", "texts"];
    const RULES: &'static [Rule<Self>] = &[Self::check];
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::body::parse_writable_value;

    fn parsed([hashes, paths, texts]: [u32; 3]) -> Result<BlocklistLimits, Vec<String>> {
        parse_writable_value::<BlocklistLimits>(
            json!({"hashes": hashes, "paths": paths, "texts": texts}),
        )
        .map_err(|errors| {
            errors
                .iter()
                .map(|error| format!("{}: {}", error.pointer, error.detail))
                .collect()
        })
    }

    #[test]
    fn each_number_has_its_bounds() {
        let standard = BlocklistLimits::default();
        assert_eq!(parsed([10_000, 100, 50]), Ok(standard));
        assert_eq!(
            EntryKind::ALL.map(|kind| standard.of(kind)),
            [10_000, 100, 50]
        );
        for fine in [[1, 1, 1], [100_000, 1_000, 200]] {
            assert_eq!(
                EntryKind::ALL.map(|kind| parsed(fine).unwrap().of(kind)),
                fine
            );
        }
        let end = "because every publish is compared with all of them";
        assert_eq!(
            parsed([0, 0, 0]).unwrap_err(),
            [
                format!(
                    "/hashes: 0 entries: the blocklist may have 1 to 100000 of this kind, {end}"
                ),
                format!("/paths: 0 entries: the blocklist may have 1 to 1000 of this kind, {end}"),
                format!("/texts: 0 entries: the blocklist may have 1 to 200 of this kind, {end}"),
            ]
        );
        for (index, most) in [100_000, 1_000, 200].into_iter().enumerate() {
            let mut numbers = [1; 3];
            numbers[index] = most + 1;
            assert_eq!(parsed(numbers).unwrap_err().len(), 1, "{index}");
        }
    }
}
