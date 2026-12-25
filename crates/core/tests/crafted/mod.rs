//! Archives as nobody's program makes them: every number of every record can be a lie. Shared by the tests of the reader
//! (`stuffcloud_core::unzip`), those of `app` and the seeds of the fuzz target.

use miniz_oxide::deflate::compress_to_vec;

/// The marks of the records.
pub(crate) const LOCAL: u32 = 0x0403_4b50;
pub(crate) const DESCRIPTOR: u32 = 0x0807_4b50;
pub(crate) const LINE: u32 = 0x0201_4b50;
pub(crate) const WIDE_END: u32 = 0x0606_4b50;
pub(crate) const LOCATOR: u32 = 0x0706_4b50;
pub(crate) const END: u32 = 0x0605_4b50;

/// The kinds of files in a Unix mode.
pub(crate) const PLAIN: u16 = 0o100_644;
pub(crate) const FOLDER: u16 = 0o040_755;
pub(crate) const LINK: u16 = 0o120_777;

/// What a record says of an entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Said {
    pub(crate) name: Vec<u8>,
    pub(crate) flags: u16,
    pub(crate) method: u16,
    pub(crate) crc: u32,
    pub(crate) packed: u32,
    pub(crate) size: u32,
    pub(crate) extra: Vec<u8>,
}

/// An entry. [`Entry::stored`] and [`Entry::packed`] make a proper one, and a test changes what it wants.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Entry {
    pub(crate) header: Said,
    pub(crate) content: Vec<u8>,
    /// What follows the content.
    pub(crate) descriptor: Vec<u8>,
    /// What follows the entry and belongs to nothing.
    pub(crate) gap: Vec<u8>,
    pub(crate) line: Said,
    pub(crate) mode: u16,
    /// The attributes of MS-DOS.
    pub(crate) dos: u16,
    pub(crate) disk: u16,
    /// Where the line says that the entry begins; `None`: where it does.
    pub(crate) offset: Option<u32>,
    pub(crate) comment: Vec<u8>,
}

pub(crate) fn crc32(data: &[u8]) -> u32 {
    let crc = data.iter().fold(u32::MAX, |crc, &byte| {
        (0..8).fold(crc ^ u32::from(byte), |value, _bit| {
            (value >> 1) ^ if value & 1 == 1 { 0xEDB8_8320 } else { 0 }
        })
    });
    !crc
}

fn four(length: usize) -> u32 {
    u32::try_from(length).unwrap()
}

fn two(length: usize) -> u16 {
    u16::try_from(length).unwrap()
}

/// An extra field.
pub(crate) fn field(kind: u16, content: &[u8]) -> Vec<u8> {
    let mut field = kind.to_le_bytes().to_vec();
    field.extend(two(content.len()).to_le_bytes());
    field.extend(content);
    field
}

/// The ZIP64 field.
pub(crate) fn wide_field(numbers: &[u64]) -> Vec<u8> {
    let content: Vec<u8> = numbers.iter().flat_map(|n| n.to_le_bytes()).collect();
    field(1, &content)
}

/// A descriptor with numbers of four bytes.
pub(crate) fn descriptor(crc: u32, packed: u32, size: u32) -> Vec<u8> {
    [DESCRIPTOR, crc, packed, size]
        .iter()
        .flat_map(|number| number.to_le_bytes())
        .collect()
}

/// The same with sizes of eight bytes.
pub(crate) fn wide_descriptor(crc: u32, packed: u64, size: u64) -> Vec<u8> {
    let mut out: Vec<u8> = [DESCRIPTOR, crc]
        .iter()
        .flat_map(|number| number.to_le_bytes())
        .collect();
    out.extend(packed.to_le_bytes());
    out.extend(size.to_le_bytes());
    out
}

impl Entry {
    fn new(name: &[u8], method: u16, data: &[u8], content: Vec<u8>) -> Self {
        let said = Said {
            name: name.to_vec(),
            flags: 0x0800,
            method,
            crc: crc32(data),
            packed: four(content.len()),
            size: four(data.len()),
            extra: Vec::new(),
        };
        Self {
            header: said.clone(),
            content,
            descriptor: Vec::new(),
            gap: Vec::new(),
            line: said,
            mode: if name.ends_with(b"/") { FOLDER } else { PLAIN },
            dos: 0,
            disk: 0,
            offset: None,
            comment: Vec::new(),
        }
    }

    /// An entry that is not packed.
    pub(crate) fn stored(name: &str, data: &[u8]) -> Self {
        Self::new(name.as_bytes(), 0, data, data.to_vec())
    }

    /// The same with a name of any bytes.
    pub(crate) fn named(name: &[u8], data: &[u8]) -> Self {
        Self::new(name, 0, data, data.to_vec())
    }

    /// An entry that is packed with DEFLATE.
    pub(crate) fn packed(name: &str, data: &[u8]) -> Self {
        Self::new(name.as_bytes(), 8, data, compress_to_vec(data, 6))
    }

    /// A directory.
    pub(crate) fn folder(name: &str) -> Self {
        Self::stored(name, b"")
    }

    /// The same entry with checksum and sizes after the content, as a program writes it that cannot go back.
    pub(crate) fn later(mut self) -> Self {
        let Said {
            crc, packed, size, ..
        } = self.header;
        self.descriptor = descriptor(crc, packed, size);
        (self.header.crc, self.header.packed, self.header.size) = (0, 0, 0);
        self.header.flags |= 8;
        self.line.flags |= 8;
        self
    }

    /// The same with the ZIP64 field in the header and numbers of eight bytes after the content.
    pub(crate) fn later_wide(mut self) -> Self {
        let Said {
            crc, packed, size, ..
        } = self.header;
        self = self.later();
        self.descriptor = wide_descriptor(crc, packed.into(), size.into());
        (self.header.packed, self.header.size) = (u32::MAX, u32::MAX);
        self.header.extra = wide_field(&[0, 0]);
        self
    }

    /// The same change of both records.
    pub(crate) fn both(mut self, change: impl Fn(&mut Said)) -> Self {
        change(&mut self.header);
        change(&mut self.line);
        self
    }

    pub(crate) fn with(mut self, change: impl FnOnce(&mut Self)) -> Self {
        change(&mut self);
        self
    }
}

impl Said {
    fn numbers(&self, out: &mut Vec<u8>) {
        out.extend(self.flags.to_le_bytes());
        out.extend(self.method.to_le_bytes());
        out.extend([0; 4]);
        for number in [self.crc, self.packed, self.size] {
            out.extend(number.to_le_bytes());
        }
        out.extend(two(self.name.len()).to_le_bytes());
        out.extend(two(self.extra.len()).to_le_bytes());
    }
}

/// The parts of an archive with these entries, for a test that changes one.
#[derive(Debug, Clone)]
pub(crate) struct Parts {
    pub(crate) entries: Vec<u8>,
    pub(crate) directory: Vec<u8>,
    pub(crate) count: usize,
}

pub(crate) fn parts(entries: &[Entry]) -> Parts {
    let (mut out, mut directory) = (Vec::new(), Vec::new());
    for entry in entries {
        let offset = entry.offset.unwrap_or(four(out.len()));
        out.extend(LOCAL.to_le_bytes());
        out.extend(20_u16.to_le_bytes());
        entry.header.numbers(&mut out);
        out.extend(&entry.header.name);
        out.extend(&entry.header.extra);
        out.extend(&entry.content);
        out.extend(&entry.descriptor);
        out.extend(&entry.gap);

        directory.extend(LINE.to_le_bytes());
        // Made on Unix.
        directory.extend(0x0314_u16.to_le_bytes());
        directory.extend(20_u16.to_le_bytes());
        entry.line.numbers(&mut directory);
        directory.extend(two(entry.comment.len()).to_le_bytes());
        directory.extend(entry.disk.to_le_bytes());
        directory.extend([0; 2]);
        directory.extend(entry.dos.to_le_bytes());
        directory.extend(entry.mode.to_le_bytes());
        directory.extend(offset.to_le_bytes());
        directory.extend(&entry.line.name);
        directory.extend(&entry.line.extra);
        directory.extend(&entry.comment);
    }
    Parts {
        entries: out,
        directory,
        count: entries.len(),
    }
}

/// What the end says.
#[derive(Debug, Clone)]
pub(crate) struct End {
    pub(crate) disks: u32,
    pub(crate) counts: [u16; 2],
    pub(crate) size: u32,
    pub(crate) offset: u32,
    pub(crate) comment: Vec<u8>,
}

impl End {
    pub(crate) fn of(parts: &Parts) -> Self {
        Self {
            disks: 0,
            counts: [two(parts.count); 2],
            size: four(parts.directory.len()),
            offset: four(parts.entries.len()),
            comment: Vec::new(),
        }
    }

    pub(crate) fn bytes(&self) -> Vec<u8> {
        let mut out = END.to_le_bytes().to_vec();
        out.extend(self.disks.to_le_bytes());
        for number in self.counts {
            out.extend(number.to_le_bytes());
        }
        out.extend(self.size.to_le_bytes());
        out.extend(self.offset.to_le_bytes());
        out.extend(two(self.comment.len()).to_le_bytes());
        out.extend(&self.comment);
        out
    }
}

/// What the ZIP64 end and its locator say.
#[derive(Debug, Clone)]
pub(crate) struct WideEnd {
    pub(crate) length: u64,
    pub(crate) disks: u64,
    pub(crate) counts: [u64; 2],
    pub(crate) size: u64,
    pub(crate) offset: u64,
    pub(crate) mark: u32,
    pub(crate) disk: u32,
    pub(crate) place: u64,
    pub(crate) total: u32,
}

impl WideEnd {
    pub(crate) fn of(parts: &Parts) -> Self {
        let (entries, directory) = (four(parts.entries.len()), four(parts.directory.len()));
        Self {
            length: 44,
            disks: 0,
            counts: [four(parts.count).into(); 2],
            size: directory.into(),
            offset: entries.into(),
            mark: LOCATOR,
            disk: 0,
            place: u64::from(entries).saturating_add(directory.into()),
            total: 1,
        }
    }

    pub(crate) fn bytes(&self) -> Vec<u8> {
        let mut out = WIDE_END.to_le_bytes().to_vec();
        out.extend(self.length.to_le_bytes());
        out.extend([45, 0, 45, 0]);
        out.extend(self.disks.to_le_bytes());
        for number in self.counts {
            out.extend(number.to_le_bytes());
        }
        out.extend(self.size.to_le_bytes());
        out.extend(self.offset.to_le_bytes());
        out.extend(self.mark.to_le_bytes());
        out.extend(self.disk.to_le_bytes());
        out.extend(self.place.to_le_bytes());
        out.extend(self.total.to_le_bytes());
        out
    }
}

/// A whole archive.
pub(crate) fn archive(entries: &[Entry]) -> Vec<u8> {
    let parts = parts(entries);
    let end = End::of(&parts).bytes();
    [parts.entries, parts.directory, end].concat()
}

/// The page that a site needs, and then these entries.
pub(crate) fn site(entries: impl IntoIterator<Item = Entry>) -> Vec<u8> {
    let mut all = vec![Entry::stored("index.html", b"<p>hi</p>")];
    all.extend(entries);
    archive(&all)
}
