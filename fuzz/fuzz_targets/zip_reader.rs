//! Reads archives with the reader of uploads (`stuffcloud_core::unzip`): any bytes, and well-formed archives with entries, names and
//! one wrong byte from the input, because no fuzzer finds a checksum. Fails on a panic and when
//!
//! - the size of the pieces that come in and go out changes what comes out, or which entry is at fault;
//! - more comes out than the ratio allows, or a path that a site cannot have;
//! - an archive that is taken says something else to a reader that begins at its end, as most programs do: the two would see
//!   different files.
#![no_main]

#[path = "../../crates/core/tests/crafted/mod.rs"]
#[expect(dead_code, reason = "the tests of the reader use the rest of it")]
mod crafted;
#[path = "../../crates/core/tests/crafted/drive.rs"]
#[expect(dead_code, reason = "the tests of the reader use the rest of it")]
mod drive;

use crafted::{END, Entry, LINE, LINK, WIDE_END};
use drive::{Unpacked, WIDE, blame, read, read_in};
use libfuzzer_sys::fuzz_target;
use miniz_oxide::inflate::decompress_to_vec;
use stuffcloud_core::path::SafeRelPath;
use stuffcloud_core::unzip::{FREE_BYTES, MAX_RATIO};

/// Takes up to `length` bytes from the front.
fn take<'a>(input: &mut &'a [u8], length: usize) -> &'a [u8] {
    let (taken, rest) = input.split_at(length.min(input.len()));
    *input = rest;
    taken
}

fn byte(input: &mut &[u8]) -> u8 {
    take(input, 1).first().copied().unwrap_or_default()
}

fn index(input: &mut &[u8]) -> usize {
    usize::from(u16::from_le_bytes([byte(input), byte(input)]))
}

/// An archive that fits together but for one byte.
fn build(mut input: &[u8]) -> Vec<u8> {
    let input = &mut input;
    let (at, by) = (index(input), byte(input));
    let mut entries = Vec::new();
    while !input.is_empty() && entries.len() < 20 {
        let way = byte(input);
        let (name, content) = (usize::from(byte(input) % 40), usize::from(byte(input)));
        let name = String::from_utf8_lossy(take(input, name)).into_owned();
        let content = take(input, content).repeat(usize::from(way >> 5) * 40 + 1);
        let entry = match way & 3 {
            0 => Entry::stored(&name, &content),
            1 => Entry::packed(&name, &content),
            2 => Entry::packed(&name, &content).later(),
            _ => Entry::packed(&name, &content).later_wide(),
        };
        entries.push(entry.with(|entry| {
            if way & 28 == 28 {
                entry.mode = LINK;
            }
        }));
    }
    let mut archive = crafted::archive(&entries);
    if let Some(wrong) = archive.get_mut(at) {
        *wrong ^= by;
    }
    archive
}

fn number(bytes: &[u8], at: usize, length: usize) -> usize {
    bytes[at..at + length]
        .iter()
        .rev()
        .fold(0, |number, &byte| (number << 8) | usize::from(byte))
}

/// Every entry as a program sees it that looks for the end first and believes the directory: name and content.
fn from_the_end(archive: &[u8]) -> Vec<(Vec<u8>, Vec<u8>)> {
    let mark = |mark: u32| {
        let mark = mark.to_le_bytes();
        archive.windows(4).rposition(|bytes| bytes == mark)
    };
    let end = mark(END).expect("an archive has an end");
    let (mut count, mut line) = (number(archive, end + 10, 2), number(archive, end + 16, 4));
    if count == 0xFFFF || line == 0xFFFF_FFFF {
        let wide = mark(WIDE_END).expect("the numbers are in the ZIP64 end");
        (count, line) = (number(archive, wide + 32, 8), number(archive, wide + 48, 8));
    }
    (0..count)
        .map(|_line| {
            assert_eq!(number(archive, line, 4), usize::try_from(LINE).unwrap());
            let [name, extra, comment] = [28, 30, 32].map(|at| number(archive, line + at, 2));
            let mut wide = line + 46 + name;
            let title = archive[line + 46..wide].to_vec();
            let [mut packed, mut size, mut entry] =
                [20, 24, 42].map(|at| number(archive, line + at, 4));
            // The numbers that have no place in four bytes are in the field with the number 1, in this order.
            let fields_end = wide + extra;
            while wide < fields_end {
                let (kind, length) = (number(archive, wide, 2), number(archive, wide + 2, 2));
                let mut at = wide + 4;
                if kind == 1 {
                    for known in [&mut size, &mut packed, &mut entry] {
                        if *known == 0xFFFF_FFFF {
                            *known = number(archive, at, 8);
                            at += 8;
                        }
                    }
                }
                wide += 4 + length;
            }
            let start =
                entry + 30 + number(archive, entry + 26, 2) + number(archive, entry + 28, 2);
            let content = &archive[start..start + packed];
            let content = match number(archive, line + 10, 2) {
                0 => content.to_vec(),
                _ => decompress_to_vec(content).expect("the content is packed"),
            };
            assert_eq!(content.len(), size);
            line = fields_end + comment;
            (title, content)
        })
        .collect()
}

fuzz_target!(|data: &[u8]| {
    let mut data = data;
    let way = byte(&mut data);
    let archive = if way & 1 == 0 {
        data.to_vec()
    } else {
        build(data)
    };
    let result = read(&archive);
    let pieces = [(1, 1), (7, 65_536), (65_536, 13), (100, 100)][usize::from(way >> 1 & 3)];
    // What packs very well would take long in steps of a byte.
    let small = result.as_ref().map_or(0, |unpacked| {
        unpacked
            .files
            .iter()
            .map(|(_name, content)| content.len())
            .sum()
    }) < 100_000;
    if small {
        assert_eq!(
            blame(read_in(&archive, pieces, WIDE)),
            blame(result.clone())
        );
    }
    let Ok(Unpacked {
        files, left_out, ..
    }) = result
    else {
        return;
    };
    let size: usize = files.iter().map(|(_name, content)| content.len()).sum();
    let most = FREE_BYTES + MAX_RATIO * u64::try_from(archive.len()).unwrap();
    assert!(u64::try_from(size).unwrap() <= most);
    let mut others = from_the_end(&archive).into_iter();
    let mut missing = 0;
    for (name, content) in &files {
        assert_eq!(SafeRelPath::parse(name).expect("a path").as_str(), name);
        // Directories and what is left out lie between the files, and nothing else.
        loop {
            let (title, other) = others.next().expect("the file is in the directory");
            // A path is in the normal form of Unicode, whatever the archive has.
            let path = std::str::from_utf8(&title)
                .ok()
                .and_then(|title| SafeRelPath::parse(title).ok());
            if path.is_some_and(|path| path.as_str() == name) && other == *content {
                break;
            }
            missing += u64::from(!title.ends_with(b"/"));
        }
    }
    missing += others
        .filter(|(title, _content)| !title.ends_with(b"/"))
        .map(|_| 1)
        .sum::<u64>();
    assert_eq!(missing, left_out.files);
});
