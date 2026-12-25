//! Writing a ZIP archive while it is sent (#49, ADR 0058): what the copy of an account is made of.
//!
//! [`ZipWriter`] holds no content: it is told what comes and says which bytes to send for it. Nothing is compressed.
//!
//! - **An archive that breaks off lacks its end.** The directory of a ZIP is there. Most programs refuse such a file, but it is no proof:
//!   nothing is compressed, so a program that searches for a directory can find the one of a ZIP file among the content.
//!   Whoever receives an archive has to know whether the transfer ended well.
//! - **Checksum and size follow the content** (the "data descriptor" of the format), because they are known only then. So that a
//!   program which reads the archive from its start finds the end of a file all the same, the content is written as
//!   DEFLATE (RFC 1951) in blocks that are only stored: five bytes for each [`BLOCK_BYTES`]. Entries of the method "stored" have no
//!   such end, and many programs refuse them.
//! - **Names** are made of checked paths ([`EntryName`]), so no entry can leave the folder it is unpacked into, and none is a
//!   name that Windows does not take.
//! - From 4 GiB or 65 535 files on it uses ZIP64, and only then.
//!
//! The reader for the archives that people send is [`crate::unzip`]. The tests have a stricter one of their own (`tests/unzip/`).

use std::fmt;
use std::sync::LazyLock;

use crate::path::SafeRelPath;

/// The most content of one block.
pub const BLOCK_BYTES: usize = 65_535;

/// An entry of this size or more gets sizes of eight bytes. Lower than what four bytes can say, because the blocks add a little.
const LARGE: u64 = 0xF000_0000;

/// "Look into the ZIP64 field", for a number of four and of two bytes.
const ELSEWHERE: u32 = u32::MAX;
const ELSEWHERE_SHORT: u16 = u16::MAX;

/// The checksum and the sizes come after the content (bit 3), and the name is UTF-8 (bit 11).
const FLAGS: u16 = 0x0808;
const DEFLATE: u16 = 8;
/// What a reader has to know: DEFLATE, or ZIP64.
const VERSION: u16 = 20;
const VERSION_ZIP64: u16 = 45;

/// The fixed part of a line of the directory, and the most its ZIP64 field takes.
const LINE_BYTES: usize = 46 + 28;

/// The checksum of ZIP: CRC-32 as in IEEE 802.3.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Crc32(u32);

/// What each byte does to the checksum.
static CRC_TABLE: LazyLock<[u32; 256]> = LazyLock::new(|| {
    std::array::from_fn(|index| {
        let byte = u32::try_from(index).unwrap_or_default();
        (0..8).fold(byte, |value, _bit| {
            let carry = if value & 1 == 1 { 0xEDB8_8320 } else { 0 };
            (value >> 1) ^ carry
        })
    })
});

impl Crc32 {
    pub(crate) const fn new() -> Self {
        Self(u32::MAX)
    }

    pub(crate) fn add(&mut self, data: &[u8]) {
        let table = &*CRC_TABLE;
        for byte in data {
            let [low, ..] = self.0.to_le_bytes();
            let step = table
                .get(usize::from(low ^ byte))
                .copied()
                .unwrap_or_default();
            self.0 = (self.0 >> 8) ^ step;
        }
    }

    pub(crate) const fn value(self) -> u32 {
        !self.0
    }
}

/// The name of an entry: a relative path that is safe wherever it is unpacked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntryName(String);

impl EntryName {
    /// The file `path` in `folder`.
    #[must_use]
    pub fn in_folder(folder: &SafeRelPath, path: &SafeRelPath) -> Self {
        Self(format!("{folder}/{path}"))
    }

    /// The name as text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Two checked paths at most, so this is far below what the field can say.
    fn length(&self) -> u16 {
        u16::try_from(self.0.len()).unwrap_or(u16::MAX)
    }
}

impl From<SafeRelPath> for EntryName {
    fn from(path: SafeRelPath) -> Self {
        Self(path.as_str().to_owned())
    }
}

/// The date and the time of every entry, as MS-DOS wrote them: in steps of two seconds, without a time zone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DosTime {
    date: u16,
    time: u16,
}

impl DosTime {
    /// The first moment there is, 1980-01-01 00:00.
    pub const EARLIEST: Self = Self {
        date: 0x0021,
        time: 0,
    };

    /// A moment of the calendar; what cannot be written becomes [`DosTime::EARLIEST`].
    #[must_use]
    pub fn new((year, month, day): (i32, u8, u8), (hour, minute, second): (u8, u8, u8)) -> Self {
        let years = year
            .checked_sub(1980)
            .and_then(|years| u16::try_from(years).ok())
            .filter(|years| *years < 128);
        let Some(years) = years else {
            return Self::EARLIEST;
        };
        let valid = (1..=12).contains(&month)
            && (1..=31).contains(&day)
            && hour < 24
            && minute < 60
            && second < 60;
        if !valid {
            return Self::EARLIEST;
        }
        Self {
            date: (years << 9) | (u16::from(month) << 5) | u16::from(day),
            time: (u16::from(hour) << 11) | (u16::from(minute) << 5) | u16::from(second >> 1),
        }
    }
}

/// An entry became larger than it was announced, and its header cannot say so any more.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TooLarge;

impl fmt::Display for TooLarge {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("an entry of the archive is larger than was announced")
    }
}

impl std::error::Error for TooLarge {}

/// An archive that is being written.
#[derive(Debug)]
pub struct ZipWriter {
    at: DosTime,
    /// The bytes given out so far.
    written: u64,
    entries: u64,
    directory: Vec<u8>,
}

/// An entry of it whose content is being written.
#[derive(Debug)]
pub struct Entry<'a> {
    archive: &'a mut ZipWriter,
    name: EntryName,
    offset: u64,
    large: bool,
    crc: Crc32,
    size: u64,
    packed: u64,
}

/// A number as four bytes, or the mark that it is elsewhere.
fn short(number: u64) -> u32 {
    u32::try_from(number).unwrap_or(ELSEWHERE)
}

fn count(bytes: usize) -> u64 {
    u64::try_from(bytes).unwrap_or(u64::MAX)
}

impl ZipWriter {
    /// An empty archive whose entries are of the time `at`.
    #[must_use]
    pub const fn new(at: DosTime) -> Self {
        Self {
            at,
            written: 0,
            entries: 0,
            directory: Vec::new(),
        }
    }

    /// The most bytes an entry with a name of this length takes in the directory, which is in memory until the end.
    #[must_use]
    pub const fn line_bytes(name: usize) -> usize {
        LINE_BYTES.saturating_add(name)
    }

    /// How much memory the directory takes so far, with the room that [`ZipWriter::reserve`] made.
    #[must_use]
    pub const fn directory_bytes(&self) -> usize {
        self.directory.capacity()
    }

    /// How much memory it takes once there is room for `lines` more bytes ([`ZipWriter::line_bytes`] of each entry).
    #[must_use]
    pub fn directory_bytes_with(&self, lines: usize) -> usize {
        let needed = self.directory.len().saturating_add(lines);
        needed.max(self.directory.capacity())
    }

    /// Makes that room, and no more: a directory that grows line by line can take twice the memory it needs.
    pub fn reserve(&mut self, lines: usize) {
        self.directory.reserve_exact(lines);
    }

    /// Begins an entry of about `size` bytes: one that is announced with less than 4 GiB cannot have more. Send the bytes, then those of [`Entry::content`] and [`Entry::end`].
    pub fn begin(&mut self, name: EntryName, size: u64) -> (Entry<'_>, Vec<u8>) {
        let large = size >= LARGE;
        let mut out = Vec::with_capacity(64_usize.saturating_add(name.0.len()));
        out.extend(0x0403_4b50_u32.to_le_bytes());
        out.extend(version(large).to_le_bytes());
        self.kind(&mut out);
        // The checksum and the sizes follow the content.
        out.extend(0_u32.to_le_bytes());
        let later = if large { ELSEWHERE } else { 0 };
        out.extend(later.to_le_bytes());
        out.extend(later.to_le_bytes());
        out.extend(name.length().to_le_bytes());
        let extra = if large {
            wide_field(&[0, 0])
        } else {
            Vec::new()
        };
        out.extend(length_of(&extra).to_le_bytes());
        out.extend(name.0.as_bytes());
        out.extend(extra);
        let offset = self.written;
        self.wrote(&out);
        let entry = Entry {
            archive: self,
            name,
            offset,
            large,
            crc: Crc32::new(),
            size: 0,
            packed: 0,
        };
        (entry, out)
    }

    /// Flags, method and time, the same in both headers of an entry.
    fn kind(&self, out: &mut Vec<u8>) {
        for number in [FLAGS, DEFLATE, self.at.time, self.at.date] {
            out.extend(number.to_le_bytes());
        }
    }

    fn wrote(&mut self, bytes: &[u8]) {
        self.written = self.written.saturating_add(count(bytes.len()));
    }

    /// The end of the archive, with a comment that programs show; one that is longer than the field is cut.
    #[must_use]
    pub fn finish(self, comment: &str) -> Vec<u8> {
        let Self {
            written: start,
            entries,
            directory: mut out,
            ..
        } = self;
        // What follows is at most this long. Growing by itself, the directory could double.
        out.reserve_exact(98_usize.saturating_add(comment.len()));
        let size = count(out.len());
        let few = u16::try_from(entries)
            .ok()
            .filter(|few| *few != ELSEWHERE_SHORT);
        if few.is_none() || short(size) == ELSEWHERE || short(start) == ELSEWHERE {
            let end = start.saturating_add(size);
            out.extend(0x0606_4b50_u32.to_le_bytes());
            out.extend(44_u64.to_le_bytes());
            out.extend(VERSION_ZIP64.to_le_bytes());
            out.extend(VERSION_ZIP64.to_le_bytes());
            out.extend([0; 8]);
            for number in [entries, entries, size, start] {
                out.extend(number.to_le_bytes());
            }
            out.extend(0x0706_4b50_u32.to_le_bytes());
            out.extend(0_u32.to_le_bytes());
            out.extend(end.to_le_bytes());
            out.extend(1_u32.to_le_bytes());
        }
        out.extend(0x0605_4b50_u32.to_le_bytes());
        out.extend([0; 4]);
        let few = few.unwrap_or(ELSEWHERE_SHORT).to_le_bytes();
        out.extend(few);
        out.extend(few);
        out.extend(short(size).to_le_bytes());
        out.extend(short(start).to_le_bytes());
        let comment = comment
            .get(..comment.floor_char_boundary(usize::from(u16::MAX)))
            .unwrap_or_default();
        out.extend(length_of(comment.as_bytes()).to_le_bytes());
        out.extend(comment.as_bytes());
        out
    }
}

const fn version(large: bool) -> u16 {
    if large { VERSION_ZIP64 } else { VERSION }
}

/// The length of something that fits into its field.
fn length_of(bytes: &[u8]) -> u16 {
    u16::try_from(bytes.len()).unwrap_or(u16::MAX)
}

/// The ZIP64 field with these numbers.
fn wide_field(numbers: &[u64]) -> Vec<u8> {
    let content: Vec<u8> = numbers
        .iter()
        .flat_map(|number| number.to_le_bytes())
        .collect();
    let mut field = 0x0001_u16.to_le_bytes().to_vec();
    field.extend(length_of(&content).to_le_bytes());
    field.extend(content);
    field
}

impl Entry<'_> {
    /// The bytes to send for the next piece of the content.
    pub fn content(&mut self, data: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(data.len().saturating_add(5));
        for block in data.chunks(BLOCK_BYTES) {
            let length = length_of(block);
            // Not the last block, stored.
            out.push(0);
            out.extend(length.to_le_bytes());
            out.extend((!length).to_le_bytes());
            out.extend(block);
        }
        self.crc.add(data);
        self.size = self.size.saturating_add(count(data.len()));
        self.packed = self.packed.saturating_add(count(out.len()));
        out
    }

    /// Ends the entry: the bytes to send after its content.
    ///
    /// # Errors
    ///
    /// [`TooLarge`]: the archive cannot go on.
    pub fn end(self) -> Result<Vec<u8>, TooLarge> {
        let Self {
            archive,
            name,
            offset,
            large,
            crc,
            size,
            packed,
        } = self;
        // The last block, with nothing in it.
        let mut out = vec![1, 0, 0, 0xFF, 0xFF];
        let packed = packed.saturating_add(count(out.len()));
        out.extend(0x0807_4b50_u32.to_le_bytes());
        out.extend(crc.value().to_le_bytes());
        if large {
            out.extend(packed.to_le_bytes());
            out.extend(size.to_le_bytes());
        } else {
            // `packed` is the larger one.
            let small = u32::try_from(packed).ok().filter(|n| *n != ELSEWHERE);
            out.extend(small.ok_or(TooLarge)?.to_le_bytes());
            out.extend(short(size).to_le_bytes());
        }
        archive.written = archive.written.saturating_add(packed);
        archive.wrote(out.get(5..).unwrap_or_default());

        let far = short(offset) == ELSEWHERE;
        let mut wide = Vec::new();
        if large {
            wide.extend([size, packed]);
        }
        if far {
            wide.push(offset);
        }
        let extra = if wide.is_empty() {
            Vec::new()
        } else {
            wide_field(&wide)
        };
        let (short_packed, short_size) = if large {
            (ELSEWHERE, ELSEWHERE)
        } else {
            (short(packed), short(size))
        };
        let mut line = Vec::with_capacity(ZipWriter::line_bytes(name.0.len()));
        line.extend(0x0201_4b50_u32.to_le_bytes());
        let version = version(large || far).to_le_bytes();
        line.extend(version);
        line.extend(version);
        archive.kind(&mut line);
        for number in [crc.value(), short_packed, short_size] {
            line.extend(number.to_le_bytes());
        }
        line.extend(name.length().to_le_bytes());
        line.extend(length_of(&extra).to_le_bytes());
        // No comment, the first disk, no attributes.
        line.extend([0; 10]);
        line.extend(short(offset).to_le_bytes());
        line.extend(name.0.as_bytes());
        line.extend(extra);
        archive.directory.extend(line);
        archive.entries = archive.entries.saturating_add(1);
        Ok(out)
    }
}

#[cfg(test)]
#[path = "zip_tests.rs"]
mod tests;
