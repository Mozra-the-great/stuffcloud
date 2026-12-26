//! Tests of what a site can have out of an archive. The rules of the format are those of `crates/core/tests/zip_reader.rs`.

use stuffcloud_core::unzip::MARKED_PLACES;

use super::*;
use crate::crafted::{Entry, archive, site};
use crate::hosting::{ACCOUNT_ARCHIVE_MEMORY, ARCHIVE_MEMORY};

const WIDE: Limits = Limits {
    bytes: 10_000_000,
    files: 100,
    folders: 100,
};

/// The answer of [`check`], or the problem document as JSON.
fn checked(archive: &[u8], limits: Limits) -> Result<ArchiveDocument, serde_json::Value> {
    checked_with(archive, limits, &ArchiveSettings::default())
}

fn checked_with(
    archive: &[u8],
    limits: Limits,
    settings: &ArchiveSettings,
) -> Result<ArchiveDocument, serde_json::Value> {
    check(&mut &*archive, limits, settings)
        .map_err(|problem| serde_json::to_value(problem.body()).unwrap())
}

/// The type, the entry and the text of a refusal.
fn refused(archive: &[u8], limits: Limits) -> (String, Option<String>, String) {
    let problem = checked(archive, limits).unwrap_err();
    let text = |name: &str| problem[name].as_str().map(str::to_owned);
    let kind = text("type").unwrap();
    let kind = kind.rsplit_once('#').unwrap().1.to_owned();
    (kind, text("entry"), text("detail").unwrap())
}

#[test]
fn an_archive_is_described() {
    let document = checked(
        &site([
            Entry::folder("img/"),
            Entry::stored("img/a.png", b"12345"),
            Entry::stored("img/deep/b.png", b""),
            Entry::stored("img/.DS_Store", b"rubbish"),
            Entry::stored("__MACOSX/img/._a.png", b"rubbish"),
        ]),
        WIDE,
    )
    .unwrap();
    assert_eq!(
        serde_json::to_value(document).unwrap(),
        serde_json::json!({
            "usage": {"bytes": 14, "files": 3, "folders": 2},
            "left_out": {"count": 2, "names": ["img/.DS_Store", "__MACOSX/img/._a.png"]},
        })
    );
}

/// The folder that everything lies in is no folder of the site, so a site can have as many next to it as its limit says.
#[test]
fn the_folder_around_everything_does_not_count() {
    let around = archive(&[
        Entry::stored("garden/index.html", b"hi"),
        Entry::stored("garden/a/a.txt", b"x"),
        Entry::stored("garden/b/b.txt", b"x"),
    ]);
    let limits = Limits { folders: 2, ..WIDE };
    let document = checked(&around, limits).unwrap();
    assert_eq!(document.folder.as_deref(), Some("garden"));
    assert_eq!(
        document.usage,
        UsageDocument {
            bytes: 4,
            files: 3,
            folders: 2
        }
    );
    // Without it there is one too many, which is known at the end only.
    let flat = site([
        Entry::stored("a/a.txt", b"x"),
        Entry::stored("b/b.txt", b"x"),
        Entry::stored("c/c.txt", b"x"),
    ]);
    let (kind, entry, detail) = refused(&flat, limits);
    assert_eq!((&*kind, entry), ("limit-reached", None));
    assert!(detail.contains("2 directories"), "{detail}");
    // And one more is refused as it comes.
    let flat = site(["a", "b", "c", "d"].map(|name| Entry::stored(&format!("{name}/x.txt"), b"x")));
    let (kind, entry, _detail) = refused(&flat, limits);
    assert_eq!(
        (&*kind, entry.as_deref()),
        ("limit-reached", Some("d/x.txt"))
    );
}

#[test]
fn two_files_do_not_have_one_path() {
    let twice = site([Entry::stored("index.html", b"other")]);
    assert_eq!(
        refused(&twice, WIDE),
        (
            "archive-refused".to_owned(),
            Some("index.html".to_owned()),
            "\"index.html\": the archive has two files with this path".to_owned()
        )
    );
}

#[test]
fn names_that_collide_are_refused() {
    for (first, second) in [
        ("about.html", "About.html"),
        ("a/x.txt", "A/y.txt"),
        ("a", "a/b"),
        ("a/b", "a"),
    ] {
        let both = site([Entry::stored(first, b"1"), Entry::stored(second, b"2")]);
        let (kind, entry, detail) = refused(&both, WIDE);
        assert_eq!(
            (&*kind, entry.as_deref()),
            ("archive-refused", Some(second))
        );
        let start = format!("{second:?}: the name collides with ");
        assert!(detail.starts_with(&start), "{detail}");
    }
}

/// The size counts as it comes out, so a large file ends the reading before it is there.
#[test]
fn a_file_is_too_large_as_soon_as_it_is() {
    let content = vec![7; 200_000];
    let packed = archive(&[
        Entry::packed("index.html", b""),
        Entry::packed("large.bin", &content),
        Entry::stored("never/../read", b""),
    ]);
    for (bytes, whole) in [(200_000, true), (199_999, false), (1, false)] {
        let limits = Limits { bytes, ..WIDE };
        let mut trial = Trial::new(limits, &ArchiveSettings::default());
        let mut rest = &*packed;
        let mut out = 0;
        let fault = loop {
            match trial.read(&mut rest) {
                Ok(batch) => {
                    assert!(batch.more, "it ended without a fault");
                    out += batch
                        .pieces
                        .iter()
                        .map(|piece| match piece {
                            Piece::Data(data) => u64::try_from(data.len()).unwrap(),
                            Piece::File(_) | Piece::FileEnd => 0,
                        })
                        .sum::<u64>();
                    assert!(out <= bytes);
                }
                Err(fault) => break fault,
            }
        };
        assert_eq!(
            matches!(fault, Fault::Archive(_)),
            whole,
            "{bytes}: {fault:?}"
        );
        assert_eq!(trial.usage().files, 2);
    }
}

#[test]
fn a_site_has_only_so_many_files() {
    let two = site([Entry::stored("a.txt", b"")]);
    assert!(checked(&two, Limits { files: 2, ..WIDE }).is_ok());
    let (kind, entry, detail) = refused(&two, Limits { files: 1, ..WIDE });
    assert_eq!((&*kind, entry.as_deref()), ("limit-reached", Some("a.txt")));
    assert!(detail.contains("1 files"), "{detail}");
}

/// Directories and rubbish are entries too: twice what a site can have, and sixteen.
#[test]
fn an_archive_has_only_so_many_entries() {
    let limits = Limits {
        files: 1,
        folders: 1,
        ..WIDE
    };
    let with = |more: usize| {
        site((0..more).map(|number| Entry::stored(&format!("__MACOSX/{number}"), b"")))
    };
    assert_eq!(checked(&with(19), limits).unwrap().left_out.count, 19);
    let (kind, entry, _detail) = refused(&with(20), limits);
    assert_eq!((&*kind, entry), ("archive-refused", None));
}

/// 65 535 in the end means that the number is in a ZIP64 end. Without one, a program that looks for it could find another.
#[test]
fn as_many_entries_as_an_end_can_say_need_another_end() {
    let limits = Limits {
        files: 65_535,
        ..WIDE
    };
    let with =
        |entries: usize| site((1..entries).map(|number| Entry::stored(&format!("{number}"), b"")));
    assert_eq!(checked(&with(65_534), limits).unwrap().usage.files, 65_534);
    let (kind, entry, detail) = refused(&with(65_535), limits);
    assert_eq!((&*kind, entry), ("archive-refused", None));
    assert!(detail.contains("directory"), "{detail}");
}

/// What is left out has a limit too: as much as the site.
#[test]
fn rubbish_has_a_limit() {
    let with = |size: usize| site([Entry::stored(".DS_Store", &vec![1; size])]);
    let limits = Limits { bytes: 50, ..WIDE };
    assert!(checked(&with(50), limits).is_ok());
    assert_eq!(refused(&with(51), limits).0, "archive-refused");
}

#[test]
fn an_archive_without_a_page_is_refused() {
    let without = archive(&[Entry::stored("about.html", b"x")]);
    let (kind, entry, detail) = refused(&without, WIDE);
    assert_eq!((&*kind, entry), ("archive-refused", None));
    assert!(detail.contains("index.html"), "{detail}");
}

#[test]
fn a_part_of_an_archive_is_none() {
    let whole = site([Entry::stored("a.txt", b"abc")]);
    for length in [0, 1, whole.len() / 2, whole.len() - 1] {
        assert_eq!(refused(&whole[..length], WIDE).0, "archive-refused");
    }
}

/// A file on the host that cannot be read says so.
#[test]
fn a_broken_file_is_said() {
    struct Broken;
    impl Read for Broken {
        fn read(&mut self, _buffer: &mut [u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("the disk is broken"))
        }
    }
    let problem = check(&mut Broken, WIDE, &ArchiveSettings::default()).unwrap_err();
    assert_eq!(
        problem.body().detail.unwrap(),
        "the archive cannot be read: the disk is broken"
    );
}

/// A batch ends once so much has come out, and what is left of the input comes with the next.
#[test]
fn a_batch_has_a_size() {
    let content = vec![0; 1_000_000];
    let packed = site([Entry::packed("zero.bin", &content)]);
    let mut trial = Trial::new(WIDE, &ArchiveSettings::default());
    let mut rest = &*packed;
    let mut came = 0;
    let mut batches = 0;
    loop {
        let batch = trial.read(&mut rest).unwrap();
        let given: usize = batch
            .pieces
            .iter()
            .map(|piece| match piece {
                Piece::Data(data) => data.len(),
                Piece::File(_) | Piece::FileEnd => 0,
            })
            .sum();
        assert!(given < 2 * PIECE_BYTES, "{given}");
        assert!(!batch.more || given >= PIECE_BYTES, "{given}");
        came += given;
        batches += 1;
        if !batch.more {
            break;
        }
    }
    assert_eq!(came, content.len() + b"<p>hi</p>".len());
    assert!(batches > 10, "{batches}");
    assert!(trial.finish().is_ok());
}

#[test]
fn an_archive_has_a_size() {
    let limits = Limits {
        bytes: 1_000_000,
        ..WIDE
    };
    assert_eq!(most_bytes(&limits), 2_000_000 + 16_777_216);
    assert_eq!(most_bytes(&Limits::NONE), u64::MAX);
}

/// A client has a text of its own for each kind of fault, so the document says which one it is.
#[test]
fn a_refusal_says_what_kind_it_is() {
    let reason = |archive: &[u8], limits| checked(archive, limits).unwrap_err()["reason"].clone();
    let file = |name| Entry::stored(name, b"x");
    assert_eq!(reason(&site([file(".env")]), WIDE), "hidden-name");
    assert_eq!(reason(&site([file("a"), file("a")]), WIDE), "duplicate");
    assert_eq!(reason(&site([file("a"), file("A")]), WIDE), "duplicate");
    assert_eq!(reason(b"no archive at all", WIDE), "unreadable");
    assert_eq!(reason(&archive(&[file("a")]), WIDE), "no-index");
    // What does not fit is no fault of the archive.
    let small = Limits { files: 1, ..WIDE };
    assert_eq!(reason(&site([file("a")]), small), serde_json::Value::Null);
}

/// The ratio is that of the settings, and none of them lets a site have more than it can.
#[test]
fn the_ratio_is_a_setting() {
    let content = vec![0; 19_000_000];
    let packed = site([Entry::packed("zero.bin", &content)]);
    let of = |ratio| ArchiveSettings {
        ratio,
        ..ArchiveSettings::default()
    };
    let wide = Limits {
        bytes: 20_000_000,
        ..WIDE
    };
    for ratio in [20, 100] {
        let problem = checked_with(&packed, wide, &of(ratio)).unwrap_err();
        assert_eq!(problem["reason"], "ratio");
        let detail = problem["detail"].as_str().unwrap();
        let end = format!("after the first 16000000 bytes it can be {ratio} times its size");
        assert!(detail.ends_with(&end), "{detail}");
    }
    let document = checked_with(&packed, wide, &of(1000)).unwrap();
    assert_eq!(document.usage.bytes, 19_000_009);
    let problem = checked_with(&packed, WIDE, &of(1000)).unwrap_err();
    assert!(
        problem["type"].as_str().unwrap().ends_with("limit-reached"),
        "{problem}"
    );
    // What is left out is no way around it either.
    let rubbish = site([Entry::packed(".DS_Store", &content)]);
    let problem = checked_with(&rubbish, WIDE, &of(1000)).unwrap_err();
    assert_eq!(problem["reason"], "too-much");
}

/// Each entry counts with its name, also what is left out, each file and directory of the site once more, and each place that the reader
/// notes.
#[test]
fn the_memory_of_an_archive_is_reckoned() {
    let packed = archive(&[
        Entry::stored("index.html", b"<p>hi</p>"),
        Entry::stored("img/a.txt", &b"PK\x01\x02".repeat(5)),
        Entry::stored("img/.DS_Store", b"rubbish"),
    ]);
    let mut trial = Trial::new(WIDE, &ArchiveSettings::default());
    assert_eq!(trial.memory(), 0);
    let batch = trial.read(&mut &*packed).unwrap();
    assert!(!batch.more);
    let names = "index.html".len() + "img/a.txt".len() + "img/.DS_Store".len();
    // Five marks in the file, and one for each entry in the directory.
    assert_eq!(trial.memory(), 4 * names + 3 * 128 + 3 * 1_300 + 8 * 16);

    // The largest site that an admin can allow, as much left out and every mark there can be fit into what one account may keep. For the
    // others there is room for the worst archive of the default limits then.
    let most = |nodes: usize, name_bytes: usize, marks: usize| {
        4 * name_bytes + (2 * nodes + 16) * 128 + nodes * 1_300 + marks * 16
    };
    let largest = most(200_000, MAX_NAME_BYTES, MARKED_PLACES);
    assert!(largest <= ACCOUNT_ARCHIVE_MEMORY, "{largest}");
    let usual = most(10_000, MAX_NAME_BYTES, MARKED_PLACES);
    assert!(ACCOUNT_ARCHIVE_MEMORY + usual <= ARCHIVE_MEMORY, "{usual}");
}
