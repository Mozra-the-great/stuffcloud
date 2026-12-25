//! Property tests of the ZIP reader: whatever comes in whatever pieces, it says the same, and what it accepts is what the archive
//! has in it.

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "test code: a panic is a failed test, and the helpers outside #[test] functions are test code too"
)]

#[path = "crafted/mod.rs"]
#[expect(dead_code, reason = "the other test binary uses the rest of it")]
mod crafted;
#[path = "crafted/drive.rs"]
#[expect(dead_code, reason = "the other test binary uses the rest of it")]
mod drive;

use crafted::Entry;
use drive::{Unpacked, WIDE, blame, read_in};
use proptest::prelude::*;
use stuffcloud_core::path::SafeRelPath;
use stuffcloud_core::unzip::{FREE_BYTES, MAX_RATIO};
use stuffcloud_core::zip::{DosTime, EntryName, ZipWriter};

type Files = Vec<(String, Vec<u8>)>;

/// The size of the pieces that come in and go out.
fn pieces() -> impl Strategy<Value = (usize, usize)> {
    let size = || prop_oneof![1..4_usize, 1..200_usize, Just(65_536)];
    (size(), size())
}

fn content() -> impl Strategy<Value = Vec<u8>> {
    prop_oneof![
        prop::collection::vec(any::<u8>(), 0..300),
        // Something that packs well, with matches that reach far back.
        (prop::collection::vec(any::<u8>(), 1..40), 0..400_usize)
            .prop_map(|(piece, times)| piece.repeat(times)),
    ]
}

fn files() -> impl Strategy<Value = Files> {
    prop::collection::btree_map("f[a-zé日]{0,7}(/d[a-z]{0,7}){0,2}\\.x", content(), 1..6)
        .prop_map(|files| files.into_iter().collect())
}

/// An entry in one of the ways in which programs write it.
fn entry((name, content): &(String, Vec<u8>), way: u8) -> Entry {
    match way {
        0 => Entry::stored(name, content),
        1 => Entry::packed(name, content),
        2 => Entry::packed(name, content).later(),
        _ => Entry::packed(name, content).later_wide(),
    }
}

fn archive() -> impl Strategy<Value = (Files, Vec<u8>)> {
    files().prop_flat_map(|files| {
        let ways = prop::collection::vec(0..4_u8, files.len());
        ways.prop_map(move |ways| {
            let entries: Vec<Entry> = files
                .iter()
                .zip(ways)
                .map(|(file, way)| entry(file, way))
                .collect();
            (files.clone(), crafted::archive(&entries))
        })
    })
}

proptest! {
    #[test]
    fn what_goes_in_comes_out((files, archive) in archive(), pieces in pieces()) {
        let unpacked = read_in(&archive, pieces, WIDE).unwrap();
        prop_assert_eq!(unpacked.files, files);
    }

    /// The copy of an account is made by our own writer, and its owner may send it again.
    #[test]
    fn what_our_writer_writes_is_read(files in files(), pieces in pieces(), comment in "[ -~]{0,40}") {
        let mut writer = ZipWriter::new(DosTime::EARLIEST);
        let mut archive = Vec::new();
        for (name, content) in &files {
            let path = SafeRelPath::parse(name).unwrap();
            let (mut entry, header) = writer.begin(EntryName::from(path), 0);
            archive.extend(header);
            archive.extend(entry.content(content));
            archive.extend(entry.end().unwrap());
        }
        archive.extend(writer.finish(&comment));
        prop_assert_eq!(read_in(&archive, pieces, WIDE).unwrap().files, files);
    }

    /// One byte that is wrong is either noticed or says nothing about the files.
    #[test]
    fn a_wrong_byte_changes_no_file(
        (files, mut archive) in archive(),
        at in any::<prop::sample::Index>(),
        by in 1..=255_u8,
        pieces in pieces(),
    ) {
        let at = at.index(archive.len());
        archive[at] ^= by;
        let result = read_in(&archive, pieces, WIDE);
        prop_assert_eq!(blame(result.clone()), blame(read_in(&archive, (65_536, 65_536), WIDE)));
        if let Ok(unpacked) = result {
            prop_assert_eq!(unpacked.files, files);
        }
    }

    #[test]
    fn an_archive_that_was_cut_off_is_none((_files, archive) in archive(), at in any::<prop::sample::Index>()) {
        let cut = &archive[..at.index(archive.len())];
        prop_assert!(read_in(cut, (1_000, 1_000), WIDE).is_err());
    }

    /// Any bytes behind a mark: no panic, the same answer in all pieces, and no path that a site cannot have.
    #[test]
    fn anything_is_read_alike(
        marks in prop::collection::vec((0..6_usize, prop::collection::vec(any::<u8>(), 0..80)), 0..6),
        pieces in pieces(),
    ) {
        let kinds = [crafted::LOCAL, crafted::LINE, crafted::END, crafted::WIDE_END, crafted::DESCRIPTOR, 0];
        let mut input = Vec::new();
        for (kind, bytes) in marks {
            input.extend(kinds[kind].to_le_bytes());
            input.extend(bytes);
        }
        let result = read_in(&input, pieces, WIDE);
        prop_assert_eq!(blame(result.clone()), blame(read_in(&input, (65_536, 65_536), WIDE)));
        if let Ok(Unpacked { files, .. }) = result {
            let size: usize = files.iter().map(|(_name, content)| content.len()).sum();
            let most = FREE_BYTES + MAX_RATIO * u64::try_from(input.len()).unwrap();
            prop_assert!(u64::try_from(size).unwrap() <= most);
            for (name, _content) in files {
                let path = SafeRelPath::parse(&name).unwrap();
                prop_assert_eq!(path.as_str(), name);
            }
        }
    }
}
