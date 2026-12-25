//! Property tests of the ZIP writer: whatever files it is given in whatever pieces, a strict reader gets them back, and an archive
//! that was cut off anywhere is none.

mod unzip;

use std::error::Error;

use proptest::prelude::*;
use stuffcloud_core::path::SafeRelPath;
use stuffcloud_core::zip::{DosTime, EntryName, ZipWriter};

type Files = Vec<(String, Vec<Vec<u8>>)>;

fn files() -> impl Strategy<Value = Files> {
    let pieces = prop::collection::vec(prop::collection::vec(any::<u8>(), 0..80), 0..4);
    prop::collection::btree_map("f[a-zé日]{0,7}(/d[a-z]{0,7}){0,2}\\.x", pieces, 0..6)
        .prop_map(|files| files.into_iter().collect())
}

fn archive(files: &Files, comment: &str) -> Result<Vec<u8>, Box<dyn Error>> {
    let mut writer = ZipWriter::new(DosTime::new((2026, 12, 24), (18, 30, 5)));
    let mut out = Vec::new();
    for (name, pieces) in files {
        let size = u64::try_from(pieces.concat().len())?;
        let path = SafeRelPath::parse(name)?;
        let (mut entry, header) = writer.begin(EntryName::from(path), size);
        out.extend(header);
        for piece in pieces {
            out.extend(entry.content(piece));
        }
        out.extend(entry.end()?);
    }
    out.extend(writer.finish(comment));
    Ok(out)
}

proptest! {
    #[test]
    fn what_goes_in_comes_out(files in files(), comment in "[ -~]{0,40}") {
        let read = unzip::read(&archive(&files, &comment).unwrap()).unwrap();
        prop_assert_eq!(read.comment, comment);
        let names: Vec<String> = files.iter().map(|(name, _pieces)| name.clone()).collect();
        prop_assert_eq!(&read.order, &names);
        for (name, pieces) in &files {
            prop_assert_eq!(&read.files[name], &pieces.concat());
        }
    }

    #[test]
    fn an_archive_that_was_cut_off_is_none(files in files(), at in any::<prop::sample::Index>()) {
        let whole = archive(&files, "").unwrap();
        let cut = &whole[..at.index(whole.len())];
        prop_assert!(unzip::read(cut).is_err());
    }
}
