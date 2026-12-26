//! Reads an archive with `stuffcloud_core::unzip` as `app` does, in pieces of any size.

use stuffcloud_core::hosting::SiteClass;
use stuffcloud_core::unzip::{
    Event, FREE_BLOCKS, FREE_BYTES, LeftOut, MAX_NAME_BYTES, Refused, ZipLimits, ZipReader,
};

/// Limits that no small archive reaches.
pub(crate) const WIDE: ZipLimits = ZipLimits {
    entries: 1_000,
    left_out_bytes: 1_000_000,
    free_bytes: FREE_BYTES,
    ratio: 100,
    free_blocks: FREE_BLOCKS,
    name_bytes: MAX_NAME_BYTES,
    class: SiteClass::Account,
};

/// What came out of an archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Unpacked {
    /// The files in their order.
    pub(crate) files: Vec<(String, Vec<u8>)>,
    pub(crate) left_out: LeftOut,
    /// [`ZipReader::site_folder`]; `Err`: there is no page.
    pub(crate) folder: Result<Option<String>, Refused>,
}

/// So many steps in a row may take nothing and tell nothing: only what is left out comes out like that, a million bytes at most ([`WIDE`]).
const MOST_SILENT: u32 = 1_100_000;

/// Gives the reader all of `input`, and `each` whatever comes of it, with what is in `out` then. Every test that reads an archive to its end does it
/// with this one: a reader that makes a mistake is not to be asked for ever, so it fails when the reader stops in front of bytes, or stays where it is.
pub(crate) fn feed(
    reader: &mut ZipReader,
    input: &[u8],
    out: &mut [u8],
    mut each: impl FnMut(Event, &[u8]),
) -> Result<(), Refused> {
    let mut rest = input;
    let mut silent = 0;
    loop {
        let step = reader.step(rest, out)?;
        rest = &rest[step.taken..];
        if step.taken > 0 || step.event != Event::Between {
            silent = 0;
        }
        silent += 1;
        assert!(silent < MOST_SILENT, "it stays where it is");
        let stops = matches!(step.event, Event::Hungry | Event::End);
        each(step.event, out);
        if stops {
            assert!(rest.is_empty(), "it stops and leaves something");
            return Ok(());
        }
    }
}

/// Gives the reader `input` bytes at a time and room for `output` bytes.
pub(crate) fn read_in(
    archive: &[u8],
    (input, output): (usize, usize),
    limits: ZipLimits,
) -> Result<Unpacked, Refused> {
    let mut reader = ZipReader::new(limits);
    let mut out = vec![0; output];
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    let mut open = false;
    for piece in archive.chunks(input) {
        feed(&mut reader, piece, &mut out, |event, out| match event {
            Event::Between | Event::Hungry => {}
            Event::File(path) => {
                assert!(!open);
                open = true;
                files.push((path.as_str().to_owned(), Vec::new()));
            }
            Event::Data(given) => {
                assert!(open && given > 0);
                files.last_mut().unwrap().1.extend(&out[..given]);
            }
            Event::FileEnd => {
                assert!(open);
                open = false;
            }
            Event::End => assert!(!open),
        })?;
    }
    reader.finish()?;
    let folder = reader.site_folder().map(|folder| folder.map(str::to_owned));
    Ok(Unpacked {
        files,
        left_out: reader.left_out().clone(),
        folder,
    })
}

/// The same in pieces of the size that `app` uses.
pub(crate) fn read(archive: &[u8]) -> Result<Unpacked, Refused> {
    read_in(archive, (65_536, 65_536), WIDE)
}

/// What does not depend on the size of the pieces: what came out, or which entry is at fault. An entry with two faults has them found in
/// another order when more of it comes at once.
pub(crate) fn blame(result: Result<Unpacked, Refused>) -> Result<Unpacked, Option<String>> {
    result.map_err(|refused| refused.entry)
}
