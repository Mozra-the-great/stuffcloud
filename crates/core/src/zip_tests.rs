//! Tests of [`crate::zip`]: the numbers of the format, and the sizes no test can write out. That whole archives can be read is in
//! `tests/zip_properties.rs`.

use super::*;

const NOON: DosTime = DosTime {
    date: 0x1234,
    time: 0x5678,
};

fn name(path: &str) -> EntryName {
    EntryName::from(SafeRelPath::parse(path).unwrap())
}

/// The four or eight bytes of `bytes` at `at`.
fn number(bytes: &[u8], at: usize, length: usize) -> u64 {
    let field = bytes[at..].iter().take(length).rev();
    field.fold(0, |number, &byte| (number << 8) | u64::from(byte))
}

#[test]
fn the_checksum_is_the_one_of_the_standard() {
    let of = |pieces: &[&[u8]]| {
        let mut crc = Crc32::new();
        for piece in pieces {
            crc.add(piece);
        }
        crc.value()
    };
    assert_eq!(of(&[]), 0);
    assert_eq!(of(&[b"123456789"]), 0xCBF4_3926);
    assert_eq!(of(&[b"1234", b"", b"56789"]), 0xCBF4_3926);
}

#[test]
fn a_small_archive_byte_by_byte() {
    let mut archive = ZipWriter::new(NOON);
    let (mut entry, mut out) = archive.begin(name("a/b"), 2);
    out.extend(entry.content(b"hi"));
    out.extend(entry.content(b""));
    out.extend(entry.end().unwrap());
    out.extend(archive.finish("bye"));
    let crc = {
        let mut crc = Crc32::new();
        crc.add(b"hi");
        crc.value().to_le_bytes()
    };
    let mut wanted = b"PK\x03\x04\x14\0\x08\x08\x08\0\x78\x56\x34\x12".to_vec();
    wanted.extend([0; 12]);
    wanted.extend(b"\x03\0\0\0a/b");
    wanted.extend(b"\0\x02\0\xFD\xFFhi\x01\0\0\xFF\xFFPK\x07\x08");
    wanted.extend(crc);
    wanted.extend(b"\x0C\0\0\0\x02\0\0\0");
    let start = u8::try_from(wanted.len()).unwrap();
    wanted.extend(b"PK\x01\x02\x14\0\x14\0\x08\x08\x08\0\x78\x56\x34\x12");
    wanted.extend(crc);
    wanted.extend(b"\x0C\0\0\0\x02\0\0\0\x03\0");
    wanted.extend([0; 16]);
    wanted.extend(b"a/bPK\x05\x06\0\0\0\0\x01\0\x01\0\x31\0\0\0");
    wanted.extend([start, 0, 0, 0]);
    wanted.extend(b"\x03\0bye");
    assert_eq!(out, wanted);
}

#[test]
fn content_goes_into_blocks_that_say_their_length() {
    let mut archive = ZipWriter::new(NOON);
    for (length, blocks) in [
        (0, vec![]),
        (1, vec![1]),
        (BLOCK_BYTES, vec![BLOCK_BYTES]),
        (BLOCK_BYTES + 1, vec![BLOCK_BYTES, 1]),
    ] {
        let (mut entry, _header) = archive.begin(name("a"), 0);
        let out = entry.content(&vec![7; length]);
        let mut at = 0;
        for block in blocks {
            assert_eq!(out[at], 0);
            assert_eq!(number(&out, at + 1, 2), count(block));
            assert_eq!(number(&out, at + 3, 2), 0xFFFF - count(block));
            at += 5 + block;
        }
        assert_eq!(out.len(), at);
        assert_eq!((entry.size, entry.packed), (count(length), count(at)));
    }
}

/// A large entry says so in its header, with the numbers of the content after it and in the directory in eight bytes.
#[test]
fn a_large_entry_has_wide_numbers() {
    for (size, wide) in [(LARGE - 1, false), (LARGE, true)] {
        let mut archive = ZipWriter::new(NOON);
        let (mut entry, header) = archive.begin(name("a"), size);
        // As if so much had been sent.
        entry.size = size;
        entry.packed = size + 10;
        let end = entry.end().unwrap();
        let line = &archive.directory;
        if wide {
            assert_eq!(number(&header, 4, 2), 45);
            assert_eq!(number(&header, 18, 8), u64::MAX);
            assert_eq!(
                &header[28..],
                b"\x14\0a\x01\0\x10\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0"
            );
            assert_eq!(end.len(), 5 + 8 + 16);
            assert_eq!(
                (number(&end, 13, 8), number(&end, 21, 8)),
                (size + 15, size)
            );
            assert_eq!((number(line, 4, 2), number(line, 6, 2)), (45, 45));
            assert_eq!(number(line, 20, 8), u64::MAX);
            assert_eq!(number(line, 30, 2), 20);
            assert_eq!(&line[46..51], b"a\x01\0\x10\0");
            // The size comes first here, and the packed size in every other place.
            assert_eq!(
                (number(line, 51, 8), number(line, 59, 8)),
                (size, size + 15)
            );
            assert_eq!(line.len(), 67);
        } else {
            assert_eq!(number(&header, 4, 2), 20);
            assert_eq!(number(&header, 18, 8), 0);
            assert_eq!(header.len(), 31);
            assert_eq!(end.len(), 5 + 8 + 8);
            assert_eq!(
                (number(&end, 13, 4), number(&end, 17, 4)),
                (size + 15, size)
            );
            assert_eq!(
                (number(line, 20, 4), number(line, 24, 4)),
                (size + 15, size)
            );
            assert_eq!(line.len(), 47);
        }
        assert_eq!(
            archive.written,
            count(header.len()) + size + 10 + count(end.len())
        );
    }
}

/// The header of an entry that was announced as small has four bytes for what comes after it.
#[test]
fn an_entry_that_outgrows_its_header_is_an_error() {
    let end = |packed: u64, announced: u64| {
        let mut archive = ZipWriter::new(NOON);
        let (mut entry, _header) = archive.begin(name("a"), announced);
        entry.packed = packed - 5;
        entry.end().map(|_bytes| ())
    };
    assert_eq!(end(0xFFFF_FFFE, 0), Ok(()));
    assert_eq!(end(0xFFFF_FFFF, 0), Err(TooLarge));
    assert_eq!(end(0x1_0000_0000, 0), Err(TooLarge));
    assert_eq!(end(0x1_0000_0000, LARGE), Ok(()));
    assert_eq!(
        TooLarge.to_string(),
        "an entry of the archive is larger than was announced"
    );
}

/// Past 4 GiB only the place of an entry needs eight bytes, and the end of the archive says where the directory is.
#[test]
fn an_archive_past_four_gigabytes_has_wide_places() {
    for (offset, wide) in [(0xFFFF_FFFE_u64, false), (0xFFFF_FFFF, true)] {
        let mut archive = ZipWriter::new(NOON);
        archive.written = offset;
        let (entry, _header) = archive.begin(name("a"), 0);
        let _end = entry.end().unwrap();
        let line = &archive.directory;
        assert_eq!(number(line, 24, 4), 0);
        assert_eq!(number(line, 42, 4), offset);
        if wide {
            assert_eq!(number(line, 6, 2), 45);
            assert_eq!(&line[46..51], b"a\x01\0\x08\0");
            assert_eq!(number(line, 51, 8), offset);
        } else {
            assert_eq!(number(line, 6, 2), 20);
            assert_eq!(line.len(), 47);
        }
    }
}

#[test]
fn the_end_is_wide_when_a_number_does_not_fit() {
    let end = |start: u64, entries: u64, directory: usize| {
        let mut archive = ZipWriter::new(NOON);
        archive.written = start;
        archive.entries = entries;
        archive.directory = vec![0; directory];
        archive.finish("")
    };
    for (start, entries) in [(0xFFFF_FFFE, 1), (0, 0xFFFE)] {
        let end = end(start, entries, 3);
        assert_eq!(end.len(), 3 + 22);
        assert_eq!(
            (number(&end, 11, 2), number(&end, 13, 2)),
            (entries, entries)
        );
        assert_eq!((number(&end, 15, 4), number(&end, 19, 4)), (3, start));
    }
    for (start, entries) in [
        (0xFFFF_FFFF, 1),
        (0x1_0000_0000, 1),
        (0, 0xFFFF),
        (0, 0x1_0000),
    ] {
        let end = end(start, entries, 3);
        assert_eq!(end.len(), 3 + 56 + 20 + 22);
        assert_eq!(&end[3..7], b"PK\x06\x06");
        assert_eq!(number(&end, 7, 8), 44);
        assert_eq!((number(&end, 15, 2), number(&end, 17, 2)), (45, 45));
        assert_eq!(number(&end, 19, 8), 0);
        assert_eq!(
            (number(&end, 27, 8), number(&end, 35, 8)),
            (entries, entries)
        );
        assert_eq!((number(&end, 43, 8), number(&end, 51, 8)), (3, start));
        assert_eq!(&end[59..63], b"PK\x06\x07");
        assert_eq!((number(&end, 63, 4), number(&end, 75, 4)), (0, 1));
        assert_eq!(number(&end, 67, 8), start + 3);
        let few = entries.min(0xFFFF);
        assert_eq!((number(&end, 87, 2), number(&end, 89, 2)), (few, few));
        assert_eq!(
            (number(&end, 91, 4), number(&end, 95, 4)),
            (3, start.min(0xFFFF_FFFF))
        );
    }
}

#[test]
fn a_comment_that_is_too_long_is_cut_between_two_characters() {
    let comment = "é".repeat(0x8000);
    let end = ZipWriter::new(NOON).finish(&comment);
    assert_eq!(number(&end, 20, 2), 0xFFFE);
    assert_eq!(end.len(), 22 + 0xFFFE);
}

/// What the caller reserves for a line of the directory is enough for the longest one.
#[test]
fn a_line_is_never_longer_than_was_said() {
    let mut archive = ZipWriter::new(NOON);
    assert_eq!(archive.directory_bytes(), 0);
    archive.written = u64::from(u32::MAX);
    let (entry, _header) = archive.begin(name("abc"), LARGE);
    let _end = entry.end().unwrap();
    assert_eq!(archive.directory_bytes(), ZipWriter::line_bytes(3));
    assert_eq!(ZipWriter::line_bytes(3), 77);
}

/// The directory is what an archive has in memory, and that is counted: with room made for it, it never takes more.
#[test]
fn a_directory_with_room_made_for_it_does_not_grow() {
    let mut archive = ZipWriter::new(NOON);
    assert_eq!(
        (archive.directory_bytes(), archive.directory_bytes_with(0)),
        (0, 0)
    );
    let lines = 100 * ZipWriter::line_bytes(3);
    assert_eq!(archive.directory_bytes_with(lines), lines);
    archive.reserve(lines);
    assert_eq!(archive.directory_bytes(), lines);
    for _ in 0..100 {
        let (entry, _header) = archive.begin(name("a/b"), 0);
        let _end = entry.end().unwrap();
    }
    assert_eq!(archive.directory_bytes(), lines);
    // The lines were shorter than they could be, and the rest counts for the next ones.
    let written = 100 * (46 + 3);
    assert_eq!(archive.directory_bytes_with(0), lines);
    assert_eq!(archive.directory_bytes_with(lines - written), lines);
    assert_eq!(archive.directory_bytes_with(lines - written + 1), lines + 1);
    let end = archive.finish("why");
    assert_eq!(end.len(), written + 22 + 3);
    assert!(
        end.capacity() <= lines.max(written + 98 + 3),
        "{}",
        end.capacity()
    );
}

#[test]
fn a_name_is_made_of_checked_paths() {
    let path = |text: &str| SafeRelPath::parse(text).unwrap();
    let name = EntryName::in_folder(&path("sites/a"), &path("b/c.txt"));
    assert_eq!(name.as_str(), "sites/a/b/c.txt");
    assert_eq!(name.length(), 15);
}

#[test]
fn times_are_those_of_ms_dos() {
    let of = |date, time| {
        let DosTime { date, time } = DosTime::new(date, time);
        (date, time)
    };
    assert_eq!(of((1980, 1, 1), (0, 0, 0)), (0x0021, 0));
    assert_eq!(
        of((2026, 12, 24), (18, 30, 5)),
        ((46 << 9) | (12 << 5) | 0x18, (18 << 11) | (30 << 5) | 2)
    );
    assert_eq!(of((2107, 12, 31), (23, 59, 59)), (0xFF9F, 0xBF7D));
    for (date, time) in [
        ((1979, 12, 31), (0, 0, 0)),
        ((2108, 1, 1), (0, 0, 0)),
        ((i32::MIN, 1, 1), (0, 0, 0)),
        ((2026, 0, 1), (1, 1, 1)),
        ((2026, 13, 1), (1, 1, 1)),
        ((2026, 1, 0), (1, 1, 1)),
        ((2026, 1, 32), (1, 1, 1)),
        ((2026, 1, 1), (24, 1, 1)),
        ((2026, 1, 1), (1, 60, 1)),
        ((2026, 1, 1), (1, 1, 60)),
    ] {
        assert_eq!(DosTime::new(date, time), DosTime::EARLIEST);
    }
}
