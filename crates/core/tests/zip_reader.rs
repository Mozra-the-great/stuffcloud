//! Tests of `stuffcloud_core::unzip`: archives that somebody made to get something past it, one for each rule, and the ones that
//! ordinary programs write.

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "test code: a panic is a failed test, and the helpers outside #[test] functions are test code too"
)]

#[path = "crafted/mod.rs"]
mod crafted;
#[path = "crafted/drive.rs"]
mod drive;

use crafted::{
    DESCRIPTOR, End, Entry, FOLDER, LINK, PLAIN, Parts, Said, WideEnd, archive, crc32, descriptor,
    field, parts, site, wide_descriptor, wide_field,
};
use drive::{Unpacked, WIDE, blame, read, read_in};
use stuffcloud_core::hosting::SiteClass;
use stuffcloud_core::path::{MAX_PATH_BYTES, PathError, SafeRelPath};
use stuffcloud_core::unzip::{
    ArchiveFault, BYTES_PER_BLOCK, Event, FREE_BLOCKS, FREE_BYTES, Kept, LeftOut,
    MAX_LEFT_OUT_NAMES, MAX_NAME_BYTES, Reason, Refused, ZipLimits, ZipReader,
};

/// The sizes of the pieces that an archive is read in after it was read at once. Miri needs seconds for each time, and there is no other code to see
/// for it with the others: the first cuts what comes in and what goes out.
fn few_under_miri(sizes: &[(usize, usize)]) -> &[(usize, usize)] {
    if cfg!(miri) { &sizes[..1] } else { sizes }
}

/// The entry and the reason of a refusal, whatever the size of the pieces.
fn refused(archive: &[u8]) -> (Option<String>, Reason) {
    let refusal = read(archive).unwrap_err();
    for &sizes in few_under_miri(&[(7, 3), (1, 1), (1, 65_536)]) {
        assert_eq!(
            read_in(archive, sizes, WIDE).unwrap_err(),
            refusal,
            "{sizes:?}"
        );
    }
    (refusal.entry, refusal.reason)
}

/// The reason why an archive with a page and this entry is refused; the entry has to be named.
fn at_fault(entry: Entry) -> Reason {
    let name = String::from_utf8_lossy(&entry.header.name).into_owned();
    let (entry, reason) = refused(&site([entry]));
    assert_eq!(entry, Some(name));
    reason
}

fn good(archive: &[u8]) -> Unpacked {
    let unpacked = read(archive).unwrap();
    for &sizes in few_under_miri(&[(5, 2), (1, 1), (1, 65_536), (65_536, 1)]) {
        assert_eq!(
            read_in(archive, sizes, WIDE).unwrap(),
            unpacked,
            "{sizes:?}"
        );
    }
    unpacked
}

fn names(unpacked: &Unpacked) -> Vec<&str> {
    unpacked
        .files
        .iter()
        .map(|(name, _content)| name.as_str())
        .collect()
}

#[test]
fn files_come_out_as_they_went_in() {
    let long: Vec<u8> = (0..12_000_u32)
        .flat_map(|n| (n / 7).to_le_bytes())
        .collect();
    let unpacked = good(&archive(&[
        Entry::stored("index.html", b"page"),
        Entry::folder("css/"),
        Entry::packed("css/site.css", &long),
        Entry::stored("empty", b""),
        Entry::packed("also-empty", b""),
        Entry::packed("later.txt", b"later").later(),
        Entry::packed("wide.txt", b"wide").later_wide(),
        // An archive in the archive is a file.
        Entry::stored("more.zip", &archive(&[Entry::stored("../x", b"no")])),
    ]));
    assert_eq!(
        names(&unpacked),
        [
            "index.html",
            "css/site.css",
            "empty",
            "also-empty",
            "later.txt",
            "wide.txt",
            "more.zip"
        ]
    );
    let content = |index: usize| unpacked.files[index].1.as_slice();
    assert_eq!(content(0), b"page");
    assert_eq!(content(1), long);
    assert_eq!((content(2), content(3)), (&b""[..], &b""[..]));
    assert_eq!((content(4), content(5)), (&b"later"[..], &b"wide"[..]));
    assert_eq!(unpacked.left_out, LeftOut::default());
    assert_eq!(unpacked.folder, Ok(None));
}

#[test]
fn a_stored_file_may_say_its_size_before_and_after() {
    // As libarchive writes it, and an empty one.
    let later = |name, data: &[u8]| {
        Entry::stored(name, data).with(|entry| {
            let (packed, size) = (entry.header.packed, entry.header.size);
            *entry = entry.clone().later();
            (entry.header.packed, entry.header.size) = (packed, size);
        })
    };
    let unpacked = good(&site([later("a", b"content"), later("b", b"")]));
    assert_eq!(unpacked.files[1].1, b"content");
    assert_eq!(unpacked.files[2].1, b"");
}

#[test]
fn a_name_that_leaves_the_site_is_refused() {
    let cases = [
        ("../evil", PathError::DotComponent),
        ("a/../../evil", PathError::DotComponent),
        ("./a", PathError::DotComponent),
        ("/etc/passwd", PathError::Absolute),
        ("//server/share", PathError::Absolute),
        ("..\\evil", PathError::ForbiddenChar('\\')),
        ("C:/evil", PathError::ForbiddenChar(':')),
        ("a//b", PathError::EmptyComponent),
        ("", PathError::Empty),
        ("a\0b", PathError::ControlChar),
        (".env", PathError::HiddenComponent),
        (".git/config", PathError::HiddenComponent),
        (".well-known/acme-challenge/x", PathError::HiddenComponent),
        ("con.txt", PathError::WindowsDeviceName),
        ("a\u{202e}b", PathError::InvisibleChar('\u{202e}')),
        // Directories too, and what would be left out.
        ("../", PathError::DotComponent),
        ("a//", PathError::EmptyComponent),
        ("/", PathError::Empty),
        ("__MACOSX/../../evil", PathError::DotComponent),
        ("/__MACOSX/x", PathError::Absolute),
        ("__MACOSX/.git/x", PathError::HiddenComponent),
        ("../.DS_Store", PathError::DotComponent),
        ("._a\\b", PathError::ForbiddenChar('\\')),
    ];
    for (name, error) in cases {
        assert_eq!(
            at_fault(Entry::stored(name, b"")),
            Reason::Path(error),
            "{name:?}"
        );
    }
}

#[test]
fn a_name_has_a_longest_length() {
    let folder = format!("{}/", "a".repeat(127));
    let longest = format!("{}{}", folder.repeat(7), "b".repeat(128));
    assert_eq!(longest.len(), MAX_PATH_BYTES);
    assert_eq!(
        names(&good(&site([Entry::stored(&longest, b"")])))[1],
        longest
    );
    // The slash at its end is on top of that.
    let _good = good(&site([Entry::folder(&format!("{longest}/"))]));
    let shown = |name: &str| Some(format!("{}…", name.chars().take(200).collect::<String>()));
    for name in [format!("{longest}c"), format!("{longest}c/")] {
        let (entry, reason) = refused(&site([Entry::stored(&name, b"")]));
        assert_eq!(
            (entry, reason),
            (shown(&name), Reason::Path(PathError::TooLong))
        );
    }
}

#[test]
fn a_long_name_is_cut_between_characters() {
    // 1 + 199 bytes and half of the next character.
    let name = format!("/{}", "ä".repeat(150));
    let (entry, _reason) = refused(&site([Entry::stored(&name, b"")]));
    assert_eq!(entry, Some(format!("/{}…", "ä".repeat(99))));
    let name = format!("/{}", "a".repeat(199));
    assert_eq!(refused(&site([Entry::stored(&name, b"")])).0, Some(name));
}

#[test]
fn a_name_is_utf_8_whatever_the_flag_says() {
    let latin = Entry::named(b"\xFCber.html", b"");
    assert_eq!(at_fault(latin), Reason::NotUtf8);
    // macOS does not set the flag.
    let plain = Entry::stored("über.html", b"").both(|said| said.flags = 0);
    assert_eq!(names(&good(&site([plain])))[1], "über.html");
    // The name comes out in NFC, so two spellings of it are one name for the store.
    let spelled = Entry::stored("cafe\u{301}.html", b"");
    assert_eq!(names(&good(&site([spelled])))[1], "café.html");
}

#[test]
fn an_entry_has_one_name() {
    let mut second = vec![1];
    second.extend([0; 4]);
    let field_with = |name: &[u8]| field(0x7075, &[&second[..], name].concat());
    let same = Entry::stored("a.txt", b"").both(|said| said.extra = field_with(b"a.txt"));
    let _good = good(&site([same]));
    let other = field_with(b"../a.txt");
    let (first, last) = (other.clone(), other);
    let entry = Entry::stored("a.txt", b"");
    let header = entry.clone().with(|entry| entry.header.extra = first);
    assert_eq!(at_fault(header), Reason::SecondName);
    let line = entry.clone().with(|entry| entry.line.extra = last);
    assert_eq!(at_fault(line), Reason::SecondName);
    let short = entry.with(|entry| entry.header.extra = field(0x7075, &[1, 0, 0, 0]));
    assert_eq!(at_fault(short), Reason::Malformed);
}

#[test]
fn only_files_and_directories_are_taken() {
    let entry = || Entry::stored("a", b"/etc/passwd");
    let with_mode = |mode| at_fault(entry().with(|entry| entry.mode = mode));
    assert_eq!(with_mode(LINK), Reason::Link);
    for special in [0o020_666, 0o060_660, 0o010_644, 0o140_755] {
        assert_eq!(with_mode(special), Reason::Special, "{special:o}");
    }
    assert_eq!(with_mode(FOLDER), Reason::FileOrDirectory);
    // No mode, a plain one, and one with every other bit.
    for mode in [0, PLAIN, 0o107_777] {
        let _good = good(&site([entry().with(|entry| entry.mode = mode)]));
    }
    let _good = good(&site(
        [Entry::folder("a/").with(|entry| entry.mode = PLAIN)],
    ));
    let link = Entry::folder("a/").with(|entry| entry.mode = LINK);
    assert_eq!(at_fault(link), Reason::Link);
}

#[test]
fn a_link_in_an_extra_field_is_a_link() {
    let target = b"/etc/passwd";
    let owner = [0_u8; 12];
    // PKWARE Unix: times, user and group, then the target of a hard or a symbolic link.
    let unix = |tail: &[u8]| field(0x000D, &[&owner[..], tail].concat());
    // ASi: a checksum, the mode, the length of the target, user and group, then the target.
    let asi = |mode: u16, length: u32, tail: &[u8]| {
        let mut content = vec![0; 4];
        content.extend(mode.to_le_bytes());
        content.extend(length.to_le_bytes());
        content.extend([0; 4]);
        content.extend(tail);
        field(0x756E, &content)
    };
    let entry = Entry::stored("a", b"");
    for harmless in [
        unix(b""),
        asi(PLAIN, 0, b""),
        field(0x5455, &[1, 2, 3, 4, 5]),
        vec![0; 3],
    ] {
        let _good = good(&site([entry
            .clone()
            .both(|said| said.extra.clone_from(&harmless))]));
    }
    for (link, reason) in [
        (unix(target), Reason::Link),
        (unix(b"x"), Reason::Link),
        (asi(PLAIN, 11, target), Reason::Link),
        (asi(LINK, 0, b""), Reason::Link),
        (asi(0o020_666, 0, b""), Reason::Special),
        (field(0x756E, &[0; 9]), Reason::Malformed),
        // Longer than the fields are.
        (vec![0x55, 0x54, 9, 0, 1], Reason::Malformed),
    ] {
        let header = entry
            .clone()
            .with(|entry| entry.header.extra.clone_from(&link));
        assert_eq!(at_fault(header), reason);
        let line = entry
            .clone()
            .with(|entry| entry.line.extra.clone_from(&link));
        assert_eq!(at_fault(line), reason);
    }
}

#[test]
fn encryption_and_other_methods_are_refused() {
    for flag in [1, 1 << 6, 1 << 13] {
        let both = Entry::stored("a", b"x").both(|said| said.flags |= flag);
        assert_eq!(at_fault(both), Reason::Encrypted, "{flag}");
        let line = Entry::stored("a", b"x").with(|entry| entry.line.flags |= flag);
        assert_eq!(at_fault(line), Reason::Encrypted, "{flag}");
    }
    let method = |method| at_fault(Entry::stored("a", b"x").both(|said| said.method = method));
    assert_eq!(method(99), Reason::Encrypted);
    for other in [1, 9, 12, 14, 93, 95, 98] {
        assert_eq!(method(other), Reason::Method(other));
    }
    let patch = Entry::stored("a", b"x").both(|said| said.flags |= 1 << 5);
    assert_eq!(at_fault(patch), Reason::Patch);
    // How well it was packed, says bit 1 and 2.
    let _good = good(&site([
        Entry::packed("a", b"x").both(|said| said.flags |= 6)
    ]));
}

#[test]
fn a_size_that_lies_is_refused() {
    let data = b"four and more";
    for entry in [Entry::stored("a", data), Entry::packed("a", data)] {
        let changes: [fn(&mut Said); 3] = [
            |said| said.size += 1,
            |said| said.size -= 1,
            |said| said.size = 0,
        ];
        for change in changes {
            assert_eq!(at_fault(entry.clone().both(change)), Reason::Size);
        }
        assert_eq!(
            at_fault(entry.clone().both(|said| said.crc ^= 1)),
            Reason::Checksum
        );
    }
    let packed = Entry::packed("a", data);
    let changes: [fn(&mut Said); 3] = [
        |said| said.packed += 1,
        |said| said.packed -= 1,
        |said| said.packed = 0,
    ];
    for change in changes {
        assert_eq!(at_fault(packed.clone().both(change)), Reason::Size);
    }
    // Where numbers follow, those in the header may be zero and nothing else.
    let changes: [fn(&mut Said); 2] = [
        |said| said.size = 1,
        |said| {
            said.packed = 1;
        },
    ];
    for change in changes {
        let entry = packed
            .clone()
            .later()
            .with(|entry| change(&mut entry.header));
        assert_eq!(at_fault(entry), Reason::Size);
    }
    let checksum = packed.clone().later().with(|entry| entry.header.crc = 1);
    assert_eq!(at_fault(checksum), Reason::Checksum);
    let right = packed.clone().with(|entry| {
        let header = entry.header.clone();
        *entry = entry.clone().later();
        entry.header = Said {
            flags: entry.header.flags,
            ..header
        };
    });
    let _good = good(&site([right]));
}

#[test]
fn the_numbers_after_the_content_are_compared() {
    let data = b"some content";
    let entry = Entry::packed("a", data).later();
    let (crc, packed) = (entry.line.crc, entry.line.packed);
    let after = |descriptor| at_fault(entry.clone().with(|entry| entry.descriptor = descriptor));
    assert_eq!(after(descriptor(crc ^ 1, packed, 12)), Reason::Checksum);
    assert_eq!(after(descriptor(crc, packed + 1, 12)), Reason::Size);
    assert_eq!(after(descriptor(crc, packed, 13)), Reason::Size);
    // Without its mark.
    let bare = descriptor(crc, packed, 12)[4..].to_vec();
    assert_eq!(after([bare, vec![0; 4]].concat()), Reason::Malformed);
    // Eight bytes that the header has not announced: the rest of them stands where a record has to be.
    let wide = entry
        .clone()
        .with(|entry| entry.descriptor = wide_descriptor(crc, packed.into(), 12));
    assert_eq!(at_fault(wide), Reason::Size);
    let wide = Entry::packed("a", data).later_wide();
    let short = wide
        .clone()
        .with(|entry| entry.descriptor = descriptor(crc, packed, 12));
    assert_eq!(at_fault(short), Reason::Size);
    let zeros =
        wide.with(|entry| entry.descriptor = wide_descriptor(crc, packed.into(), (1 << 32) + 12));
    assert_eq!(at_fault(zeros), Reason::Size);
}

#[test]
fn a_stored_file_needs_its_size() {
    assert_eq!(
        at_fault(Entry::stored("a", b"content").later()),
        Reason::NoSize
    );
    // Content that looks like its own end and like the next entry.
    let hidden = Entry::stored("evil", b"x");
    let mut content = descriptor(0, 0, 0);
    content.extend(parts(&[hidden]).entries);
    let entry = Entry::stored("a", &content).later();
    let (_entry, reason) = refused(&site([entry]));
    assert!(
        matches!(reason, Reason::NoRecord | Reason::Directory),
        "{reason:?}"
    );
}

#[test]
fn damaged_content_is_refused() {
    // A block of the kind that does not exist, and a match that points before the beginning.
    for content in [vec![0b111], vec![0xFF; 40]] {
        let entry = Entry::packed("a", b"").with(|entry| {
            let packed = u32::try_from(content.len()).unwrap();
            entry.header.packed = packed;
            entry.line.packed = packed;
            entry.content = content;
        });
        assert_eq!(at_fault(entry), Reason::Content);
    }
}

#[test]
fn a_directory_has_no_content() {
    assert_eq!(
        at_fault(Entry::stored("a/", b"x")),
        Reason::DirectoryWithContent
    );
    assert_eq!(
        at_fault(Entry::packed("a/", b"x").later()),
        Reason::DirectoryWithContent
    );
    // As Java writes one: packed, and nothing in it.
    let unpacked = good(&site([Entry::packed("a/", b"").later()]));
    assert_eq!(names(&unpacked), ["index.html"]);
}

#[test]
fn wide_numbers_are_read_where_the_short_ones_say_so() {
    let entry = Entry::packed("a", b"content");
    let (packed, size) = (u64::from(entry.header.packed), u64::from(entry.header.size));
    let wide = |header: &[u64], line: &[u64], marked: fn(&mut Said)| {
        let (header, line) = (wide_field(header), wide_field(line));
        entry.clone().both(marked).with(|entry| {
            entry.header.extra = header;
            entry.line.extra = line;
        })
    };
    let all: fn(&mut Said) = |said| (said.packed, said.size) = (u32::MAX, u32::MAX);
    let _good = good(&site([wide(&[size, packed], &[size, packed], all)]));
    // Only the size, and a number that nobody asks for.
    let one: fn(&mut Said) = |said| said.size = u32::MAX;
    let _good = good(&site([wide(&[size], &[size, 99], one)]));
    let none: fn(&mut Said) = |_said| {};
    let _good = good(&site([wide(&[7, 7], &[7, 7], none)]));

    assert_eq!(
        at_fault(wide(&[size, packed + 1], &[size, packed], all)),
        Reason::Size
    );
    assert_eq!(
        at_fault(wide(&[size + (1 << 32), packed], &[size, packed], all)),
        Reason::Size
    );
    assert_eq!(
        at_fault(wide(&[size, packed], &[size, packed + 1], all)),
        Reason::Directory
    );
    assert_eq!(
        at_fault(wide(&[size, packed], &[size + 1, packed], all)),
        Reason::Directory
    );
    assert_eq!(
        at_fault(wide(&[size], &[size, packed], all)),
        Reason::Malformed
    );
    assert_eq!(
        at_fault(wide(&[size, packed], &[size], all)),
        Reason::Malformed
    );
    assert_eq!(at_fault(entry.clone().both(all)), Reason::Malformed);
    let twice = entry
        .clone()
        .with(|entry| entry.header.extra = wide_field(&[1]).repeat(2));
    assert_eq!(at_fault(twice), Reason::Malformed);

    // Where it begins, as a wide number.
    let first = Entry::stored("index.html", b"");
    let offset = u64::try_from(parts(std::slice::from_ref(&first)).entries.len()).unwrap();
    let at = |offset| {
        entry.clone().with(|entry| {
            entry.offset = Some(u32::MAX);
            entry.line.extra = wide_field(&[offset]);
        })
    };
    let _good = good(&archive(&[first.clone(), at(offset)]));
    let (name, reason) = refused(&archive(&[first, at(offset + 1)]));
    assert_eq!((name.as_deref(), reason), (Some("a"), Reason::Directory));
}

#[test]
fn the_directory_has_the_same_entries() {
    let entry = Entry::packed("a", b"content");
    let changes: [fn(&mut Entry); 8] = [
        |entry| entry.line.name = b"b".to_vec(),
        |entry| entry.line.name = b"A".to_vec(),
        |entry| entry.line.method = 0,
        |entry| entry.line.crc ^= 1,
        |entry| entry.line.packed += 1,
        |entry| entry.line.size += 1,
        |entry| entry.offset = Some(0),
        |entry| entry.disk = 1,
    ];
    for change in changes {
        assert_eq!(at_fault(entry.clone().with(change)), Reason::Directory);
    }
    // Times and comments say nothing about the content.
    let comment = entry
        .clone()
        .with(|entry| entry.comment = b"by hand".to_vec());
    let _good = good(&site([
        comment,
        entry
            .clone()
            .with(|entry| entry.disk = u16::MAX)
            .both(|said| said.name = b"b".to_vec()),
    ]));

    let two = [Entry::stored("index.html", b""), entry];
    let mut whole = parts(&two);
    let one = parts(&two[..1]);
    let rest = whole.directory.split_off(one.directory.len());
    let with = |directory: Vec<u8>, count| {
        let parts = Parts {
            directory,
            count,
            ..whole.clone()
        };
        let end = End::of(&parts).bytes();
        [parts.entries, parts.directory, end].concat()
    };
    let first = whole.directory.clone();
    let _good = good(&with([first.clone(), rest.clone()].concat(), 2));
    // One that nobody would see, one that is not there, and another order.
    assert_eq!(refused(&with(first.clone(), 1)).1, Reason::Directory);
    assert_eq!(refused(&with(first.clone(), 2)).1, Reason::Directory);
    assert_eq!(
        refused(&with(
            [first.clone(), rest.clone(), rest.clone()].concat(),
            3
        ))
        .1,
        Reason::Directory
    );
    assert_eq!(
        refused(&with([rest, first].concat(), 2)).1,
        Reason::Directory
    );
}

#[test]
fn nothing_lies_beside_the_entries() {
    let entries = [
        Entry::stored("index.html", b"page"),
        Entry::packed("a", b"content"),
    ];
    let plain = archive(&entries);
    let _good = good(&plain);
    // A program that unpacks itself, a picture that is an archive too, and a mark of the first of several disks.
    for before in [
        &b"MZ"[..],
        b"\x89PNG\r\n\x1a\n",
        b"PK00",
        b"PK\x07\x08",
        b"\0",
    ] {
        assert_eq!(
            refused(&[before, &plain].concat()),
            (None, Reason::NoRecord)
        );
    }
    let mut gap = entries.clone();
    gap[0].gap = b"hidden".to_vec();
    assert_eq!(refused(&archive(&gap)), (None, Reason::NoRecord));
    let mut gap = entries.clone();
    gap[1].gap = b"PK".to_vec();
    assert_eq!(refused(&archive(&gap)), (None, Reason::NoRecord));
    // An entry that nothing at the end names.
    let mut gap = entries.clone();
    gap[1].gap = parts(&[Entry::stored("hidden", b"x")]).entries;
    assert_eq!(refused(&archive(&gap)).1, Reason::Directory);

    assert_eq!(
        refused(&[&plain[..], b"x"].concat()),
        (None, Reason::AfterTheEnd)
    );
    // Two archives one after the other, and an entry between directory and end.
    assert_eq!(
        refused(&[&plain[..], &plain].concat()),
        (None, Reason::AfterTheEnd)
    );
    let whole = parts(&entries);
    let end = End::of(&whole).bytes();
    let between = [whole.entries.clone(), whole.directory, whole.entries, end].concat();
    assert_eq!(refused(&between), (None, Reason::Directory));
}

#[test]
fn entries_that_overlap_are_refused() {
    // The bomb of overlapping entries: many lines for one content.
    let kernel = Entry::packed("index.html", &[0; 10_000]);
    let whole = parts(std::slice::from_ref(&kernel));
    let mut lines = whole.directory.clone();
    for name in ["a", "b", "c"] {
        let copy = kernel.clone().both(|said| said.name = name.into());
        lines.extend(parts(&[copy.with(|entry| entry.offset = Some(0))]).directory);
    }
    let all = Parts {
        directory: lines,
        count: 4,
        ..whole
    };
    let end = End::of(&all).bytes();
    let bomb = [all.entries, all.directory, end].concat();
    assert_eq!(refused(&bomb), (None, Reason::Directory));
}

#[test]
fn there_is_one_end_and_it_is_right() {
    let entries = [Entry::stored("index.html", b""), Entry::stored("a", b"x")];
    let whole = parts(&entries);
    let with = |change: fn(&mut End)| {
        let mut end = End::of(&whole);
        change(&mut end);
        [whole.entries.clone(), whole.directory.clone(), end.bytes()].concat()
    };
    let _good = good(&with(|end| end.comment = b"a1b2c3".to_vec()));
    let changes: [fn(&mut End); 9] = [
        |end| end.disks = 1,
        |end| end.disks = 0x1_0000,
        |end| end.counts[0] = 1,
        |end| end.counts[1] = 1,
        |end| end.counts = [u16::MAX; 2],
        |end| end.size += 1,
        |end| end.size = u32::MAX,
        |end| end.offset -= 1,
        |end| end.offset = u32::MAX,
    ];
    for change in changes {
        assert_eq!(refused(&with(change)), (None, Reason::Directory));
    }
    // Who searches from the back would find this one.
    let second = |end: &mut End| {
        end.comment = archive(&[Entry::stored("evil", b"")]);
    };
    assert_eq!(refused(&with(second)), (None, Reason::SecondEnd));
    let short: fn(&mut End) = |end| end.comment = b"xPK\x05\x06".to_vec();
    assert_eq!(refused(&with(short)), (None, Reason::SecondEnd));
}

#[test]
fn a_wide_end_says_the_same() {
    let entries = [Entry::stored("index.html", b""), Entry::stored("a", b"x")];
    let whole = parts(&entries);
    let with = |change: fn(&mut WideEnd, &mut End)| {
        let (mut wide, mut end) = (WideEnd::of(&whole), End::of(&whole));
        change(&mut wide, &mut end);
        [
            whole.entries.clone(),
            whole.directory.clone(),
            wide.bytes(),
            end.bytes(),
        ]
        .concat()
    };
    let _good = good(&with(|_wide, _end| {}));
    let _good = good(&with(|_wide, end| {
        (end.counts, end.size, end.offset) = ([u16::MAX; 2], u32::MAX, u32::MAX);
    }));
    let changes: [fn(&mut WideEnd, &mut End); 14] = [
        |wide, _end| wide.length = 45,
        |wide, _end| wide.disks = 1,
        |wide, _end| wide.disks = 1 << 32,
        |wide, _end| wide.counts[0] = 3,
        |wide, _end| wide.counts[1] = 1,
        |wide, _end| wide.size += 1,
        |wide, _end| wide.offset += 1,
        |wide, _end| wide.mark = 0,
        |wide, _end| wide.disk = 1,
        |wide, _end| wide.place -= 1,
        |wide, _end| wide.total = 2,
        |_wide, end| end.counts[0] = 1,
        |_wide, end| end.size += 1,
        |_wide, end| end.offset += 1,
    ];
    for change in changes {
        assert_eq!(refused(&with(change)), (None, Reason::Directory));
    }
    // Two of them, and a line of the directory behind it.
    let wide = WideEnd::of(&whole).bytes();
    let end = End::of(&whole).bytes();
    let front = [whole.entries.clone(), whole.directory.clone()].concat();
    let twice = [&front[..], &wide, &wide, &end].concat();
    assert_eq!(refused(&twice), (None, Reason::Directory));
    let line = [&front[..], &wide, &whole.directory, &end].concat();
    assert_eq!(refused(&line), (None, Reason::Directory));
}

/// The end counts the bytes between the first line and itself as the directory, and here an entry is among them.
#[test]
fn an_entry_among_the_lines_is_refused() {
    let page = Entry::stored("index.html", b"hi");
    let hidden = Entry::stored("a", b"x");
    let first = parts(std::slice::from_ref(&page));
    let place = u32::try_from(first.entries.len() + first.directory.len()).unwrap();
    let second = parts(&[hidden.with(|entry| entry.offset = Some(place))]);
    let end = End {
        counts: [2; 2],
        size: u32::try_from(first.directory.len() + second.entries.len() + second.directory.len())
            .unwrap(),
        ..End::of(&first)
    };
    let all = [
        first.entries,
        first.directory,
        second.entries,
        second.directory,
        end.bytes(),
    ]
    .concat();
    assert_eq!(refused(&all), (None, Reason::Directory));
}

/// Each of the two would be right on its own.
#[test]
fn a_second_wide_end_is_refused() {
    let whole = parts(&[Entry::stored("index.html", b"hi")]);
    let end = End {
        counts: [u16::MAX; 2],
        size: u32::MAX,
        offset: u32::MAX,
        ..End::of(&whole)
    }
    .bytes();
    let wide = WideEnd::of(&whole);
    let first = wide.bytes();
    let front = [&whole.entries[..], &whole.directory, &first].concat();
    let _good = good(&[&front[..], &end].concat());
    let length = u64::try_from(first.len()).unwrap();
    let second = WideEnd {
        size: wide.size + length,
        place: wide.place + length,
        ..wide
    };
    let all = [&front[..], &second.bytes(), &end].concat();
    assert_eq!(refused(&all), (None, Reason::Directory));
}

/// Asking without input is no fault, before the end and after it.
#[test]
fn a_reader_can_be_asked_as_often_as_one_likes() {
    let archive = site([]);
    let (mut reader, mut out) = (ZipReader::new(WIDE), [0; 16]);
    for _time in 0..100 {
        let step = reader.step(&[], &mut out).unwrap();
        assert_eq!((step.taken, step.event), (0, Event::Hungry));
    }
    let mut rest = &archive[..];
    for _step in 0..100 {
        let step = reader.step(rest, &mut out).unwrap();
        rest = &rest[step.taken..];
    }
    assert_eq!(rest, b"");
    for _time in 0..100 {
        let step = reader.step(&[], &mut out).unwrap();
        assert_eq!((step.taken, step.event), (0, Event::End));
    }
}

#[test]
fn entries_without_a_directory_are_refused() {
    let whole = parts(&[Entry::stored("index.html", b"hi")]);
    let end = End {
        counts: [0; 2],
        size: 0,
        ..End::of(&whole)
    };
    let all = [whole.entries, end.bytes()].concat();
    assert_eq!(refused(&all), (None, Reason::Directory));
}

#[test]
fn an_archive_that_is_cut_off_is_refused_everywhere() {
    let whole = site([
        Entry::packed("a", b"content").later(),
        Entry::folder("b/"),
        Entry::stored("b/c", b"more"),
    ]);
    let _good = good(&whole);
    for length in 0..whole.len() {
        let refusal = read(&whole[..length]).unwrap_err();
        assert_eq!(refusal.reason, Reason::Truncated, "{length}");
    }
    assert_eq!(
        read(b"").unwrap_err(),
        Refused {
            entry: None,
            reason: Reason::Truncated
        }
    );
    // In the middle of a file it is named.
    let start = whole
        .windows(4)
        .position(|window| window == b"more")
        .unwrap();
    let refusal = read(&whole[..start + 2]).unwrap_err();
    assert_eq!(refusal.entry.as_deref(), Some("b/c"));
    let mark = DESCRIPTOR.to_le_bytes();
    let after = whole.windows(4).position(|window| window == mark).unwrap();
    assert_eq!(
        read(&whole[..after + 5]).unwrap_err().entry.as_deref(),
        Some("a")
    );
}

#[test]
fn what_is_no_archive_is_refused() {
    for other in [
        &b"<!doctype html>"[..],
        b"\x1f\x8b\x08\0",
        b"ustar",
        b"Rar!\x1a\x07",
        &[0; 512],
    ] {
        assert_eq!(refused(other), (None, Reason::NoRecord));
    }
    // Nothing in it.
    assert_eq!(refused(&archive(&[])), (None, Reason::NoIndex));
}

#[test]
fn files_that_systems_leave_behind_are_left_out_and_named() {
    let rubbish = [
        "__MACOSX/._index.html",
        "__MACOSX/css/._site.css",
        ".DS_Store",
        "css/.DS_Store",
        "css/._site.css",
        "Thumbs.db",
        "img/thumbs.DB",
        "Desktop.ini",
    ];
    let mut entries = vec![Entry::folder("__MACOSX/"), Entry::folder("._x/")];
    entries.extend(rubbish.map(|name| Entry::packed(name, b"rubbish")));
    entries.push(Entry::stored("css/site.css", b""));
    entries.push(Entry::stored("a._b", b""));
    let unpacked = good(&site(entries));
    assert_eq!(names(&unpacked), ["index.html", "css/site.css", "a._b"]);
    assert_eq!(unpacked.left_out.files, 8);
    assert_eq!(unpacked.left_out.names, rubbish);

    let many = (0..=MAX_LEFT_OUT_NAMES).map(|n| Entry::stored(&format!("{n}/.DS_Store"), b""));
    let left_out = good(&site(many)).left_out;
    assert_eq!(left_out.files, 21);
    assert_eq!(left_out.names.len(), MAX_LEFT_OUT_NAMES);
    assert_eq!(left_out.names[0], "0/.DS_Store");

    // They have to be proper entries all the same.
    let link = Entry::stored("._a", b"/etc").with(|entry| entry.mode = LINK);
    assert_eq!(at_fault(link), Reason::Link);
    let damaged = Entry::stored("._a", b"x").both(|said| said.crc = 1);
    assert_eq!(at_fault(damaged), Reason::Checksum);
}

/// #52, the answer of the owner: these three, as files, and no other hidden name.
#[test]
fn files_for_programs_are_left_out_and_named() {
    let three = [".nojekyll", ".gitkeep", ".gitignore"];
    let below = three.map(|name| format!("img/a/{name}"));
    let at_the_top = three.map(|name| Entry::stored(name, b""));
    let entries = at_the_top
        .into_iter()
        .chain(below.iter().map(|name| Entry::packed(name, b"*.log")));
    let unpacked = good(&site(entries));
    assert_eq!(names(&unpacked), ["index.html"]);
    assert_eq!(unpacked.left_out.files, 6);
    assert_eq!(unpacked.left_out.names[..3], three);
    assert_eq!(unpacked.left_out.names[3..], below);

    for hidden in [
        ".Nojekyll",
        ".GITKEEP",
        ".gitignore2",
        ".gitkeep.txt",
        "..gitkeep",
        ".gitattributes",
        ".env",
        ".git/config",
        ".htaccess",
        // Only what is in the folder has the name.
        ".gitkeep/a",
        ".nojekyll/.gitkeep",
        ".git/.gitignore",
        "a/.gitignore/b.txt",
    ] {
        let reason = at_fault(Entry::stored(hidden, b"x"));
        assert!(matches!(reason, Reason::Path(_)), "{hidden}: {reason}");
    }
    for folder in [".gitkeep/", "a/.nojekyll/", ".gitignore/"] {
        let reason = at_fault(Entry::folder(folder));
        assert!(matches!(reason, Reason::Path(_)), "{folder}: {reason}");
    }
    // Without the dot it is a file like any other.
    assert_eq!(
        names(&good(&site([Entry::stored("gitignore", b"")]))),
        ["index.html", "gitignore"]
    );

    // It has to be a proper entry with a safe path all the same, and it counts.
    let link = Entry::stored(".gitignore", b"/etc").with(|entry| entry.mode = LINK);
    assert_eq!(at_fault(link), Reason::Link);
    let damaged = Entry::stored(".gitkeep", b"x").both(|said| said.crc = 1);
    assert_eq!(at_fault(damaged), Reason::Checksum);
    for path in ["../.gitkeep", "/.gitkeep", "a?/.gitkeep", "._a?"] {
        let reason = at_fault(Entry::stored(path, b""));
        assert!(matches!(reason, Reason::Path(_)), "{path}: {reason}");
    }
    let limits = ZipLimits {
        left_out_bytes: 4,
        ..WIDE
    };
    let refusal = read_in(
        &site([Entry::stored(".gitignore", b"12345")]),
        (9, 9),
        limits,
    );
    assert_eq!(refusal.unwrap_err().reason, Reason::LeftOut);
}

#[test]
fn types_that_no_site_can_have_are_refused() {
    let anonymous = ZipLimits {
        class: SiteClass::Anonymous,
        ..WIDE
    };
    let with = |name| site([Entry::stored(name, b"x")]);
    assert_eq!(at_fault(Entry::stored("shell.php", b"x")), Reason::Type);
    assert_eq!(at_fault(Entry::stored("a/x.CGI", b"x")), Reason::Type);
    // A program is for saving in the site of an account, and nothing for one of nobody.
    let _good = good(&with("setup.exe"));
    let refusal = read_in(&with("setup.exe"), (9, 9), anonymous).unwrap_err();
    assert_eq!(
        (refusal.entry.as_deref(), refusal.reason),
        (Some("setup.exe"), Reason::Type)
    );
    // Nobody gets to see these.
    let _good = good(&with("__MACOSX/shell.php"));
    let _good = good(&site([Entry::folder("shell.php/")]));
}

#[test]
fn the_site_is_the_top_or_the_one_folder_that_has_the_page() {
    let folder = |names: &[&str]| {
        let entries: Vec<Entry> = names.iter().map(|name| Entry::stored(name, b"")).collect();
        good(&archive(&entries)).folder
    };
    let none = Err(Refused {
        entry: None,
        reason: Reason::NoIndex,
    });
    assert_eq!(folder(&["a.css", "index.html"]), Ok(None));
    assert_eq!(folder(&["x/index.html", "index.html"]), Ok(None));
    let one = Ok(Some("x".to_owned()));
    assert_eq!(folder(&["x/a.css", "x/index.html", "x/y/b.css"]), one);
    assert_eq!(folder(&["x/index.html", "x/a.css"]), one);
    // Directories and what is left out do not count.
    assert_eq!(
        folder(&["y/", "x/index.html", "__MACOSX/x/._index.html", ".DS_Store"]),
        one
    );
    // Nor do they when they lie next to the folder, before or after it, or in it, or in another one.
    for names in [
        &[".nojekyll", "x/index.html"][..],
        &["x/index.html", ".gitignore"],
        &["x/.gitkeep", "x/index.html", "x/.nojekyll"],
        &["y/.gitkeep", "x/index.html", "z/a/.gitignore"],
    ] {
        assert_eq!(folder(names), one, "{names:?}");
    }
    assert_eq!(folder(&["index.html", "x/.gitkeep"]), Ok(None));
    for names in [
        &[".nojekyll"][..],
        &[".nojekyll", "x/.gitkeep"],
        &[".gitignore", "x/a.css"],
        &["a.css"],
        &["Index.html"],
        &["index.htm"],
        &["index.html/x"],
        &["x/a.css"],
        &["x/y/index.html"],
        &["x/index.html", "a.css"],
        &["a.css", "x/index.html"],
        &["x/index.html", "y/a.css"],
        &["y/a.css", "x/index.html"],
        &["x/index.html", "X/a.css"],
        &["y/", "__MACOSX/index.html"],
    ] {
        assert_eq!(folder(names), none, "{names:?}");
    }
}

#[test]
fn the_number_of_entries_has_a_limit() {
    let limits = ZipLimits { entries: 3, ..WIDE };
    let three = [Entry::folder("a/"), Entry::stored(".DS_Store", b"")];
    let _good = read_in(&site(three.clone()), (100, 100), limits).unwrap();
    let four = site(three.into_iter().chain([Entry::folder("b/")]));
    let refusal = read_in(&four, (100, 100), limits).unwrap_err();
    assert_eq!(refusal, Reason::Entries.into());
}

#[test]
fn the_names_together_have_a_limit() {
    let limits = ZipLimits {
        name_bytes: 300,
        ..WIDE
    };
    let folder = |letter: &str| Entry::folder(&format!("{}/", letter.repeat(99)));
    let mut entries = ["a", "b", "c"].map(folder).to_vec();
    // Refused for the end that is missing, so all names were taken.
    let read = |archive: &[u8]| read_in(archive, (65_536, 16), limits).unwrap_err();
    assert_eq!(read(&parts(&entries).entries), Reason::Truncated.into());
    entries.push(Entry::stored("d", b""));
    assert_eq!(read(&parts(&entries).entries), Reason::Names.into());
}

#[test]
fn what_is_left_out_has_a_limit() {
    let limits = ZipLimits {
        left_out_bytes: 10,
        ..WIDE
    };
    let with = |size: usize| {
        let entries = [
            Entry::packed(".DS_Store", &[0; 6]),
            Entry::packed("._a", &vec![0; size]),
        ];
        read_in(&site(entries), (65_536, 3), limits)
    };
    assert_eq!(with(4).unwrap().left_out.files, 2);
    let refusal = with(5).unwrap_err();
    assert_eq!(
        (refusal.entry.as_deref(), refusal.reason),
        (Some("._a"), Reason::LeftOut)
    );
}

/// The limit of an upload is 4 000 times this, which takes long to reach: the interpreter of Miri reads these archives too.
const FREE: u64 = 4_000;
const TIGHT: ZipLimits = ZipLimits {
    free_bytes: FREE,
    ..WIDE
};

/// How much came out of `archive` before it was refused, and for what.
fn poured(archive: &[u8], limits: ZipLimits) -> (u64, Result<(), Reason>) {
    let mut reader = ZipReader::new(limits);
    let mut out = vec![0; 1_024];
    let (mut rest, mut poured) = (archive, 0);
    // More steps than any of these archives needs.
    let mut step = 0;
    loop {
        step += 1;
        assert!(step < 1_000_000, "it goes on for ever");
        match reader.step(rest, &mut out) {
            Err(refusal) => return (poured, Err(refusal.reason)),
            Ok(step) => {
                rest = &rest[step.taken..];
                match step.event {
                    Event::Data(given) => poured += u64::try_from(given).unwrap(),
                    Event::End => return (poured, Ok(())),
                    Event::Hungry => return (poured, reader.finish().map_err(|r| r.reason)),
                    _ => {}
                }
            }
        }
    }
}

#[test]
fn a_bomb_is_refused_while_it_unpacks() {
    assert_eq!((FREE_BYTES, MAX_NAME_BYTES), (16_000_000, 16_777_216));
    let free = usize::try_from(FREE).unwrap();
    // A small blank picture packs to nearly nothing, and may.
    let blank = vec![0; free / 2];
    let picture = site([Entry::packed("blank.bmp", &blank)]);
    assert_eq!(poured(&picture, TIGHT).1, Ok(()));
    let bomb = site([Entry::packed("bomb", &vec![0; 4 * free])]);
    let size = u64::try_from(bomb.len()).unwrap();
    assert!(size < 1_200, "{size}");
    let (out, end) = poured(&bomb, TIGHT);
    assert_eq!(end, Err(Reason::Ratio(FREE, 100)));
    assert!(out <= FREE + size * WIDE.ratio && out > FREE);
    // Spread over many entries, and over those that are left out.
    let part = Entry::packed("x", &[0; 10_000]);
    let many = (0..6).map(|n| part.clone().both(|said| said.name = format!("{n}").into()));
    assert_eq!(poured(&site(many), TIGHT).1, Err(Reason::Ratio(FREE, 100)));
    let hidden = (0..6).map(|n| {
        part.clone()
            .both(|said| said.name = format!("{n}/._x").into())
    });
    let refusal = read_in(&site(hidden), (65_536, 1_024), TIGHT).unwrap_err();
    assert_eq!(refusal.reason, Reason::Ratio(FREE, 100));
}

#[test]
fn the_ratio_counts_what_went_in() {
    // What cannot be packed brings room for what can: 200 bytes for 20 000.
    let noise: Vec<u8> = (0..200_u32)
        .scan(1_u32, |state, _n| {
            *state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            Some(state.to_le_bytes()[3])
        })
        .collect();
    let blank = vec![0; 30_000];
    let entries = |noise: &[u8]| {
        site([
            Entry::stored("noise", noise),
            Entry::packed("blank", &blank),
        ])
    };
    assert_eq!(poured(&entries(&noise), TIGHT).1, Ok(()));
    assert_eq!(
        poured(&entries(b""), TIGHT).1,
        Err(Reason::Ratio(FREE, 100))
    );
}

/// An archive with a page whose content is packed like this.
fn packed_as(content: &[u8], packed: &[u8]) -> Vec<u8> {
    let entry = Entry::packed("index.html", content).with(|entry| {
        entry.content = packed.to_vec();
        entry.header.packed = u32::try_from(packed.len()).unwrap();
        entry.line.packed = entry.header.packed;
    });
    archive(&[entry])
}

/// A block without content, and one with these bytes; neither is the last.
const EMPTY_BLOCK: [u8; 5] = [0, 0, 0, 0xFF, 0xFF];
const LAST_BLOCK: [u8; 2] = [3, 0];

fn block(content: &[u8]) -> Vec<u8> {
    let length = u16::try_from(content.len()).unwrap();
    let [low, high] = length.to_le_bytes();
    [&[0, low, high, !low, !high][..], content].concat()
}

/// Empty blocks cost time and give nothing.
#[test]
fn the_number_of_blocks_has_a_limit() {
    assert_eq!((FREE_BLOCKS, BYTES_PER_BLOCK), (65_536, 64));
    let read = |archive: &[u8], free_blocks| {
        let limits = ZipLimits {
            free_blocks,
            ..WIDE
        };
        let results = [(65_536, 65_536), (1, 1), (7, 100)].map(|sizes| {
            read_in(archive, sizes, limits)
                .map(|unpacked| unpacked.files.len())
                .map_err(|refusal| (refusal.entry, refusal.reason))
        });
        assert!(results.iter().all(|result| *result == results[0]));
        results[0].clone()
    };
    let at_fault = |free| Err((Some("index.html".to_owned()), Reason::Blocks(free)));
    let empty = packed_as(b"", &[&EMPTY_BLOCK.repeat(20)[..], &LAST_BLOCK].concat());
    assert_eq!(read(&empty, 20), Ok(1));
    assert_eq!(read(&empty, 19), at_fault(19));
    // 64 bytes that came out before allow one more, 63 do not.
    for (length, result) in [(64, Ok(1)), (63, at_fault(20))] {
        let content = vec![b'a'; length];
        let packed = [&block(&content)[..], &EMPTY_BLOCK.repeat(20), &LAST_BLOCK].concat();
        assert_eq!(read(&packed_as(&content, &packed), 20), result, "{length}");
    }
    // It counts over all entries, and the last block of each is free.
    let part = |number: usize, blocks: usize| {
        let packed = [&EMPTY_BLOCK.repeat(blocks)[..], &LAST_BLOCK].concat();
        Entry::packed(&format!("{number}"), b"").with(|entry| {
            entry.header.packed = u32::try_from(packed.len()).unwrap();
            entry.line.packed = entry.header.packed;
            entry.content = packed;
        })
    };
    let many = site((0..4).map(|number| part(number, 5)));
    assert_eq!(read(&many, 20), Ok(5));
    assert_eq!(
        read(&many, 19),
        Err((Some("3".to_owned()), Reason::Blocks(19)))
    );
    let honest = site((0..40).map(|number| part(number, 0)));
    assert_eq!(read(&honest, 0), Ok(41));
}

/// What honest programs write is far from the limit: many small files, stored ones, empty ones, and a file that was flushed after each line.
#[test]
fn honest_archives_have_few_blocks() {
    let count = if cfg!(miri) { 20 } else { 900 };
    let tiny = (0..count).flat_map(|number| {
        [
            Entry::packed(&format!("{number}/empty"), b""),
            Entry::packed(&format!("{number}/byte"), b"a"),
            Entry::stored(&format!("{number}/stored"), b"ab"),
        ]
    });
    let limits = ZipLimits {
        entries: 10_000,
        free_blocks: 0,
        ..WIDE
    };
    let unpacked = read_in(&site(tiny), (65_536, 65_536), limits).unwrap();
    assert_eq!(unpacked.files.len(), 3 * count + 1);
    let line = [b'a'; 128];
    let flushed = [&block(&line)[..], &EMPTY_BLOCK].concat();
    let packed = [&flushed.repeat(100)[..], &LAST_BLOCK].concat();
    let page = packed_as(&line.repeat(100), &packed);
    assert!(read_in(&page, (65_536, 65_536), limits).is_ok());
}

/// Another program calls this damaged; an unpacker that takes what lies in its memory does not.
#[test]
fn content_cannot_refer_to_before_its_beginning() {
    let back = packed_as(b"aaa", &[3, 2, 0]);
    assert_eq!(
        refused(&back),
        (Some("index.html".to_owned()), Reason::Content)
    );
}

/// Exactly as much as is allowed comes out, and not a byte more.
#[test]
fn the_ratio_is_exact() {
    let entry = Entry::packed("index.html", &vec![0; 20_000]);
    let came = parts(std::slice::from_ref(&entry)).entries.len();
    let free = 20_000 - WIDE.ratio * u64::try_from(came).unwrap();
    let whole = archive(&[entry]);
    let read = |free_bytes| {
        let limits = ZipLimits { free_bytes, ..WIDE };
        read_in(&whole, (65_536, 30_000), limits).map(|unpacked| unpacked.files.len())
    };
    assert_eq!(read(free), Ok(1));
    let refused = read(free - 1).unwrap_err();
    assert_eq!(refused.reason, Reason::Ratio(free - 1, 100));
}

/// What stays in memory is said, so that somebody can bound it for many archives together.
#[test]
fn the_reader_says_what_it_keeps() {
    let packed = site([
        Entry::folder("img/"),
        Entry::stored("img/.DS_Store", b"x"),
        Entry::packed("a.txt", b"some text"),
        Entry::stored("b.txt", &b"PK\x01\x02".repeat(3)),
    ]);
    let mut reader = ZipReader::new(WIDE);
    let nothing = Kept {
        entries: 0,
        name_bytes: 0,
        marks: 0,
    };
    assert_eq!(reader.kept(), nothing);
    let mut out = [0; 64];
    let mut rest = &*packed;
    while !rest.is_empty() {
        let step = reader.step(rest, &mut out).unwrap();
        rest = &rest[step.taken..];
    }
    reader.finish().unwrap();
    let names = ["index.html", "img/", "img/.DS_Store", "a.txt", "b.txt"];
    let kept = Kept {
        entries: names.len(),
        name_bytes: names.concat().len(),
        // Three in the content, and one in the directory for each entry.
        marks: 3 + names.len(),
    };
    assert_eq!(reader.kept(), kept);
}

#[test]
fn a_refusal_says_which_entry_and_why() {
    let refusal = |entry: Option<&str>, reason| {
        let entry = entry.map(str::to_owned);
        Refused { entry, reason }.to_string()
    };
    assert_eq!(refusal(Some("a\n"), Reason::Link), r#""a\n": it is a link"#);
    let path = Reason::Path(PathError::Absolute);
    assert_eq!(refusal(Some("/a"), path), r#""/a": path is absolute"#);
    let texts = [
        Reason::NoRecord,
        Reason::Malformed,
        Reason::Truncated,
        Reason::AfterTheEnd,
        Reason::Directory,
        Reason::SecondEnd,
        Reason::NotUtf8,
        Reason::SecondName,
        Reason::Link,
        Reason::Special,
        Reason::FileOrDirectory,
        Reason::DirectoryWithContent,
        Reason::Encrypted,
        Reason::Method(12),
        Reason::Patch,
        Reason::NoSize,
        Reason::Content,
        Reason::Size,
        Reason::Checksum,
        Reason::Type,
        Reason::Entries,
        Reason::Names,
        Reason::Ratio(FREE_BYTES, 100),
        Reason::Blocks(FREE_BLOCKS),
        Reason::LeftOut,
        Reason::NoIndex,
    ]
    .map(|reason| refusal(None, reason));
    let different: std::collections::BTreeSet<&String> = texts.iter().collect();
    assert_eq!(different.len(), texts.len());
    assert!(texts.iter().all(|text| text.len() > 10));
    assert_eq!(
        refusal(None, Reason::Method(12)),
        "it is packed with the method 12; only 0 (stored) and 8 (DEFLATE) are read"
    );
    assert_eq!(
        refusal(None, Reason::Ratio(FREE_BYTES, 100)),
        "far more comes out of the archive than went in: after the first 16000000 bytes it can be 100 times its size"
    );
}

#[test]
fn each_reason_is_of_a_kind() {
    let kinds = [
        (
            "unreadable",
            vec![
                Reason::NoRecord,
                Reason::Malformed,
                Reason::Truncated,
                Reason::AfterTheEnd,
                Reason::Directory,
                Reason::SecondName,
                Reason::FileOrDirectory,
                Reason::DirectoryWithContent,
                Reason::Method(12),
                Reason::Patch,
                Reason::NoSize,
                Reason::Content,
                Reason::Size,
                Reason::Checksum,
            ],
        ),
        ("ambiguous", vec![Reason::SecondEnd]),
        ("encrypted", vec![Reason::Encrypted]),
        ("link", vec![Reason::Link, Reason::Special]),
        (
            "hidden-name",
            vec![Reason::Path(PathError::HiddenComponent)],
        ),
        (
            "name",
            vec![
                Reason::NotUtf8,
                Reason::Path(PathError::Absolute),
                Reason::Path(PathError::DotComponent),
            ],
        ),
        ("type", vec![Reason::Type]),
        (
            "too-much",
            vec![
                Reason::Entries,
                Reason::Names,
                Reason::Blocks(1),
                Reason::LeftOut,
            ],
        ),
        ("ratio", vec![Reason::Ratio(1, 2)]),
        ("no-index", vec![Reason::NoIndex]),
    ];
    for (name, reasons) in kinds {
        for reason in reasons {
            let kind = serde_json::to_value(reason.fault()).unwrap();
            assert_eq!(kind, name, "{reason:?}");
        }
    }
    let duplicate = serde_json::to_value(ArchiveFault::Duplicate).unwrap();
    assert_eq!(duplicate, "duplicate");
}

/// The page that another program shows when it reads the directory that begins behind the entry here: all places count from the
/// first byte of the archive, where `at` is the place of what this gives.
fn evil(at: usize) -> Parts {
    let place = u32::try_from(at).unwrap();
    parts(&[Entry::stored("index.html", b"<p>EVIL</p>").with(|entry| entry.offset = Some(place))])
}

fn evil_end(at: usize, evil: &Parts) -> End {
    End {
        offset: u32::try_from(at + evil.entries.len()).unwrap(),
        ..End::of(evil)
    }
}

/// The entry, its line, a ZIP64 end and the locator, without an end: that of the archive has the locator where it looks for it.
fn evil_wide(at: usize) -> Vec<u8> {
    let evil = evil(at);
    let entries = u64::try_from(at + evil.entries.len()).unwrap();
    let wide = WideEnd {
        offset: entries,
        place: entries + u64::try_from(evil.directory.len()).unwrap(),
        ..WideEnd::of(&evil)
    };
    [evil.entries, evil.directory, wide.bytes()].concat()
}

/// Before the first content of an entry `data` behind the page of [`site`], or of its line's extra fields or comment.
fn page_and(change: impl Fn(&mut Entry)) -> Vec<u8> {
    site([Entry::stored("data", b"").with(change)])
}

/// Archives that this reader could take and another program would read in another way (the review of #528). Each has a second page.
fn with_a_second_site() -> Vec<(&'static str, Vec<u8>)> {
    let place_of = |archive: &[u8], bytes: &[u8]| {
        let mut places = archive.windows(bytes.len()).enumerate();
        places.find(|(_at, window)| *window == bytes).unwrap().0
    };
    // Finds out where something in the archive begins, and puts there what fits to the place.
    let fitted = |build: &dyn Fn(&[u8]) -> Vec<u8>, what: &dyn Fn(usize) -> Vec<u8>| {
        let placeholder = vec![0xEE; what(0).len()];
        let at = place_of(&build(&placeholder), &placeholder);
        build(&what(at))
    };
    let stored = |data: &[u8]| site([Entry::stored("data", data)]);
    let in_comment = |data: &[u8]| page_and(|entry| entry.comment = data.to_vec());
    let in_extra = |data: &[u8]| page_and(|entry| entry.line.extra = field(0xCAFE, data));
    let across = |data: &[u8]| {
        // The mark of the locator lies half in the extra field and half in the comment.
        let (extra, comment) = data.split_at(data.len() - 18);
        page_and(|entry| {
            entry.line.extra = field(0xCAFE, extra);
            entry.comment = comment.to_vec();
        })
    };
    let whole_evil = |at: usize| {
        let evil = evil(at);
        let end = evil_end(at, &evil).bytes();
        [evil.entries, evil.directory, end].concat()
    };
    // The length of the comment is the first half of the mark of an end.
    let length = {
        let content = whole_evil(0);
        let body = parts(&[
            Entry::stored("index.html", b"<p>hi</p>"),
            Entry::stored("data", &content),
        ]);
        let at = place_of(&body.entries, &content);
        let evil = evil(at);
        let body = parts(&[
            Entry::stored("index.html", b"<p>hi</p>"),
            Entry::stored(
                "data",
                &[&evil.entries[..], &evil.directory, &[0; 22]].concat(),
            ),
        ]);
        let second = End {
            comment: vec![b'x'; 0x4B50 - 20],
            ..evil_end(at, &evil)
        };
        let end = End {
            comment: second.bytes().split_off(2),
            ..End::of(&body)
        };
        [body.entries, body.directory, end.bytes()].concat()
    };
    let comment_of_all = |data: &[u8]| {
        let body = parts(&[Entry::stored("index.html", b"<p>hi</p>")]);
        let end = End {
            comment: data.to_vec(),
            ..End::of(&body)
        };
        [body.entries, body.directory, end.bytes()].concat()
    };
    let wide_archive = |data: &[u8]| {
        // A real ZIP64 archive with another behind the last line's name.
        let body =
            parts(&[Entry::stored("index.html", b"<p>hi</p>")
                .with(|entry| entry.comment = data.to_vec())]);
        let wide = WideEnd::of(&body).bytes();
        [
            &body.entries[..],
            &body.directory,
            &wide,
            &End::of(&body).bytes(),
        ]
        .concat()
    };
    let earlier_line = |data: &[u8]| {
        site([
            Entry::stored("data", b"").with(|entry| entry.comment = data.to_vec()),
            Entry::stored("last", b""),
        ])
    };
    vec![
        ("the length of the comment", length),
        ("the comment", fitted(&comment_of_all, &whole_evil)),
        ("the comment of a line", fitted(&in_comment, &evil_wide)),
        ("an extra field", fitted(&in_extra, &evil_wide)),
        ("across two fields", fitted(&across, &evil_wide)),
        ("an end in a line", fitted(&in_comment, &whole_evil)),
        ("an earlier line", fitted(&earlier_line, &whole_evil)),
        ("a ZIP64 archive", fitted(&wide_archive, &whole_evil)),
        ("a locator in a file", fitted(&stored, &evil_wide)),
        ("an end in a file", fitted(&stored, &whole_evil)),
    ]
}

#[test]
fn nothing_in_it_leads_another_program_to_other_files() {
    for (place, archive) in with_a_second_site() {
        assert_eq!(refused(&archive), (None, Reason::SecondEnd), "{place}");
    }
}

/// The seeds of the fuzz target have them too.
#[test]
fn the_fuzz_target_begins_with_a_second_site() {
    let seeds =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/seeds/zip_reader");
    for (number, (place, archive)) in (22..).zip(with_a_second_site()) {
        let seed = std::fs::read(seeds.join(format!("seed-{number}"))).unwrap();
        // The first byte says that the rest is the archive as it is.
        assert_eq!(seed.split_first(), Some((&0, &archive[..])), "{place}");
    }
}

/// An archive as a file of the site has all these marks as well, but what they say counts from its own first byte.
#[test]
fn an_archive_can_be_a_file_of_the_site() {
    let entries = [
        Entry::stored("index.html", b"inner"),
        Entry::packed("a", b"b"),
    ];
    let inner = parts(&entries);
    let wide = WideEnd::of(&inner).bytes();
    let end = End::of(&inner).bytes();
    let wide = [&inner.entries[..], &inner.directory, &wide, &end].concat();
    for inner in [archive(&entries), wide] {
        let unpacked = good(&site([
            Entry::stored("a.zip", &inner),
            Entry::packed("b.zip", &inner),
        ]));
        assert_eq!(names(&unpacked), ["index.html", "a.zip", "b.zip"]);
        assert_eq!(unpacked.files[1].1, inner);
    }
}

/// A file by its name and a directory by the attribute that programs on Windows go by.
#[test]
fn the_attributes_of_ms_dos_say_the_same_as_the_name() {
    for made_like in [0, PLAIN] {
        let entry = |name, dos| {
            Entry::stored(name, b"").with(|entry| (entry.mode, entry.dos) = (made_like, dos))
        };
        for dos in [0x10, 0x31] {
            assert_eq!(at_fault(entry("a", dos)), Reason::FileOrDirectory);
        }
        let _archived = good(&site([entry("a", 0x20), entry("b", 0x0F)]));
    }
    let folder = Entry::folder("a/").with(|entry| entry.dos = 0x10);
    let _folder = good(&site([
        folder.clone(),
        folder
            .both(|said| said.name = b"b/".into())
            .with(|entry| entry.mode = 0),
    ]));
}

/// Found by the fuzz target (`seed-20`): a directory with content that is damaged further on. Which of the two faults is said depends on how
/// much comes at once, the entry does not.
#[test]
fn an_entry_with_two_faults_is_the_one_at_fault() {
    let mut entry = Entry::packed("a/", &b"abcdefgh".repeat(20));
    let last = entry.content.len() / 2;
    entry.content.truncate(last);
    entry.content.extend([0xFF; 8]);
    let packed = u32::try_from(entry.content.len()).unwrap();
    let damaged = site([entry.both(|said| said.packed = packed)]);
    for pieces in [(65_536, 65_536), (1, 1), (7, 65_536), (65_536, 3)] {
        let refused = blame(read_in(&damaged, pieces, WIDE)).unwrap_err();
        assert_eq!(refused.as_deref(), Some("a/"), "{pieces:?}");
    }
}

#[test]
fn a_reader_shows_no_name() {
    let mut reader = ZipReader::new(WIDE);
    let mut out = [0; 16];
    let step = reader.step(&site([]), &mut out).unwrap();
    assert_eq!(
        step.event,
        Event::File(SafeRelPath::parse("index.html").unwrap())
    );
    assert_eq!(
        format!("{reader:?}"),
        "ZipReader { at: 40, entries: 0, .. }"
    );
    assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
}
