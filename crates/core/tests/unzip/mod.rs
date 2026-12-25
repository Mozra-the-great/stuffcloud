//! A strict reader of the archives that `stuffcloud_core::zip` writes, shared with the tests of the app. It believes nothing: both
//! headers of an entry have to say the same, every byte of the archive belongs to something, and the checksums are computed bit by
//! bit. Python reads the same archives in `tests/serving`, so that the two sides do not share a mistake.

use std::collections::BTreeMap;

const WIDE: u64 = 0xFFFF_FFFF;

/// Reads from the front.
struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn take(&mut self, length: usize) -> Result<&'a [u8], String> {
        let (taken, rest) = self.0.split_at_checked(length).ok_or("it ends too early")?;
        self.0 = rest;
        Ok(taken)
    }

    fn number(&mut self, length: usize) -> Result<u64, String> {
        let bytes = self.take(length)?.iter().rev();
        Ok(bytes.fold(0, |number, &byte| (number << 8) | u64::from(byte)))
    }

    fn length(&mut self, bytes: usize) -> Result<usize, String> {
        index(self.number(bytes)?)
    }

    fn left(&self) -> u64 {
        count(self.0)
    }
}

fn index(number: u64) -> Result<usize, String> {
    usize::try_from(number).map_err(|error| error.to_string())
}

fn count(bytes: &[u8]) -> u64 {
    u64::try_from(bytes.len()).unwrap_or(u64::MAX)
}

/// The bytes from one place to another.
fn part(archive: &[u8], from: usize, to: usize) -> Result<Bytes<'_>, String> {
    let part = archive.get(from..to).ok_or("a place outside of it")?;
    Ok(Bytes(part))
}

fn expect(what: &str, found: u64, wanted: u64) -> Result<(), String> {
    if found == wanted {
        Ok(())
    } else {
        Err(format!("{what} is {found:#x} and not {wanted:#x}"))
    }
}

fn crc32(data: &[u8]) -> u64 {
    let crc = data.iter().fold(u32::MAX, |crc, &byte| {
        (0..8).fold(crc ^ u32::from(byte), |value, _bit| {
            (value >> 1) ^ if value & 1 == 1 { 0xEDB8_8320 } else { 0 }
        })
    });
    u64::from(!crc)
}

/// What an archive has in it.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Archive {
    /// The files by name.
    pub(crate) files: BTreeMap<String, Vec<u8>>,
    /// The names in the order of the archive.
    pub(crate) order: Vec<String>,
    /// The comment at the end.
    pub(crate) comment: String,
}

/// The numbers of the ZIP64 field that stand for the marked ones, in their order.
fn widened(extra: &[u8], marked: &mut [&mut u64]) -> Result<bool, String> {
    let mut extra = Bytes(extra);
    let wide = !extra.0.is_empty();
    if wide {
        expect("the kind of the field", extra.number(2)?, 1)?;
        let length = extra.number(2)?;
        expect("its length", extra.left(), length)?;
    }
    for number in marked {
        if **number == WIDE {
            **number = extra.number(8)?;
        }
    }
    if extra.0.is_empty() {
        Ok(wide)
    } else {
        Err("the field has more than it needs".to_owned())
    }
}

/// The content of the blocks of an entry, and how many bytes they took.
fn stored_blocks(data: &mut Bytes<'_>) -> Result<(Vec<u8>, u64), String> {
    let mut content = Vec::new();
    let before = data.left();
    loop {
        let last = data.number(1)?;
        let length = data.number(2)?;
        expect("the length again", data.number(2)?, length ^ 0xFFFF)?;
        content.extend_from_slice(data.take(index(length)?)?);
        match last {
            0 => {}
            1 => return Ok((content, before.saturating_sub(data.left()))),
            other => return Err(format!("a block of the kind {other}")),
        }
    }
}

/// Where the directory begins, how many entries it has, and the comment.
fn end(archive: &[u8]) -> Result<(usize, u64, String), String> {
    let mark = [0x50, 0x4b, 5, 6];
    let at = archive
        .windows(4)
        .rposition(|window| window == mark)
        .ok_or("it has no end")?;
    let mut end = part(archive, at.saturating_add(4), archive.len())?;
    expect("the disk", end.number(4)?, 0)?;
    let mut entries = end.number(2)?;
    expect("the entries of the disk", end.number(2)?, entries)?;
    let (mut size, mut start) = (end.number(4)?, end.number(4)?);
    let length = end.length(2)?;
    let comment = String::from_utf8(end.take(length)?.to_vec()).map_err(|e| e.to_string())?;
    if !end.0.is_empty() {
        return Err("something follows the end".to_owned());
    }
    let mut directory_ends = at;
    if entries == 0xFFFF || size == WIDE || start == WIDE {
        let place = at.checked_sub(20).ok_or("no locator")?;
        let mut locator = part(archive, place, at)?;
        expect("the locator", locator.number(4)?, 0x0706_4b50)?;
        expect("its disk", locator.number(4)?, 0)?;
        directory_ends = locator.length(8)?;
        expect("the disks", locator.number(4)?, 1)?;
        let mut wide = part(archive, directory_ends, place)?;
        expect("the wide end", wide.number(4)?, 0x0606_4b50)?;
        expect("its size", wide.number(8)?, 44)?;
        expect("the versions", wide.number(4)?, 0x002D_002D)?;
        expect("the disks", wide.number(8)?, 0)?;
        entries = wide.number(8)?;
        expect("the entries of the disk", wide.number(8)?, entries)?;
        size = wide.number(8)?;
        start = wide.number(8)?;
    }
    let directory = part(archive, index(start)?, directory_ends)?;
    expect("the size of the directory", directory.left(), size)?;
    Ok((index(start)?, entries, comment))
}

/// Reads an archive.
///
/// # Errors
///
/// What is wrong with it.
pub(crate) fn read(archive: &[u8]) -> Result<Archive, String> {
    let (start, entries, comment) = end(archive)?;
    let mut lines = part(archive, start, archive.len())?;
    let mut found = Archive {
        comment,
        ..Archive::default()
    };
    // Where the next entry has to begin.
    let mut next = 0;
    for _entry in 0..entries {
        expect("a line", lines.number(4)?, 0x0201_4b50)?;
        let made_by = lines.number(2)?;
        let version = lines.number(2)?;
        expect("who made it", made_by, version)?;
        let kind = lines.take(8)?;
        expect("the flags", Bytes(kind).number(2)?, 0x0808)?;
        expect("the method", part(kind, 2, 4)?.number(2)?, 8)?;
        let crc = lines.number(4)?;
        let (mut packed, mut size) = (lines.number(4)?, lines.number(4)?);
        let large = size == WIDE;
        let (name, extra) = (lines.length(2)?, lines.length(2)?);
        expect("the attributes", lines.number(8)?, 0)?;
        expect("the attributes", lines.number(2)?, 0)?;
        let mut offset = lines.number(4)?;
        let name = lines.take(name)?;
        let extra = lines.take(extra)?;
        let wide = widened(extra, &mut [&mut size, &mut packed, &mut offset])?;
        expect("the version", version, if wide { 45 } else { 20 })?;
        expect("where it begins", offset, next)?;

        let mut entry = part(archive, index(offset)?, start)?;
        let before = entry.left();
        expect("the header", entry.number(4)?, 0x0403_4b50)?;
        expect("its version", entry.number(2)?, if large { 45 } else { 20 })?;
        if entry.take(8)? != kind {
            return Err("the headers differ".to_owned());
        }
        expect("the early checksum", entry.number(4)?, 0)?;
        let later = if large { WIDE } else { 0 };
        expect("the early size", entry.number(4)?, later)?;
        expect("the early size", entry.number(4)?, later)?;
        let (length, extra) = (entry.length(2)?, entry.length(2)?);
        if entry.take(length)? != name {
            return Err("the names differ".to_owned());
        }
        let extra = entry.take(extra)?;
        let (mut one, mut two) = (later, later);
        expect(
            "a wide header",
            u64::from(widened(extra, &mut [&mut one, &mut two])?),
            u64::from(large),
        )?;
        let (content, took) = stored_blocks(&mut entry)?;
        expect("the packed size", took, packed)?;
        expect("the size", count(&content), size)?;
        expect("the checksum", crc32(&content), crc)?;
        expect("the descriptor", entry.number(4)?, 0x0807_4b50)?;
        expect("its checksum", entry.number(4)?, crc)?;
        let wide = if large { 8 } else { 4 };
        expect("its packed size", entry.number(wide)?, packed)?;
        expect("its size", entry.number(wide)?, size)?;
        next = offset.saturating_add(before).saturating_sub(entry.left());

        let name = String::from_utf8(name.to_vec()).map_err(|error| error.to_string())?;
        found.order.push(name.clone());
        if found.files.insert(name, content).is_some() {
            return Err("a name comes twice".to_owned());
        }
    }
    if index(next)? != start {
        return Err("something is before the directory".to_owned());
    }
    Ok(found)
}
