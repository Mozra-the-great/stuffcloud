use std::collections::{BTreeMap, BTreeSet};

use proptest::prelude::*;
use unicode_normalization::UnicodeNormalization;

use super::*;
use crate::usage::LimitKind;

fn path(text: &str) -> SafeRelPath {
    SafeRelPath::parse(text).unwrap()
}

fn index(files: &[(&str, u64)]) -> Index {
    let mut index = Index::default();
    for (name, size) in files {
        index.insert(&path(name), *size, Limits::NONE).unwrap();
    }
    index
}

fn collision(index: &Index, name: &str) -> Option<String> {
    match index.with(&path(name), 0, Limits::NONE) {
        Err(StorageError::Collision { existing }) => Some(existing),
        Ok(_) => None,
        Err(other) => panic!("{other:?}"),
    }
}

#[test]
fn it_counts_bytes_files_and_folders() {
    let mut index = index(&[("a/b/c.txt", 5), ("a/b/d.txt", 7), ("a/e.txt", 1), ("f", 0)]);
    assert_eq!(
        index.usage(),
        Usage {
            bytes: 13,
            files: 4,
            folders: 2
        }
    );
    assert_eq!(index.size(&path("a/b/d.txt")), Some(7));
    assert_eq!(index.size(&path("a/b")), None);
    assert_eq!(index.size(&path("a/x")), None);

    // A file that is replaced counts once, with its new size.
    index.insert(&path("a/b/c.txt"), 2, Limits::NONE).unwrap();
    assert_eq!(index.usage().bytes, 10);
    assert_eq!(index.usage().files, 4);

    assert_eq!(index.remove(&path("a/b/c.txt")), Some(0));
    assert_eq!(index.remove(&path("a/b/c.txt")), None);
    assert_eq!(index.remove(&path("a/b/d.txt")), Some(1));
    assert_eq!(index.usage().folders, 1);
    assert_eq!(index.remove(&path("a/e.txt")), Some(1));
    assert_eq!(index.remove(&path("f")), Some(0));
    assert_eq!(index.usage(), Usage::default());
    assert!(index.root.0.is_empty());
}

#[test]
fn a_chain_of_folders_goes_with_its_last_file() {
    let mut index = index(&[("a/b/c/d.txt", 1)]);
    assert_eq!(index.usage().folders, 3);
    assert_eq!(index.remove(&path("a/b/c/d.txt")), Some(3));
    assert_eq!(index.usage(), Usage::default());
}

#[test]
fn names_that_some_file_system_takes_for_one_collide() {
    let index = index(&[
        ("Read Me.txt", 1),
        ("css/Site.css", 1),
        ("stra\u{df}e.html", 1),
        ("\u{e9}t\u{e9}.html", 1),
        ("\u{3c3}.txt", 1),
    ]);
    for (name, existing) in [
        ("read me.TXT", "Read Me.txt"),
        ("CSS/other.css", "css"),
        ("css/site.css", "css/Site.css"),
        ("STRASSE.html", "stra\u{df}e.html"),
        ("stra\u{1e9e}e.html", "stra\u{df}e.html"),
        ("\u{c9}T\u{c9}.html", "\u{e9}t\u{e9}.html"),
        ("\u{3c2}.txt", "\u{3c3}.txt"),
    ] {
        assert_eq!(collision(&index, name).as_deref(), Some(existing), "{name}");
    }
    for name in ["Read Me.txt", "css/Other.css", "ete.html", "read-me.txt"] {
        assert_eq!(collision(&index, name), None, "{name}");
    }
}

#[test]
fn a_name_is_a_file_or_a_folder() {
    let index = index(&[("a/b.txt", 1), ("c", 1)]);
    assert_eq!(collision(&index, "a").as_deref(), Some("a"));
    assert_eq!(collision(&index, "c/d").as_deref(), Some("c"));
    assert_eq!(collision(&index, "a/b.txt/c/d").as_deref(), Some("a/b.txt"));
}

#[test]
fn limits_are_those_of_the_result() {
    let mut index = index(&[("a/b", 6), ("c", 3)]);
    let limits = Limits {
        bytes: 10,
        files: 3,
        folders: 2,
    };
    let kind = |index: &Index, name, size, limits| match index.with(&path(name), size, limits) {
        Ok(_) => None,
        Err(StorageError::Limit(kind)) => Some(kind),
        Err(other) => panic!("{other:?}"),
    };
    assert_eq!(kind(&index, "d", 1, limits), None);
    assert_eq!(kind(&index, "d", 2, limits), Some(LimitKind::Bytes));
    // The file that is replaced gives its bytes back, and no file is added.
    assert_eq!(kind(&index, "a/b", 7, limits), None);
    assert_eq!(kind(&index, "a/b", 8, limits), Some(LimitKind::Bytes));
    assert_eq!(kind(&index, "x/d", 0, limits), None);
    assert_eq!(kind(&index, "x/y/d", 0, limits), Some(LimitKind::Folders));
    index.insert(&path("d"), 0, limits).unwrap();
    assert_eq!(kind(&index, "e", 0, limits), Some(LimitKind::Files));
    assert_eq!(kind(&index, "c", 0, limits), None);
    // A refused file is not noted.
    assert!(index.insert(&path("e"), 0, limits).is_err());
    assert_eq!(index.size(&path("e")), None);
    assert_eq!(index.usage().files, 3);
}

/// Folders of all files of the model.
fn folders(files: &BTreeMap<String, u64>) -> u64 {
    let mut all = BTreeSet::new();
    for name in files.keys() {
        for (at, _) in name.match_indices('/') {
            let _new = all.insert(name.split_at(at).0.to_owned());
        }
    }
    u64::try_from(all.len()).unwrap()
}

proptest! {
    // The index agrees with a plain map after any sequence of changes.
    #[test]
    fn it_agrees_with_a_map(
        changes in proptest::collection::vec(("[abA](/[abA]){0,3}", 0_u64..100, any::<bool>()), 0..40)
    ) {
        let mut index = Index::default();
        let mut model: BTreeMap<String, u64> = BTreeMap::new();
        for (name, size, put) in changes {
            if put {
                let lower = name.to_lowercase();
                // A collision: some prefix pair of the two is equal but for case, or a file is a folder.
                let clash = model.keys().any(|there| {
                    let other = there.to_lowercase();
                    let shared = there
                        .split('/')
                        .zip(name.split('/'))
                        .take_while(|(a, b)| a == b)
                        .count();
                    let (there, new) = (there.split('/').count(), name.split('/').count());
                    if shared == there || shared == new {
                        return there != new;
                    }
                    other.split('/').nth(shared) == lower.split('/').nth(shared)
                });
                let result = index.insert(&path(&name), size, Limits::NONE);
                prop_assert_eq!(result.is_err(), clash, "{}", name);
                if !clash {
                    let _old = model.insert(name, size);
                }
            } else {
                let there = model.remove(&name).is_some();
                prop_assert_eq!(index.remove(&path(&name)).is_some(), there);
            }
            prop_assert_eq!(index.usage(), Usage {
                bytes: model.values().sum(),
                files: u64::try_from(model.len()).unwrap(),
                folders: folders(&model),
            });
        }
    }
}

/// Names as an upload can have them: any character, more of those that have a case or a decomposed form.
fn name() -> impl Strategy<Value = String> {
    let special = "aA\u{e9}\u{c9}\u{df}\u{1e9e}\u{130}\u{131}\u{3c3}\u{3c2}\u{3a3}\u{1fb3}\u{1f80}\u{390}\u{149}\u{1f0}\u{fb01}\u{ac00}\u{301}\u{307}\u{323}\u{345}\u{13a0}\u{ab70}";
    let special: Vec<char> = special.chars().collect();
    let character = prop_oneof![
        2 => proptest::sample::select(special),
        1 => any::<char>(),
    ];
    proptest::collection::vec(character, 1..12)
        .prop_map(String::from_iter)
        .prop_filter("no single name", |name| {
            !name.contains('/') && SafeRelPath::parse(name).is_ok()
        })
}

/// Other spellings of a name: composed, decomposed, and in the other case.
///
/// The case is changed in the decomposed name, as Unicode says for a comparison without case (D145): the capital
/// of a composed letter with an iota below it has the next accent on the iota, which is another name.
fn spellings(name: &str) -> [String; 6] {
    let name: String = name.nfd().collect();
    let (upper, lower) = (name.to_uppercase(), name.to_lowercase());
    [
        name.nfc().collect(),
        name.nfd().collect(),
        upper.nfc().collect(),
        upper.nfd().collect(),
        lower.nfc().collect(),
        lower.nfd().collect(),
    ]
}

/// Every single character, so that nothing depends on what is drawn below.
#[test]
fn every_character_is_equal_to_itself_in_the_other_case_and_form() {
    let mut compared = 0_u32;
    for character in '\0'..=char::MAX {
        // Most have neither another case nor another form; to compare them with themselves only takes time.
        if character.to_uppercase().eq([character])
            && character.to_lowercase().eq([character])
            && [character].into_iter().nfd().eq([character])
            && [character].into_iter().nfc().eq([character])
        {
            continue;
        }
        compared += 1;
        let name = character.to_string();
        for other in spellings(&name) {
            assert_eq!(folded(&other), folded(&name), "{character:?} {other:?}");
        }
    }
    // More than the 11 172 syllables of Hangul alone.
    assert!(compared > 12_000, "{compared}");
}

proptest! {
    // Whatever two spellings of a name are, a draft holds one file for them, and says so.
    #[test]
    fn spellings_of_one_name_never_make_two_files(first in name(), below in name()) {
        let mut index = Index::default();
        let there = path(&first);
        index.insert(&there, 1, Limits::NONE).unwrap();
        for other in spellings(&first) {
            // In another case it may be a name no upload can have.
            let Ok(other) = SafeRelPath::parse(&other) else {
                continue;
            };
            match index.with(&other, 2, Limits::NONE) {
                Ok(usage) => {
                    prop_assert_eq!(&other, &there);
                    prop_assert_eq!(usage.files, 1);
                    prop_assert_eq!(usage.bytes, 2);
                }
                Err(StorageError::Collision { existing }) => {
                    prop_assert_ne!(&other, &there);
                    prop_assert_eq!(existing.as_str(), there.as_str());
                }
                Err(error) => prop_assert!(false, "{error:?}"),
            }
            // Nor a directory next to the file.
            let inner = path(&format!("{}/{below}", other.as_str()));
            let refused = matches!(
                index.with(&inner, 0, Limits::NONE),
                Err(StorageError::Collision { existing }) if existing == there.as_str()
            );
            prop_assert!(refused);
        }
        prop_assert_eq!(index.remove(&there), Some(0));
        prop_assert_eq!(index.usage(), Usage::default());
    }

    // Names that differ in more than case and form are two files.
    #[test]
    fn other_names_make_two_files(first in name(), second in name()) {
        prop_assume!(folded(&first) != folded(&second));
        let mut index = Index::default();
        index.insert(&path(&first), 1, Limits::NONE).unwrap();
        index.insert(&path(&second), 2, Limits::NONE).unwrap();
        prop_assert_eq!(index.usage(), Usage { bytes: 3, files: 2, folders: 0 });
        prop_assert_eq!(index.size(&path(&first)), Some(1));
        prop_assert_eq!(index.size(&path(&second)), Some(2));
    }
}
