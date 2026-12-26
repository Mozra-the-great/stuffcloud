//! Reading a ZIP archive while it arrives (#52, ADR 0065): the files of a new version of a site, from somebody nobody trusts.
//!
//! [`ZipReader`] gets the archive piece by piece from its first byte on and gives out the files the same way. It keeps no
//! content, only a line for each entry, and touches nothing itself: whoever calls it stores the files, and throws all of them away
//! when it refuses the archive, however late.
//!
//! - **There is one way to read an archive.** Its entries lie one after the other from the first byte on, the directory at the end
//!   has the same entries in the same order with the same numbers, and nothing is before, between or after them. So entries
//!   cannot overlap, and no second directory can say something else than the first. No other end is in it that a program could
//!   begin at which looks for the end first, wherever that would be (`unzip/marks.rs`), so that shows what is unpacked here.
//! - **Nothing that the archive says about itself is believed.** Sizes and checksums are those of the content as it was
//!   unpacked. A number that says something else refuses the archive.
//! - **Every name is a [`SafeRelPath`]**, those of directories and of what is left out too. An entry that is no plain file or
//!   directory is refused. ZIP says that only in the directory at the end, so that comes last.
//! - **Work is bounded while it is done**: the number of entries, the length of all names, and how much may come out of how
//!   much ([`ZipLimits::ratio`]), and the blocks that content is packed in, which cost time even when they are empty ([`BYTES_PER_BLOCK`]). How much a site may have is for the store to say, with every piece.
//! - An archive in the archive is a file like any other. Nobody looks into it.

use std::fmt;

use serde::Serialize;

use crate::content_type::{ContentRule, Delivery};
use crate::hosting::SiteClass;
use crate::path::{MAX_PATH_BYTES, PathError, SafeRelPath};
use crate::zip::Crc32;

mod inflater;
mod marks;

use inflater::{At, Damaged, Inflater};
use marks::Marks;

/// The page that every site has.
pub const INDEX: &str = "index.html";

/// This much may come out of any archive of an upload ([`ZipLimits::free_bytes`]).
pub const FREE_BYTES: u64 = 16_000_000;

/// So many blocks of DEFLATE behind which another follows are free in any archive of an upload ([`ZipLimits::free_blocks`]).
pub const FREE_BLOCKS: u64 = 65_536;

/// Beyond [`ZipLimits::free_blocks`], so many bytes have to come out for each block. A block sets up codes of its own, which takes about as long as some hundred
/// bytes of text, and it can be empty. Programs that pack make a block of some thousand bytes, or two of them whenever somebody flushes.
pub const BYTES_PER_BLOCK: u64 = 64;

/// The places in an archive that are remembered to know where another program would begin, eight bytes each. Its own directory has one for
/// each entry, and so has every archive in it that is not packed again.
pub const MARKED_PLACES: usize = 1_048_576;

/// The most that the names of all entries of an upload take together ([`ZipLimits::name_bytes`]). They are in memory until the directory was compared with them.
pub const MAX_NAME_BYTES: usize = 16 * 1024 * 1024;

/// How many of the names that were left out are told.
pub const MAX_LEFT_OUT_NAMES: usize = 20;

/// The longest name in an error, in bytes.
const MAX_SHOWN_BYTES: usize = 200;

const LOCAL: u32 = 0x0403_4b50;
const DESCRIPTOR: u32 = 0x0807_4b50;
const LINE: u32 = 0x0201_4b50;
const WIDE_END: u32 = 0x0606_4b50;
const LOCATOR: u32 = 0x0706_4b50;
const END: u32 = 0x0605_4b50;

/// "Look into the ZIP64 field."
const ELSEWHERE: u32 = u32::MAX;
const ELSEWHERE_SHORT: u16 = u16::MAX;

/// The fixed parts of the records.
const LOCAL_BYTES: usize = 30;
const LINE_BYTES: usize = 46;
/// The ZIP64 end with its locator, which always follows it.
const WIDE_END_BYTES: usize = 56 + 20;
/// Where in it the locator is.
const WIDE_END_ALONE: u64 = 56;
const END_BYTES: usize = 22;

/// Encrypted (bit 0), strongly encrypted (bit 6), with a hidden directory (bit 13).
const ENCRYPTED: u16 = 0x2041;
/// The checksum and the sizes come after the content.
const LATER: u16 = 0x0008;
/// A patch for a file that somebody else has.
const PATCH: u16 = 0x0020;

/// "It is a directory", in the attributes of MS-DOS. Programs on other systems write it too.
const DOS_DIRECTORY: u8 = 0x10;

const STORED: u16 = 0;
const DEFLATE: u16 = 8;
const AES: u16 = 99;

/// Extra fields that say what an entry is.
const FIELD_ZIP64: u16 = 0x0001;
const FIELD_UNIX: u16 = 0x000D;
const FIELD_ASI: u16 = 0x756E;
const FIELD_NAME: u16 = 0x7075;

/// Why an archive is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Reason {
    /// It does not begin with an entry, or something is where a record has to be.
    NoRecord,
    /// A record of the format contradicts itself.
    Malformed,
    /// It ends before its end.
    Truncated,
    /// Something follows its end.
    AfterTheEnd,
    /// The directory at the end does not have the entries that are there.
    Directory,
    /// The mark of an end is where none was read: a program that looks for the end first could find another archive.
    SecondEnd,
    /// The name is not UTF-8.
    NotUtf8,
    /// A site cannot have such a path.
    Path(PathError),
    /// A field of the entry gives it another name.
    SecondName,
    /// It is a link.
    Link,
    /// It is a device, a pipe or a socket.
    Special,
    /// It is a directory by its mode or its attributes and a file by its name.
    FileOrDirectory,
    /// A directory has content.
    DirectoryWithContent,
    /// It is encrypted.
    Encrypted,
    /// It is packed with a method other than DEFLATE.
    Method(u16),
    /// It is a patch.
    Patch,
    /// It is stored unpacked and does not say where it ends.
    NoSize,
    /// The packed content is damaged.
    Content,
    /// The content does not have the size that the archive says.
    Size,
    /// The content does not have the checksum that the archive says.
    Checksum,
    /// No site can have a file of this type.
    Type,
    /// There are more entries than a site can have files and directories.
    Entries,
    /// The names of all entries are too long together.
    Names,
    /// Far more comes out than went in: more than the first number, and than so many times the archive as the second says.
    Ratio(u64, u64),
    /// The content is packed in far more blocks than it needs, which only costs time: more than this, and than [`BYTES_PER_BLOCK`] allows.
    Blocks(u64),
    /// What is left out is larger than a site can be.
    LeftOut,
    /// There is no page to begin with.
    NoIndex,
}

impl fmt::Display for Reason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NoRecord => "this is no ZIP archive, or something lies before or between its entries",
            Self::Malformed => "a record of the archive is damaged",
            Self::Truncated => "the archive ends too early",
            Self::AfterTheEnd => "something follows the end of the archive",
            Self::Directory => "the directory at the end of the archive says something else than its entries",
            Self::SecondEnd => "it has the mark of a second end in it, so another program could find other files than these. An archive in it that is not compressed can be the reason: pack that one with compression",
            Self::NotUtf8 => "the name is not UTF-8",
            Self::Path(error) => return error.fmt(f),
            Self::SecondName => "the entry has two different names",
            Self::Link => "it is a link",
            Self::Special => "it is a device, a pipe or a socket",
            Self::FileOrDirectory => "it is a directory by its mode or its attributes and a file by its name",
            Self::DirectoryWithContent => "it is a directory and has content",
            Self::Encrypted => "it is encrypted",
            Self::Method(method) => {
                return write!(f, "it is packed with the method {method}; only 0 (stored) and 8 (DEFLATE) are read");
            }
            Self::Patch => "it is a patch for another file",
            Self::NoSize => "it is stored without its size, so nobody knows where it ends",
            Self::Content => "its packed content is damaged",
            Self::Size => "it does not have the size that the archive says",
            Self::Checksum => "it does not have the checksum that the archive says",
            Self::Type => "no site can have a file of this type (docs/security/hosting.md, section 7)",
            Self::Entries => "the archive has more entries than a site can have files and directories",
            Self::Names => "the names of all entries are too long together",
            Self::Ratio(free, ratio) => return write!(f, "far more comes out of the archive than went in: after the first {free} bytes it can be {ratio} times its size"),
            Self::Blocks(free) => return write!(f, "the content of the archive is packed in too many blocks: after the first {free} each has to have {BYTES_PER_BLOCK} bytes on average"),
            Self::LeftOut => "the files that are left out are larger than a site can be",
            Self::NoIndex => "there is no index.html at the top of the archive, nor in a folder that everything else lies in",
        })
    }
}

/// What is wrong with an archive, in as many kinds as there are things to do about it: a client has a text for each, in the
/// language of the person who sent it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "kebab-case")]
pub enum ArchiveFault {
    /// It is no ZIP archive, it is damaged, or it has something that this server does not read.
    Unreadable,
    /// Another program could find other files in it: an archive in it that is not compressed can be the reason.
    Ambiguous,
    /// It is encrypted.
    Encrypted,
    /// An entry is a link, a device, a pipe or a socket.
    Link,
    /// A name begins with a dot, and is none of those that are left out.
    HiddenName,
    /// No site can have a file with such a path.
    Name,
    /// Two paths are the same, also where upper and lower case are.
    Duplicate,
    /// No site can have a file of this type.
    Type,
    /// It has more entries, or more comes out of it, than there may be.
    TooMuch,
    /// Too many times its own size comes out of it. How many times it may be is a setting of the admin.
    Ratio,
    /// There is no `index.html` at the top, nor in the one folder that everything lies in.
    NoIndex,
}

impl Reason {
    /// The kind it is of.
    #[must_use]
    pub const fn fault(self) -> ArchiveFault {
        match self {
            Self::NoRecord
            | Self::Malformed
            | Self::Truncated
            | Self::AfterTheEnd
            | Self::Directory
            | Self::SecondName
            | Self::FileOrDirectory
            | Self::DirectoryWithContent
            | Self::Method(_)
            | Self::Patch
            | Self::NoSize
            | Self::Content
            | Self::Size
            | Self::Checksum => ArchiveFault::Unreadable,
            Self::SecondEnd => ArchiveFault::Ambiguous,
            Self::Encrypted => ArchiveFault::Encrypted,
            Self::Link | Self::Special => ArchiveFault::Link,
            Self::Path(PathError::HiddenComponent) => ArchiveFault::HiddenName,
            Self::Path(_) | Self::NotUtf8 => ArchiveFault::Name,
            Self::Type => ArchiveFault::Type,
            Self::Entries | Self::Names | Self::Blocks(_) | Self::LeftOut => ArchiveFault::TooMuch,
            Self::Ratio(..) => ArchiveFault::Ratio,
            Self::NoIndex => ArchiveFault::NoIndex,
        }
    }
}

/// An archive that was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused {
    /// The entry that is at fault, as text and cut when it is long; `None`: it is none of them, or nobody knows which.
    pub entry: Option<String>,
    /// Why.
    pub reason: Reason,
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.entry {
            Some(entry) => write!(f, "{entry:?}: {}", self.reason),
            None => self.reason.fmt(f),
        }
    }
}

impl std::error::Error for Refused {}

impl From<Reason> for Refused {
    fn from(reason: Reason) -> Self {
        Self {
            entry: None,
            reason,
        }
    }
}

/// What an archive may have. How much its files may take is for the store to say.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ZipLimits {
    /// The most entries, whatever they are.
    pub entries: usize,
    /// The most bytes of the files that are left out.
    pub left_out_bytes: u64,
    /// This much may come out of any archive, however small it is; an upload has [`FREE_BYTES`].
    pub free_bytes: u64,
    /// Beyond that, how many bytes may come out for each byte of the archive ([`crate::archive_settings::ArchiveSettings::ratio`]). Text packs to a tenth or a twentieth. DEFLATE can say up
    /// to 1 032 bytes with one, which takes somebody no time to send and the server a disk to store.
    pub ratio: u64,
    /// So many blocks of DEFLATE behind which another follows are free; an upload has [`FREE_BLOCKS`].
    pub free_blocks: u64,
    /// The most that the names of all entries take together; an upload has [`MAX_NAME_BYTES`].
    pub name_bytes: usize,
    /// Whose site it is, which decides about some types of files.
    pub class: SiteClass,
}

/// What [`ZipReader::step`] came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// All of the input is taken, and it needs more.
    Hungry,
    /// Something was read that is no part of a file: a record, a directory, or a piece of what is left out. There may be more.
    Between,
    /// A file begins.
    File(SafeRelPath),
    /// The next bytes of that file are at the front of the output.
    Data(usize),
    /// The file is over and has the size and the checksum that the archive says.
    FileEnd,
    /// The archive is over, and everything in it was as it should be.
    End,
}

/// A step of [`ZipReader::step`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    /// How much of the input was taken. The rest has to come again.
    pub taken: usize,
    /// What it came to.
    pub event: Event,
}

/// The files that were left out: what systems put into archives and nobody wants on a site.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LeftOut {
    /// How many there are.
    pub files: u64,
    /// The names of the first [`MAX_LEFT_OUT_NAMES`].
    pub names: Vec<String>,
}

/// What an entry is for the caller.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sort {
    File,
    Directory,
    LeftOut,
}

/// An entry whose content is read.
#[derive(Debug)]
struct Open {
    sort: Sort,
    offset: u64,
    method: u16,
    /// Whether checksum and sizes follow the content.
    later: bool,
    /// Whether they have eight bytes there, whatever they are.
    wide: bool,
    /// What the header says. With `later` a zero says nothing.
    said: Numbers,
    /// What is so.
    found: Numbers,
    crc: Crc32,
}

/// The numbers of an entry.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Numbers {
    crc: u32,
    packed: u64,
    size: u64,
}

/// What is remembered of an entry until the directory was compared with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Seen {
    offset: u64,
    method: u16,
    numbers: Numbers,
    /// Where its name ends in [`ZipReader::names`]. It begins where the one before ends.
    name_end: usize,
}

/// What came of a piece of the content.
struct Piece {
    given: usize,
    at: At,
}

/// Where the reader is.
#[derive(Debug)]
enum State {
    /// Before a record.
    Record,
    /// In the content of an entry.
    Content(Open),
    /// Behind it.
    ContentEnd(Open),
    /// Behind the end.
    Over,
}

/// Which folder is the site.
#[derive(Debug, Default)]
enum Top {
    #[default]
    Nothing,
    /// Everything lies in this one; whether it has a page.
    One(String, bool),
    Several,
}

/// What a [`ZipReader`] keeps in memory until the end, and what grows with the archive. The rest has a size that does not change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Kept {
    /// How many entries were read.
    pub entries: usize,
    /// How many bytes their names have.
    pub name_bytes: usize,
    /// How many places were noted at which another program could begin to read, eight bytes each. Files can be full of them.
    pub marks: usize,
}

/// See the [module](self).
pub struct ZipReader {
    limits: ZipLimits,
    state: State,
    /// The record that is arriving.
    record: Vec<u8>,
    /// How many bytes of the archive were taken.
    at: u64,
    inflater: Inflater,
    /// How many blocks were unpacked, without the last of each entry: the number of entries has a limit of its own.
    blocks: u64,
    marks: Marks,
    seen: Vec<Seen>,
    names: Vec<u8>,
    /// How many lines of the directory were read, and where it begins.
    directory: Option<(usize, u64)>,
    /// Where the ZIP64 end begins.
    wide_end: Option<u64>,
    unpacked: u64,
    left_out_bytes: u64,
    left_out: LeftOut,
    has_index: bool,
    top: Top,
    patience: Patience,
}

/// The end of every loop around the reader, whatever is in the archive: so many steps in a row may move nothing. The end of a
/// file is such a step, and two of them follow each other at most.
#[derive(Debug, Default)]
struct Patience {
    idle: u8,
}

impl Patience {
    const MOST: u8 = 8;

    /// Notes a step that moved so many bytes, in or out.
    const fn after(&mut self, moved: u64) -> Result<(), Reason> {
        if moved > 0 {
            self.idle = 0;
            return Ok(());
        }
        self.idle = self.idle.saturating_add(1);
        if self.idle > Self::MOST {
            return Err(Reason::Malformed);
        }
        Ok(())
    }
}

impl fmt::Debug for ZipReader {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ZipReader")
            .field("at", &self.at)
            .field("entries", &self.seen.len())
            .finish_non_exhaustive()
    }
}

fn count(bytes: usize) -> u64 {
    u64::try_from(bytes).unwrap_or(u64::MAX)
}

/// Reads numbers from the front of a record. One that is missing makes the record malformed.
struct Fields<'a>(&'a [u8]);

impl<'a> Fields<'a> {
    fn array<const N: usize>(&mut self) -> Result<[u8; N], Reason> {
        let (first, rest) = self.0.split_first_chunk().ok_or(Reason::Malformed)?;
        self.0 = rest;
        Ok(*first)
    }

    fn two(&mut self) -> Result<u16, Reason> {
        self.array().map(u16::from_le_bytes)
    }

    fn four(&mut self) -> Result<u32, Reason> {
        self.array().map(u32::from_le_bytes)
    }

    fn eight(&mut self) -> Result<u64, Reason> {
        self.array().map(u64::from_le_bytes)
    }

    fn bytes(&mut self, length: u16) -> Result<&'a [u8], Reason> {
        let (taken, rest) = self
            .0
            .split_at_checked(length.into())
            .ok_or(Reason::Malformed)?;
        self.0 = rest;
        Ok(taken)
    }
}

/// A number at `at` of a record that is not there as a whole yet.
fn length_at(record: &[u8], at: usize) -> usize {
    record
        .get(at..)
        .and_then(|rest| rest.first_chunk())
        .map_or(0, |bytes| usize::from(u16::from_le_bytes(*bytes)))
}

/// How long the record is that begins like this, as far as it can be said.
fn record_bytes(record: &[u8]) -> Result<usize, Reason> {
    let Some(mark) = record.first_chunk() else {
        return Ok(4);
    };
    let (fixed, lengths): (usize, &[usize]) = match u32::from_le_bytes(*mark) {
        LOCAL => (LOCAL_BYTES, &[26, 28]),
        LINE => (LINE_BYTES, &[28, 30, 32]),
        WIDE_END => (WIDE_END_BYTES, &[]),
        END => (END_BYTES, &[20]),
        _ => return Err(Reason::NoRecord),
    };
    if record.len() < fixed {
        return Ok(fixed);
    }
    Ok(lengths
        .iter()
        .fold(fixed, |sum, &at| sum.saturating_add(length_at(record, at))))
}

/// The length of a descriptor: its sizes have eight bytes when the header has the ZIP64 field, and when the larger one does not fit into four.
fn descriptor_length(wide: bool, larger: u64) -> usize {
    if wide || larger >= u64::from(ELSEWHERE) {
        24
    } else {
        16
    }
}

/// Moves bytes from the front of `input` to `record` until it has `wanted`. `false`: there were too few.
fn fill(record: &mut Vec<u8>, input: &mut &[u8], wanted: usize) -> bool {
    let missing = wanted.saturating_sub(record.len());
    let (taken, rest) = input.split_at(missing.min(input.len()));
    record.extend_from_slice(taken);
    *input = rest;
    record.len() >= wanted
}

/// What the kind of file in a Unix mode says about an entry with this name.
fn check_mode(mode: u16, name: &[u8]) -> Result<(), Reason> {
    match mode & 0xF000 {
        // Not a Unix system, or a plain file.
        0 | 0x8000 => Ok(()),
        0x4000 if name.ends_with(b"/") => Ok(()),
        0x4000 => Err(Reason::FileOrDirectory),
        0xA000 => Err(Reason::Link),
        _ => Err(Reason::Special),
    }
}

/// Reads the extra fields of an entry: the content of the ZIP64 field, if there is one. Refuses what makes it something else than
/// its name and its mode say. Fewer than four bytes at the end are no field: some programs fill up with zeros.
fn read_extra<'a>(extra: &'a [u8], name: &[u8]) -> Result<Option<&'a [u8]>, Reason> {
    let mut fields = Fields(extra);
    let mut wide = None;
    while fields.0.len() >= 4 {
        let kind = fields.two()?;
        let length = fields.two()?;
        let content = fields.bytes(length)?;
        let mut content_fields = Fields(content);
        match kind {
            FIELD_ZIP64 => {
                if wide.replace(content).is_some() {
                    return Err(Reason::Malformed);
                }
            }
            // Two times, user and group; behind them the target of a link.
            FIELD_UNIX if content.len() > 12 => return Err(Reason::Link),
            // Checksum, mode, and the length of the target of a link.
            FIELD_ASI => {
                let _crc = content_fields.four()?;
                check_mode(content_fields.two()?, name)?;
                if content_fields.four()? != 0 {
                    return Err(Reason::Link);
                }
            }
            // Version and checksum of the name in the header, then the name in UTF-8.
            FIELD_NAME => {
                let _version = content_fields.array::<1>()?;
                let _crc = content_fields.four()?;
                if content_fields.0 != name {
                    return Err(Reason::SecondName);
                }
            }
            _ => {}
        }
    }
    Ok(wide)
}

/// A number of four bytes, or the next of the ZIP64 field in its place.
fn widened(short: u32, wide: &mut Option<Fields<'_>>) -> Result<u64, Reason> {
    match wide {
        _ if short != ELSEWHERE => Ok(short.into()),
        Some(wide) => wide.eight(),
        None => Err(Reason::Malformed),
    }
}

/// Whether a number of the end is `found`. `most` is none: it says that the number is in the ZIP64 end, so without one (`elsewhere`) it is wrong,
/// also when it happens to be right. Some programs look for that end then, and not all in the same place.
const fn is_said(said: u64, most: u64, found: u64, elsewhere: bool) -> bool {
    if said == most {
        elsewhere
    } else {
        said == found
    }
}

/// Files that somebody put there for a program, not for visitors: nobody has to hear that they are missing. Every other hidden name may
/// be a mistake (`.env`, `.git/`), so it refuses the archive.
const FOR_PROGRAMS: [&str; 3] = [".nojekyll", ".gitkeep", ".gitignore"];

/// Whether a component is one of the names that systems leave behind.
fn is_rubbish(component: &str) -> bool {
    component == "__MACOSX"
        || component == ".DS_Store"
        || component.starts_with("._")
        || component.eq_ignore_ascii_case("Thumbs.db")
        || component.eq_ignore_ascii_case("desktop.ini")
}

/// What an entry is, and its path. The path of what is left out is checked too, only without the dot that no site can have.
fn sort(name: &[u8]) -> Result<(Sort, SafeRelPath), Reason> {
    // The slash at the end of a directory comes on top of the path.
    if name.len() > MAX_PATH_BYTES.saturating_add(1) {
        return Err(Reason::Path(PathError::TooLong));
    }
    let name = str::from_utf8(name).map_err(|_error| Reason::NotUtf8)?;
    let (name, directory) = match name.strip_suffix('/') {
        Some(name) => (name, true),
        None => (name, false),
    };
    let mut left_out = false;
    let mut components: Vec<&str> = name.split('/').collect();
    if let Some(file) = components.last_mut().filter(|_last| !directory)
        && FOR_PROGRAMS.contains(file)
    {
        left_out = true;
        *file = without_dot(file);
    }
    for component in &mut components {
        if is_rubbish(component) {
            left_out = true;
            *component = without_dot(component);
        }
    }
    let path = SafeRelPath::parse(&components.join("/")).map_err(Reason::Path)?;
    let sort = match (directory, left_out) {
        (true, _) => Sort::Directory,
        (false, true) => Sort::LeftOut,
        (false, false) => Sort::File,
    };
    Ok((sort, path))
}

fn without_dot(component: &str) -> &str {
    component.strip_prefix('.').unwrap_or(component)
}

/// A name for an error, whatever its bytes are.
fn shown(name: &[u8]) -> String {
    let text = String::from_utf8_lossy(name);
    let end = text.floor_char_boundary(MAX_SHOWN_BYTES);
    let cut = text.get(..end).unwrap_or_default();
    if cut.len() < text.len() {
        format!("{cut}…")
    } else {
        cut.to_owned()
    }
}

impl Open {
    /// Whether what the header says is so. With `later` it may say nothing.
    fn check_said(&self) -> Result<(), Reason> {
        let silent = |said: u64| self.later && said == 0;
        let (said, found) = (self.said, self.found);
        if !silent(said.size) && said.size != found.size
            || !silent(said.packed) && said.packed != found.packed
        {
            return Err(Reason::Size);
        }
        if !silent(said.crc.into()) && said.crc != found.crc {
            return Err(Reason::Checksum);
        }
        Ok(())
    }

    /// The length of what follows the content.
    fn descriptor_bytes(&self) -> usize {
        if self.later {
            descriptor_length(self.wide, self.found.size.max(self.found.packed))
        } else {
            0
        }
    }

    /// Compares what follows the content with it.
    fn check_descriptor(&self, record: &[u8]) -> Result<(), Reason> {
        let mut fields = Fields(record);
        if fields.four()? != DESCRIPTOR {
            return Err(if self.method == STORED {
                Reason::NoSize
            } else {
                Reason::Malformed
            });
        }
        let crc = fields.four()?;
        let numbers = if record.len() == 16 {
            (fields.four()?.into(), fields.four()?.into())
        } else {
            (fields.eight()?, fields.eight()?)
        };
        if numbers != (self.found.packed, self.found.size) {
            return Err(Reason::Size);
        }
        if crc != self.found.crc {
            return Err(Reason::Checksum);
        }
        Ok(())
    }
}

impl ZipReader {
    /// A reader at the first byte of an archive.
    #[must_use]
    pub fn new(limits: ZipLimits) -> Self {
        Self {
            limits,
            state: State::Record,
            record: Vec::new(),
            at: 0,
            inflater: Inflater::new(),
            blocks: 0,
            marks: Marks::new(MARKED_PLACES),
            seen: Vec::new(),
            names: Vec::new(),
            directory: None,
            wide_end: None,
            unpacked: 0,
            left_out_bytes: 0,
            left_out: LeftOut::default(),
            has_index: false,
            top: Top::default(),
            patience: Patience::default(),
        }
    }

    /// Reads on in `input` and says what it came to. The content of files goes to the front of `out`, which must not be
    /// empty. One step unpacks no more than `out` has room for, and only a few in a row can take nothing and give nothing: who goes on
    /// until [`Event::Hungry`] or [`Event::End`] comes to an end.
    ///
    /// # Errors
    ///
    /// [`Refused`]. The archive is refused for good then, and nothing that came out of it may be kept.
    pub fn step(&mut self, input: &[u8], out: &mut [u8]) -> Result<Step, Refused> {
        let mut rest = input;
        let before = self.unpacked;
        let event = self.advance(&mut rest, out)?;
        let taken = input.len().saturating_sub(rest.len());
        // Whoever asks stops at these two, and may ask again as often as he likes.
        if !matches!(event, Event::Hungry | Event::End) {
            // What is left out is unpacked too, and no event tells of it.
            let given = self.unpacked.saturating_sub(before);
            self.patience.after(count(taken).saturating_add(given))?;
        }
        Ok(Step { taken, event })
    }

    /// Says that there is no more input.
    ///
    /// # Errors
    ///
    /// [`Reason::Truncated`] when the archive is not over.
    pub fn finish(&self) -> Result<(), Refused> {
        if matches!(self.state, State::Over) {
            return Ok(());
        }
        let entry = match self.state {
            State::Content(_) | State::ContentEnd(_) => Some(self.current()),
            _ => None,
        };
        Err(Refused {
            entry,
            reason: Reason::Truncated,
        })
    }

    /// What the reader keeps until the end.
    #[must_use]
    pub const fn kept(&self) -> Kept {
        Kept {
            entries: self.seen.len(),
            name_bytes: self.names.len(),
            marks: self.marks.remembered(),
        }
    }

    /// The files that were left out so far.
    #[must_use]
    pub const fn left_out(&self) -> &LeftOut {
        &self.left_out
    }

    /// Where the site is in the archive, once it is over: `None` at the top, when [`INDEX`] is there; otherwise the one folder
    /// that everything lies in, when it has the page.
    ///
    /// # Errors
    ///
    /// [`Reason::NoIndex`].
    pub fn site_folder(&self) -> Result<Option<&str>, Refused> {
        match &self.top {
            _ if self.has_index => Ok(None),
            Top::One(folder, true) => Ok(Some(folder)),
            _ => Err(Reason::NoIndex.into()),
        }
    }

    fn advance(&mut self, input: &mut &[u8], out: &mut [u8]) -> Result<Event, Refused> {
        match std::mem::replace(&mut self.state, State::Record) {
            State::Record => {
                if !self.gather(input)? {
                    return Ok(Event::Hungry);
                }
                let record = std::mem::take(&mut self.record);
                let event = self.read_record(&record);
                self.record = record;
                self.record.clear();
                Ok(event?.unwrap_or(Event::Between))
            }
            State::Content(mut open) => {
                let Piece { given, at } = self
                    .unpack(&mut open, input, out)
                    .map_err(|reason| self.about_current(reason))?;
                let sort = open.sort;
                self.state = if at == At::End {
                    State::ContentEnd(open)
                } else {
                    State::Content(open)
                };
                if given > 0 && sort == Sort::File {
                    return Ok(Event::Data(given));
                }
                // There is always room for something, so only the input can be what is missing.
                if given == 0 && at == At::Within {
                    return Ok(Event::Hungry);
                }
                Ok(Event::Between)
            }
            State::ContentEnd(open) => {
                let wanted = open.descriptor_bytes();
                let before = *input;
                let whole = fill(&mut self.record, input, wanted);
                self.took(before, input);
                if !whole {
                    self.state = State::ContentEnd(open);
                    return Ok(Event::Hungry);
                }
                let checked = open
                    .check_said()
                    .and_then(|()| match wanted {
                        0 => Ok(()),
                        _ => open.check_descriptor(&self.record),
                    })
                    .map_err(|reason| self.about_current(reason));
                self.record.clear();
                checked?;
                self.seen.push(Seen {
                    offset: open.offset,
                    method: open.method,
                    numbers: open.found,
                    name_end: self.names.len(),
                });
                Ok(if open.sort == Sort::File {
                    Event::FileEnd
                } else {
                    Event::Between
                })
            }
            State::Over => {
                self.state = State::Over;
                if input.is_empty() {
                    Ok(Event::End)
                } else {
                    Err(Reason::AfterTheEnd.into())
                }
            }
        }
    }

    /// Notes what was taken from the front of `before`, when `rest` is left of it.
    fn took(&mut self, before: &[u8], rest: &[u8]) {
        let length = before.len().saturating_sub(rest.len());
        self.at = self.at.saturating_add(count(length));
        self.marks.saw(before.get(..length).unwrap_or_default());
    }

    /// The name of the entry that is read: the last one, which is not among the seen yet.
    fn current(&self) -> String {
        let start = self.seen.last().map_or(0, |seen| seen.name_end);
        shown(self.names.get(start..).unwrap_or_default())
    }

    fn about_current(&self, reason: Reason) -> Refused {
        Refused {
            entry: Some(self.current()),
            reason,
        }
    }

    /// Reads the next record as a whole. `false`: more has to come.
    fn gather(&mut self, input: &mut &[u8]) -> Result<bool, Refused> {
        // Its mark says how long the fixed part is, and that says how long the whole is.
        for _part in 0..=3 {
            let wanted = record_bytes(&self.record)?;
            if self.record.len() == wanted {
                return Ok(true);
            }
            let before = *input;
            let whole = fill(&mut self.record, input, wanted);
            self.took(before, input);
            if !whole {
                return Ok(false);
            }
        }
        Err(Reason::Malformed.into())
    }

    fn read_record(&mut self, record: &[u8]) -> Result<Option<Event>, Refused> {
        let start = self.at.saturating_sub(count(record.len()));
        let mut fields = Fields(record);
        match fields.four()? {
            LOCAL if self.directory.is_none() => return self.begin(start, &mut fields),
            // Behind a ZIP64 end every entry has had its line already.
            LINE => self.compare_line(start, &mut fields)?,
            WIDE_END if self.wide_end.is_none() => {
                self.read_wide_end(start, &mut fields)?;
                self.wide_end = Some(start);
            }
            END => {
                self.read_end(start, &mut fields)?;
                self.state = State::Over;
            }
            _ => return Err(Reason::Directory.into()),
        }
        Ok(None)
    }

    /// The header of an entry.
    fn begin(&mut self, start: u64, fields: &mut Fields<'_>) -> Result<Option<Event>, Refused> {
        let _version = fields.two()?;
        let flags = fields.two()?;
        let method = fields.two()?;
        let _time = fields.four()?;
        let crc = fields.four()?;
        let (packed, size) = (fields.four()?, fields.four()?);
        let (name_length, extra_length) = (fields.two()?, fields.two()?);
        let name = fields.bytes(name_length)?;
        let extra = fields.bytes(extra_length)?;
        if self.seen.len() >= self.limits.entries {
            return Err(Reason::Entries.into());
        }
        if self.names.len().saturating_add(name.len()) > self.limits.name_bytes {
            return Err(Reason::Names.into());
        }
        self.names.extend_from_slice(name);
        let entry = |reason| Refused {
            entry: Some(shown(name)),
            reason,
        };
        if flags & ENCRYPTED != 0 || method == AES {
            return Err(entry(Reason::Encrypted));
        }
        if flags & PATCH != 0 {
            return Err(entry(Reason::Patch));
        }
        if method != STORED && method != DEFLATE {
            return Err(entry(Reason::Method(method)));
        }
        let (sort, path) = sort(name).map_err(entry)?;
        let wide = read_extra(extra, name).map_err(entry)?;
        let mut numbers = wide.map(Fields);
        // Here the size comes first, everywhere else second.
        let size = widened(size, &mut numbers).map_err(entry)?;
        let packed = widened(packed, &mut numbers).map_err(entry)?;
        let open = Open {
            sort,
            offset: start,
            method,
            later: flags & LATER != 0,
            wide: wide.is_some(),
            said: Numbers { crc, packed, size },
            found: Numbers::default(),
            crc: Crc32::new(),
        };
        let event = match sort {
            Sort::Directory => None,
            Sort::LeftOut => {
                self.leave_out(name);
                None
            }
            Sort::File => {
                if ContentRule::of(&path).delivery(self.limits.class) == Delivery::Refuse {
                    return Err(entry(Reason::Type));
                }
                self.look_for_index(&path);
                Some(Event::File(path))
            }
        };
        self.inflater.restart();
        self.state = State::Content(open);
        Ok(event)
    }

    fn leave_out(&mut self, name: &[u8]) {
        self.left_out.files = self.left_out.files.saturating_add(1);
        if self.left_out.names.len() < MAX_LEFT_OUT_NAMES {
            self.left_out.names.push(shown(name));
        }
    }

    fn look_for_index(&mut self, path: &SafeRelPath) {
        let Some((folder, rest)) = path.as_str().split_once('/') else {
            self.has_index |= path.as_str() == INDEX;
            self.top = Top::Several;
            return;
        };
        let is_index = rest == INDEX;
        match &mut self.top {
            Top::Nothing => self.top = Top::One(folder.to_owned(), is_index),
            Top::One(one, has_index) if one == folder => *has_index |= is_index,
            top => *top = Top::Several,
        }
    }

    /// Unpacks the next piece of an entry.
    fn unpack(
        &mut self,
        open: &mut Open,
        input: &mut &[u8],
        out: &mut [u8],
    ) -> Result<Piece, Reason> {
        let (taken, given, at) = if open.method == STORED {
            if open.said.size != open.said.packed {
                return Err(Reason::Size);
            }
            let left = open.said.packed.saturating_sub(open.found.packed);
            let piece = usize::try_from(left)
                .unwrap_or(usize::MAX)
                .min(input.len())
                .min(out.len());
            if let (Some(from), Some(to)) = (input.get(..piece), out.get_mut(..piece)) {
                to.copy_from_slice(from);
            }
            let at = if count(piece) == left {
                At::End
            } else {
                At::Within
            };
            (piece, piece, at)
        } else {
            self.inflater
                .read(input, out)
                .map_err(|Damaged| Reason::Content)?
        };
        let before = *input;
        *input = input.get(taken..).unwrap_or_default();
        self.took(before, input);
        let content = out.get(..given).unwrap_or_default();
        open.crc.add(content);
        let size = count(given);
        open.found = Numbers {
            crc: open.crc.value(),
            packed: open.found.packed.saturating_add(count(taken)),
            size: open.found.size.saturating_add(size),
        };
        self.unpacked = self.unpacked.saturating_add(size);
        let most = self
            .limits
            .free_bytes
            .saturating_add(self.at.saturating_mul(self.limits.ratio));
        if self.unpacked > most {
            return Err(Reason::Ratio(self.limits.free_bytes, self.limits.ratio));
        }
        if at == At::Block {
            self.blocks = self.blocks.saturating_add(1);
        }
        let most = self
            .limits
            .free_blocks
            .saturating_add(self.unpacked / BYTES_PER_BLOCK);
        if self.blocks > most {
            return Err(Reason::Blocks(self.limits.free_blocks));
        }
        match open.sort {
            Sort::Directory if size > 0 => return Err(Reason::DirectoryWithContent),
            Sort::LeftOut => {
                self.left_out_bytes = self.left_out_bytes.saturating_add(size);
                if self.left_out_bytes > self.limits.left_out_bytes {
                    return Err(Reason::LeftOut);
                }
            }
            _ => {}
        }
        Ok(Piece { given, at })
    }

    /// A line of the directory: it has to say what the entry of the same number is.
    fn compare_line(&mut self, start: u64, fields: &mut Fields<'_>) -> Result<(), Refused> {
        let (number, directory) = self.directory.unwrap_or((0, start));
        let seen = *self.seen.get(number).ok_or(Reason::Directory)?;
        let name_start = number
            .checked_sub(1)
            .and_then(|before| self.seen.get(before))
            .map_or(0, |before| before.name_end);
        let known = self
            .names
            .get(name_start..seen.name_end)
            .unwrap_or_default();
        let entry = |reason| Refused {
            entry: Some(shown(known)),
            reason,
        };
        let _versions = fields.four()?;
        let flags = fields.two()?;
        let method = fields.two()?;
        let _time = fields.four()?;
        let crc = fields.four()?;
        let (packed, size) = (fields.four()?, fields.four()?);
        let (name_length, extra_length) = (fields.two()?, fields.two()?);
        let _comment_length = fields.two()?;
        let disk = fields.two()?;
        let _internal = fields.two()?;
        let [dos, _dos_high, mode @ ..] = fields.array::<4>()?;
        let offset = fields.four()?;
        let name = fields.bytes(name_length)?;
        let extra = fields.bytes(extra_length)?;
        if name != known {
            return Err(entry(Reason::Directory));
        }
        check_mode(u16::from_le_bytes(mode), name).map_err(entry)?;
        if dos & DOS_DIRECTORY != 0 && !name.ends_with(b"/") {
            return Err(entry(Reason::FileOrDirectory));
        }
        if flags & ENCRYPTED != 0 {
            return Err(entry(Reason::Encrypted));
        }
        let mut wide = read_extra(extra, name).map_err(entry)?.map(Fields);
        let size = widened(size, &mut wide).map_err(entry)?;
        let packed = widened(packed, &mut wide).map_err(entry)?;
        let offset = widened(offset, &mut wide).map_err(entry)?;
        let same = method == seen.method
            && Numbers { crc, packed, size } == seen.numbers
            && offset == seen.offset
            && (disk == 0 || disk == ELSEWHERE_SHORT);
        if !same {
            return Err(entry(Reason::Directory));
        }
        self.directory = Some((number.saturating_add(1), directory));
        Ok(())
    }

    /// Where the directory begins, when all its lines were read.
    fn directory_start(&self) -> Result<u64, Reason> {
        match self.directory {
            Some((lines, start)) if lines == self.seen.len() => Ok(start),
            // Without a line there must be no entry either, and that is no site.
            None if self.seen.is_empty() => Err(Reason::NoIndex),
            _ => Err(Reason::Directory),
        }
    }

    /// The ZIP64 end and the locator that follows it.
    fn read_wide_end(&self, start: u64, fields: &mut Fields<'_>) -> Result<(), Reason> {
        let directory = self.directory_start()?;
        let entries = count(self.seen.len());
        let length = fields.eight()?;
        let _versions = fields.four()?;
        let disks = fields.eight()?;
        let counts = (fields.eight()?, fields.eight()?);
        let (size, offset) = (fields.eight()?, fields.eight()?);
        let mark = fields.four()?;
        let disk = fields.four()?;
        let place = fields.eight()?;
        let total = fields.four()?;
        // 44: without fields that nobody knows.
        let right = length == 44
            && disks == 0
            && counts == (entries, entries)
            && size == start.saturating_sub(directory)
            && offset == directory
            && mark == LOCATOR
            && disk == 0
            && place == start
            && total == 1;
        right.then_some(()).ok_or(Reason::Directory)
    }

    /// The end, with the comment.
    fn read_end(&mut self, start: u64, fields: &mut Fields<'_>) -> Result<(), Reason> {
        let directory = self.directory_start()?;
        let disks = fields.four()?;
        let counts = [fields.two()?, fields.two()?];
        let (size, offset) = (fields.four()?, fields.four()?);
        let _comment_length = fields.two()?;
        // With a ZIP64 end each of them may stand there instead.
        let elsewhere = self.wide_end.is_some();
        let directory_end = self.wide_end.unwrap_or(start);
        let entries = count(self.seen.len());
        let right = disks == 0
            && counts
                .into_iter()
                .all(|number| is_said(number.into(), ELSEWHERE_SHORT.into(), entries, elsewhere))
            && [
                (size, directory_end.saturating_sub(directory)),
                (offset, directory),
            ]
            .into_iter()
            .all(|(said, found)| is_said(said.into(), ELSEWHERE.into(), found, elsewhere));
        if !right {
            return Err(Reason::Directory);
        }
        let mut read = vec![start];
        if let Some(wide_end) = self.wide_end {
            read.extend([wide_end, wide_end.saturating_add(WIDE_END_ALONE)]);
        }
        if self.marks.are_ambiguous(directory, &read) {
            return Err(Reason::SecondEnd);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Nobody unpacks four gigabytes in a test.
    #[test]
    fn a_descriptor_is_as_long_as_its_sizes_need() {
        for (wide, larger, length) in [
            (false, 0, 16),
            (true, 0, 24),
            (false, 0xFFFF_FFFE, 16),
            (false, 0xFFFF_FFFF, 24),
            (true, u64::MAX, 24),
        ] {
            assert_eq!(descriptor_length(wide, larger), length, "{wide} {larger}");
        }
    }

    /// Nor lines for four gigabytes. The number of entries is tested where the limits of an upload are.
    #[test]
    fn the_largest_number_of_an_end_is_none() {
        for most in [0xFFFF, 0xFFFF_FFFF] {
            assert!(is_said(most - 1, most, most - 1, false));
            assert!(is_said(most - 1, most, most - 1, true));
            assert!(!is_said(most, most, most, false));
            assert!(is_said(most, most, most, true));
            assert!(is_said(most, most, 7, true));
            assert!(!is_said(7, most, 8, true));
            assert!(!is_said(7, most, 8, false));
        }
    }

    #[test]
    fn patience_is_over_after_eight_steps_that_move_nothing() {
        let mut patience = Patience::default();
        for _round in 0..3 {
            for _step in 0..8 {
                assert_eq!(patience.after(0), Ok(()));
            }
            assert_eq!(patience.after(1), Ok(()));
        }
        for _step in 0..8 {
            assert_eq!(patience.after(0), Ok(()));
        }
        assert_eq!(patience.after(0), Err(Reason::Malformed));
        assert_eq!(patience.after(0), Err(Reason::Malformed));
    }
}
