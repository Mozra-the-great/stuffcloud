//! Tests of [`crate::blocklist`].

use proptest::prelude::*;

use super::*;

const PAGE: &str = "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

fn key(text: &str) -> EntryKey {
    EntryKey::parse(text).unwrap()
}

fn path(text: &str) -> SafeRelPath {
    SafeRelPath::parse(text).unwrap()
}

fn list(keys: &[&str]) -> Blocklist {
    Blocklist::new(keys.iter().map(|text| key(text)))
}

/// The digest of `content` read in pieces of `size` bytes, and whether a text was found.
fn scan(list: &Blocklist, content: &[u8], size: usize) -> (Digest, bool) {
    let mut scan = Scan::new(list);
    for piece in content.chunks(size) {
        scan.read(piece);
    }
    let found = scan.found_text();
    (scan.finish(), found)
}

#[test]
fn a_key_is_read_and_written_the_same() {
    let long = format!("text:{}", "a".repeat(200));
    let longest_path = format!("path:{}*", "a".repeat(199));
    for (text, kind) in [
        (PAGE, EntryKind::Sha256),
        ("path:abcd", EntryKind::Path),
        ("path:*/login/*.php", EntryKind::Path),
        ("path:a*b*c*d*e*f*g*h*", EntryKind::Path),
        (&longest_path, EntryKind::Path),
        ("text:8 bytes!", EntryKind::Text),
        ("text:12345678", EntryKind::Text),
        ("text:https://pay.example.net/*:?", EntryKind::Text),
        (&long, EntryKind::Text),
    ] {
        let key = key(text);
        assert_eq!((key.to_string().as_str(), key.kind()), (text, kind));
    }
}

#[test]
fn what_is_no_key() {
    let path_length = "a path has 4 to 200 bytes, * not counted at the lower end";
    let text_length = "a text has 8 to 200 bytes, * not counted at the lower end";
    let hash = "a hash has 64 characters, 0 to 9 and a to f in lower case";
    let kind = "an entry begins with sha256:, path: or text:";
    let case = "write it in lower case; it is compared without the case";
    let characters = "it has characters that do not show, or a space at its beginning or end";
    let stars = "a path has at most 8 times *, and never two in a row";
    for (text, message) in [
        (String::new(), kind),
        ("abcdefgh".to_owned(), kind),
        ("Path:abcdefgh".to_owned(), kind),
        ("md5:abcdefgh".to_owned(), kind),
        (PAGE.replace('0', "g"), hash),
        (PAGE.replace('b', "B"), hash),
        (PAGE.replace('b', "/"), hash),
        (PAGE.replace('b', ":"), hash),
        (PAGE.replace('b', "`"), hash),
        (format!("{PAGE}0"), hash),
        (format!("{PAGE}00"), hash),
        (PAGE.replace("ef", ""), hash),
        ("sha256:".to_owned(), hash),
        (
            format!("sha256:{EMPTY}"),
            "this is the hash of an empty file, which every site may have",
        ),
        ("path:abc".to_owned(), path_length),
        ("path:*a*b*c*".to_owned(), path_length),
        (format!("path:{}", "a".repeat(201)), path_length),
        ("text:1234567".to_owned(), text_length),
        (format!("text:{}", "a".repeat(201)), text_length),
        ("path:abcD".to_owned(), case),
        ("text:abcdefgH".to_owned(), case),
        ("path: abcd".to_owned(), characters),
        ("text:abcdefgh ".to_owned(), characters),
        ("text:abcd\nefgh".to_owned(), characters),
        ("text:abcd\u{202e}efgh".to_owned(), characters),
        ("path:ab**cd".to_owned(), stars),
        ("path:a*b*c*d*e*f*g*h*i*".to_owned(), stars),
    ] {
        assert_eq!(
            EntryKey::parse(&text).unwrap_err().to_string(),
            message,
            "{text}"
        );
    }
}

#[test]
fn a_hash_is_read_digit_by_digit() {
    let EntryKey::Sha256(digest) = key(PAGE) else {
        panic!("no hash");
    };
    assert_eq!(
        digest.get(..8).unwrap(),
        [0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef]
    );
    let empty = scan(&Blocklist::default(), b"", 1).0;
    assert_eq!(
        EntryKey::Sha256(empty).to_string(),
        format!("sha256:{EMPTY}")
    );
}

#[test]
fn a_pattern_is_the_whole_path() {
    for (pattern, text, expected) in [
        ("login.php", "login.php", true),
        ("login.php", "a/login.php", false),
        ("*login.php", "a/login.php", true),
        ("*login.php", "login.php", true),
        ("*login.php", "login.php5", false),
        ("login*", "login/a/b", true),
        ("login*", "alogin", false),
        ("*login*", "a/login/b", true),
        ("*login*", "a/logi/n", false),
        ("a*bc", "abc", true),
        // The beginning and the end do not share a character.
        ("ab*bc", "abc", false),
        ("*ab*ab*", "cabc", false),
        ("*ab*ab*", "abab", true),
        ("*ab*ba*", "aba", false),
        ("a*b*c*d", "a1b2c3d", true),
        ("a*c*b*d", "a1b2c3d", false),
        // The first place of a part is as good as a later one.
        ("*aab*b", "aaabab", true),
    ] {
        assert_eq!(matches(pattern, text), expected, "{pattern} {text}");
    }
}

#[test]
fn a_path_is_compared_without_its_case() {
    let list = list(&["path:*/wp-login*.html"]);
    assert!(list.blocks_path(&path("bank/WP-Login-1.HTML")));
    assert!(!list.blocks_path(&path("wp-login-1.html")));
    assert!(!Blocklist::default().blocks_path(&path("a")));
}

#[test]
fn a_file_is_found_by_its_hash() {
    let content = b"<title>Bank</title>";
    let (digest, found) = scan(&Blocklist::default(), content, 4);
    assert!(!found);
    let list = Blocklist::new([EntryKey::Sha256(digest)]);
    assert!(list.blocks_digest(&scan(&list, content, 100).0));
    assert!(!list.blocks_digest(&scan(&list, b"<title>Bank</title>\n", 100).0));
}

#[test]
fn a_text_is_found_across_two_pieces() {
    let list = list(&["text:evil.example", "text:enter your card number"]);
    let content = b"<p>Please ENTER your Card Number:</p>";
    for size in 1..=content.len() {
        assert!(scan(&list, content, size).1, "{size}");
    }
    for size in 1..20 {
        assert!(!scan(&list, b"enter your card", size).1, "{size}");
        assert!(!scan(&list, b"evil.exampl evil.exampl", size).1, "{size}");
        assert!(scan(&list, b"evil.example", size).1, "{size}");
    }
}

#[test]
fn a_scan_remembers_no_more_than_it_needs() {
    let list = list(&["text:12345678"]);
    let mut scan = Scan::new(&list);
    scan.read(&[b'a'; 1_000]);
    assert_eq!(scan.end.len(), 7);
    let empty = Blocklist::default();
    let mut scan = Scan::new(&empty);
    scan.read(&[b'a'; 1_000]);
    assert_eq!(scan.end.len(), 0);
}

#[test]
fn a_list_says_what_it_needs() {
    for (keys, empty, reads) in [
        (vec![], true, false),
        (vec!["path:abcd"], false, false),
        (vec!["text:12345678"], false, true),
        (vec![PAGE], false, true),
    ] {
        let list = list(&keys);
        assert_eq!(
            (list.is_empty(), list.reads_files()),
            (empty, reads),
            "{keys:?}"
        );
    }
}

#[test]
fn an_entry_says_why() {
    let entry = |reason: &str| BlocklistEntry {
        reason: reason.to_owned(),
        site: None,
    };
    assert_eq!(entry("a\nb").validate(), Vec::new());
    assert_eq!(entry(&"\u{e4}".repeat(1_000)).validate(), Vec::new());
    for reason in ["", " ", "a\u{200b}", &"a".repeat(1_001)] {
        let errors = entry(reason).validate();
        assert_eq!(errors.len(), 1);
        assert!(
            errors
                .iter()
                .all(|error| error.pointer.to_string() == "/reason")
        );
    }
}

#[test]
fn the_query_of_the_list() {
    let first = BlocklistQuery {
        after: 0,
        limit: 50,
        kind: None,
    };
    assert_eq!(BlocklistQuery::parse(None), Ok(first));
    for kind in EntryKind::ALL {
        assert_eq!(
            BlocklistQuery::parse(Some(&format!("after=7&limit=1&kind={}", kind.as_str()))),
            Ok(BlocklistQuery {
                after: 7,
                limit: 1,
                kind: Some(kind)
            })
        );
    }
    for query in [
        "after=-1",
        "limit=0",
        "limit=201",
        "kind=",
        "kind=Path",
        "a=1",
    ] {
        assert!(BlocklistQuery::parse(Some(query)).is_err(), "{query}");
    }
    assert_eq!(
        BlocklistQuery::parse(Some("kind=md5"))
            .unwrap_err()
            .to_string(),
        "parameter \"kind\" must be sha256, path or text"
    );
}

#[test]
fn every_kind_has_an_end() {
    assert_eq!(EntryKind::ALL.map(EntryKind::bound), [100_000, 1_000, 200]);
}

fn chosen(files: &[(&str, u64)], is_text: bool) -> Vec<String> {
    let files = files
        .iter()
        .map(|(name, size)| (path(name), *size))
        .collect();
    files_to_block(files, is_text)
        .iter()
        .map(ToString::to_string)
        .collect()
}

#[test]
fn the_files_that_a_site_is_about() {
    let site = [
        ("css/bootstrap.css", 9),
        ("index.html", 9),
        ("a/b/deep.xhtml", 9),
        ("a/empty.html", 0),
        ("a/form.pdf", 9),
        ("kit.zip", 9),
        ("kit.tar.gz", 9),
        ("run.exe", 9),
        ("jquery.js", 9),
        ("logo.png", 9),
        ("LICENSE", 9),
        ("notes.txt", 9),
    ];
    assert_eq!(
        chosen(&site, false),
        [
            "index.html",
            "kit.tar.gz",
            "kit.zip",
            "run.exe",
            "a/form.pdf",
            "a/b/deep.xhtml"
        ]
    );
    let pictures = [("b.png", 9), ("a.js", 9), ("c.txt", 0), ("LICENSE", 1)];
    assert_eq!(chosen(&pictures, false), ["LICENSE", "a.js", "b.png"]);
    // The page of a text is the app's own, and the same text is what somebody would send again.
    assert_eq!(
        chosen(&[("index.html", 9), ("raw/note.txt", 9)], true),
        ["raw/note.txt"]
    );
    assert_eq!(chosen(&[], false), Vec::<String>::new());
}

#[test]
fn a_site_puts_a_bounded_number_on_the_list() {
    let mut names: Vec<String> = (0..201)
        .map(|number| format!("a/{number:03}.html"))
        .collect();
    names.push("z.html".to_owned());
    let files: Vec<(&str, u64)> = names.iter().map(|name| (name.as_str(), 1)).collect();
    let chosen = chosen(&files, false);
    assert_eq!(chosen.len(), 200);
    assert_eq!(chosen.first().unwrap(), "z.html");
    assert_eq!(chosen.last().unwrap(), "a/198.html");
}

/// Whether `text` is `pattern`, tried in every way.
fn matches_slowly(pattern: &[u8], text: &[u8]) -> bool {
    match pattern.split_first() {
        None => text.is_empty(),
        Some((b'*', rest)) => {
            (0..=text.len()).any(|at| matches_slowly(rest, text.get(at..).unwrap()))
        }
        Some((first, rest)) => text
            .split_first()
            .is_some_and(|(found, left)| found == first && matches_slowly(rest, left)),
    }
}

proptest! {
    #[test]
    fn a_pattern_matches_what_trying_everything_finds(pattern in "[ab*]{0,8}", text in "[ab]{0,10}") {
        prop_assert_eq!(matches(&pattern, &text), matches_slowly(pattern.as_bytes(), text.as_bytes()));
    }

    #[test]
    fn a_text_is_found_however_the_file_is_cut(before in "[ab]{0,20}", after in "[ab]{0,20}", size in 1_usize..30) {
        let content = format!("{before}aBaBaBaB{after}");
        prop_assert!(scan(&list(&["text:abababab"]), content.as_bytes(), size).1);
        let other = content.to_lowercase().contains("bbbbbbbb");
        prop_assert_eq!(scan(&list(&["text:bbbbbbbb"]), content.as_bytes(), size).1, other);
    }

    #[test]
    fn a_key_has_one_form(text in "(sha256|path|text):[ -~*]{0,70}") {
        if let Ok(key) = EntryKey::parse(&text) {
            prop_assert_eq!(key.to_string(), text);
        }
    }
}
