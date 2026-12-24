use std::collections::{BTreeMap, BTreeSet};

use proptest::prelude::*;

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
