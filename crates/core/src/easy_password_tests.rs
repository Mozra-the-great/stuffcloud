use std::collections::BTreeSet;

use super::*;

const NAMES: [&str; 3] = ["cloud.example.org", "alice", "alice.smith@example.com"];

fn easy(password: &str) -> bool {
    easy_to_guess(password, &NAMES)
}

#[test]
fn what_is_tried_first_is_easy() {
    for text in [
        // A word and what a form asks for.
        "password1234",
        "Password1234!",
        "P@ssw0rd2026",
        "Pa55w0rt!!!!",
        "passwordpassword",
        "admin test login",
        "the best password",
        "admin admin admin admin login login test",
        "Admin-Passwort-1",
        "mein neues Passwort 7",
        "Schlüssel.2026",
        "SCHLÜSSEL2026",
        "iloveyou",
        "iloveyou123ab",
        "Sommer-2026!",
        "monkeymonkeymonkey",
        "michael19870531",
        // Rows, repetitions, dates.
        "123456789012",
        "098765432109",
        "qwertzuiop12",
        "1qaz2wsx3edc",
        "abcdefghijkl",
        "abcabcabcabc",
        "k3xzk3xzk3x",
        "112233445566",
        "31051987",
        "1987-05-31 1987",
        "123456789a",
        // Names.
        "stuffcloud2026",
        "alicealice12",
        "alice.smith",
        "Smith-Alice-1987",
        "cloud.example.org",
        "ExampleCloud1!",
        // Along the keys, also with shift and on a German keyboard.
        "asdfghjkl;'",
        "qwertzuiopü+",
        "asdfghjklöä#",
        "yxcvbnm,.-",
        "!QAZ@WSX#EDC",
        // The same sign between all characters.
        "p.a.s.s.w.o.r.d",
        "m*o*n*k*e*y*1",
        "nextcloud-docker",
        // The same small word more often than a password may have words.
        "unserunserunserunser1",
        "Raspberry2026!",
        "changepassword now",
        // Full width letters are the same letters.
        "\u{ff50}\u{ff41}\u{ff53}\u{ff53}word1234",
    ] {
        assert!(easy(text), "{text}");
    }
}

#[test]
fn a_word_that_is_not_listed_or_a_second_one_is_enough() {
    for text in [
        "tomatoes in may",
        "correct horse battery",
        "password marmalade",
        // Four words, all of them known.
        "a root passphrase for the test",
        "admin login test password",
        "the new secret password",
        "admin the test login",
        "monkey-tiger-2026",
        "michael und sabine",
        "sommer im strandkorb",
        "hunter2-but-much-longer",
        "alice's long passphrase",
        "vK9#qLw2",
        "x7Gp2mQz9RtL",
        "x.7.G.p.2.m.Q.z",
        "p.a-s.s.w.o.r-d.v.k.q",
        "481516472093",
        // Years, dates and pairs are in many random numbers.
        "198722051133",
        "733478480431",
        "2612938824191801",
        "zwölf äp",
    ] {
        assert!(!easy(text), "{text}");
    }
}

/// Four free digits or signs next to a word, two without one; a letter counts as two.
#[test]
fn how_much_may_be_added() {
    for (text, refused) in [
        ("marmot", false),
        ("monkey7391", true),
        ("monkey73915", false),
        ("73monkey91", true),
        ("monkey?7#1", true),
        ("monkeyxk", true),
        ("monkeyxkv", false),
        ("monkeyx73", true),
        ("monkeyx739", false),
        ("qwertyuiop73", true),
        ("qwertyuiop739", false),
        ("qwertyuiopv", true),
        ("qwertyuiopv7", false),
        // Small words give no room either.
        ("thebest73", true),
        ("thebest739", false),
        ("monkeythebest7391", true),
    ] {
        assert_eq!(easy(text), refused, "{text}");
    }
}

#[test]
fn the_pieces_have_a_shortest_length() {
    // Two neighbours are no row, and two equal letters no repetition; two equal digits are one.
    for (text, refused) in [
        ("monkeyabc", true),
        ("monkeyabefjkno", false),
        ("monkeyxxx", true),
        ("monkeyxxvvkk", false),
        ("monkey115577", true),
        ("monkeyxxxvvvkkk", true),
        // Without a word a pair, a year or a date uses up one of the two free digits.
        ("qwertyuiop7733", true),
        ("qwertyuiop77339", false),
        ("qwertyuiop19872022", true),
        ("qwertyuiop198720229", false),
        // The unit of a repetition has at most four characters.
        ("vkqzvkqz", true),
        ("vkqzwvkqzw", false),
        ("vkqzvkqx", false),
    ] {
        assert_eq!(easy(text), refused, "{text}");
    }
}

#[test]
fn dates_and_years() {
    let digits = |text: &str| -> Vec<char> { text.chars().collect() };
    for (text, year) in [
        ("1899", false),
        ("1900", true),
        ("2099", true),
        ("2100", false),
        ("19x0", false),
    ] {
        assert_eq!(is_year(&digits(text)), year, "{text}");
    }
    for (text, day) in [
        ("3112", true),
        ("1231", true),
        ("3212", false),
        ("1232", false),
        ("1313", false),
        ("0012", false),
        ("1200", false),
        ("0101", true),
        ("1x12", false),
        ("121x", false),
        ("1", false),
    ] {
        assert_eq!(is_day(&digits(text)), day, "{text}");
    }
    for (text, date) in [
        ("19870531", true),
        ("31051987", true),
        ("05311987", true),
        ("19879931", false),
        ("99051987", false),
        ("31051887", false),
        ("198", false),
    ] {
        assert_eq!(is_date(&digits(text)), date, "{text}");
    }
    for (text, date) in [
        ("310587", true),
        ("870531", true),
        ("999931", false),
        ("3105x7", false),
        ("x70531", false),
    ] {
        assert_eq!(is_short_date(&digits(text)), date, "{text}");
    }
    assert_eq!(number(&digits("99999999999")), None);
    // As a piece of a password.
    assert!(easy("monkey 870531 7391"));
    assert!(easy("monkey 19870531 7391"));
    assert!(!easy("monkey 87993 7391"));
}

#[test]
fn a_digit_stands_for_a_letter_only_where_people_write_it() {
    for typed in [
        "b4n4n4",
        "b@n@n@",
        "8anana",
        "ch33s3",
        "ch€€s€",
        "t1ger",
        "t!ger",
        "t|ger",
        "|ion",
        "1ion",
        "l1on",
        "r0cket",
        "5now",
        "$now",
        "7iger",
    ] {
        // With all the room for more characters used up.
        assert!(easy(&format!("{typed}7391")), "{typed}");
    }
    assert!(!easy("m2nkey7391"));
    // A letter never stands for a digit of a name.
    assert!(!easy_to_guess("teamo7k739", &["team07k"]));
    assert!(easy_to_guess("team07k739", &["team07k"]));
}

/// What people put between words is ignored, but a password that is made of signs is not turned into a short one.
#[test]
fn signs_between_the_pieces() {
    let folded = |text: &str| without_separators(fold(text)).iter().collect::<String>();
    assert_eq!(folded("My-Dog_is.a, cat"), "mydogisacat");
    assert_eq!(folded("Ärger mit Maß"), "argermitmass");
    // Eight characters have to be left.
    assert_eq!(folded("abc-defgh"), "abcdefgh");
    assert_eq!(folded("abc-defg"), "abc-defg");
    // Between all characters it goes whatever is left, but only one sign that is always the same.
    assert_eq!(folded("a.b.c.d"), "abcd");
    assert_eq!(folded("a*b*c*"), "abc");
    assert_eq!(folded("a*b*c-"), "a*b*c-");
    assert_eq!(folded("a.b.cd"), "a.b.cd");
    assert_eq!(folded(".a.b.c"), ".a.b.c");
    assert_eq!(folded("a...b"), "a...b");
    assert_eq!(folded("a1b1c1"), "a1b1c1");
    assert_eq!(folded("a"), "a");
    // And a third of the password at most goes.
    assert_eq!(folded("ab-cd-ef-gh-"), "abcdefgh");
    assert_eq!(folded("ab-cd-ef-gh--"), "ab-cd-ef-gh--");
    for good in [
        "-_.,_-,._,-.",
        ".,-_ ,_-.",
        "k-_.,-.,_v",
        "-_1.,-2_.3,-",
        "m-_.o,,n.k-e_y",
    ] {
        assert!(!easy(good), "{good}");
    }
    for bad in [
        "-.-.-.-.-.-.",
        "............",
        "monkey - 7391",
        "123-456-789",
    ] {
        assert!(easy(bad), "{bad}");
    }
}

#[test]
fn names_count_from_three_characters_on() {
    // Without the name it is a word that nobody knows.
    assert!(!easy_to_guess("quokka2026", &[]));
    assert!(easy_to_guess("quokka2026", &["Quokka"]));
    assert!(easy_to_guess("quokka2026", &["", "my.quokka.test"]));
    assert!(easy_to_guess("myquokkatest", &["quokka.my"]));
    // All parts together, in the order of the name.
    assert!(easy_to_guess("vk-xq-2026", &["vk.xq"]));
    // A very short name is found everywhere, so it says nothing.
    assert_eq!(MIN_NAME_CHARS, 3);
    assert!(!easy_to_guess("vkvkxqvk", &["vk"]));
    assert!(!easy_to_guess("vkqvkqxz7vkq", &["vk"]));
    assert!(easy_to_guess("vkq12345", &["vkq"]));
    // Together with the words of a login.
    assert!(easy("alice@cloud-login"));
    // A name never refuses more than itself.
    assert!(!easy_to_guess("sunday in the quokka house", &["quokka"]));
    assert_eq!(name_words("a.b"), Vec::<Vec<char>>::new());
    assert_eq!(name_words("ab.c"), [vec!['a', 'b', 'c']]);
}

#[test]
fn nothing_and_too_much() {
    assert!(easy(""));
    let longest = "1".repeat(MAX_PASSWORD_CHARS);
    assert!(easy(&longest));
    // Longer ones are refused for their length, without a look at them.
    assert!(!easy(&format!("{longest}1")));
}

#[test]
fn the_lists_are_written_as_they_are_compared() {
    let mut all = BTreeSet::new();
    for list in [LOGIN_WORDS, SMALL_WORDS, ORDINARY_WORDS, FIRST_NAMES] {
        let words: Vec<&str> = list.split_whitespace().collect();
        assert!(words.is_sorted());
        for word in words {
            assert_eq!(fold(word).iter().collect::<String>(), word);
            assert!(word.chars().all(|c| c.is_ascii_lowercase()), "{word}");
            assert!(word.len() >= 2, "{word}");
            assert!(all.insert(word), "{word} is there twice");
        }
    }
    for row in ROWS {
        assert_eq!(fold(row).iter().collect::<String>(), *row);
        // The row itself, and backwards.
        assert!(easy(row), "{row}");
        assert!(easy(&row.chars().rev().collect::<String>()), "{row}");
    }
}

/// How often the check of one password looks at a piece (`Parts::cover`), and its verdict. As `easy_to_guess`, but the password is
/// taken apart once for both: that is most of the time under Miri.
fn work(password: &str, names: &[&str]) -> (usize, bool) {
    let password = without_separators(fold(password));
    let parts = Parts::of(&password, names);
    let count = |pieces: &[Vec<Piece>]| pieces.iter().map(Vec::len).sum::<usize>();
    // Twice without looking for a word, and once for each ordinary one between its places.
    let common = count(&parts.common);
    let words = parts
        .ordinary
        .iter()
        .flat_map(|word| [count(word), count(&parts.common[span(word)])]);
    let easy = repeats_a_unit(&password) || parts.cover();
    (words.chain([common, common]).sum(), easy)
}

#[test]
fn a_word_is_looked_for_from_its_first_to_its_last_place() {
    let word = |password: &str| {
        let password: Vec<char> = password.chars().collect();
        span(&Parts::of(&password, &[]).ordinary[0])
    };
    assert_eq!(word("monkey"), 0..=0);
    assert_eq!(word("12monkey345"), 2..=2);
    assert_eq!(word("1monkey2monkey3monkey4"), 1..=15);
    assert_eq!(span(&vec![Vec::new(); 3]), 0..=0);
}

/// Each of two ordinary words covers a part of the password, and none of them all of it.
#[test]
fn two_ordinary_words_do_not_help_each_other() {
    for (text, verdict) in [
        ("tigerdragontiger", false),
        ("tiger12345dragon", false),
        ("tiger12345tiger", true),
        ("tiger12345tiger12345tiger", true),
        ("12345tiger12345dragon12345", false),
        ("tigerpassword12345", true),
        ("passwordtigerlogin", true),
    ] {
        assert_eq!(easy(text), verdict, "{text}");
    }
}

/// The number of ways to take a password apart grows without end; the work must not, whatever the names are. It is counted in
/// pieces, because a clock says more about the machine.
#[test]
fn the_work_for_one_password_is_bounded() {
    let fill =
        |unit: &str, length: usize| -> String { unit.chars().cycle().take(length).collect() };
    // As many ordinary words as fit, next to what the names are made of.
    let packed = "monkeytigerlionbearwolfsunstarangelmoonrosekingmax7jimtomannaleonevaidaianlea";
    let password = |repeated: &str| format!("{}v{packed}", fill(repeated, 175));
    // 73 names in an address of 251 characters, all the same.
    let same = format!("{}@{}", fill("aaa.", 63), fill("aaa.", 187));
    // Different ones that begin at the same places and end at others.
    let lengths = |unit: &str| -> String { (3..=21).map(|n| fill(unit, n) + ".").collect() };
    // Different ones that all fit the same places, because a digit stands for several letters.
    let alike = [
        "iii", "iil", "ili", "ill", "lii", "lil", "lli", "lll", "11i", "1l1",
    ]
    .join(".");
    for (what, password, name) in [
        ("equal names", password("a"), same),
        ("names of many lengths", password("a"), lengths("a")),
        ("names that are alike", password("1"), alike),
        ("many lengths and alike", password("1"), lengths("il")),
        ("the name of a site", password("a"), fill("aaa-", 63)),
        ("only words", fill(packed, 256), String::new()),
        (
            "only words of a login",
            fill("passwordadminlogin", 256),
            String::new(),
        ),
        ("a repetition", fill("a", 256), lengths("a")),
    ] {
        let names = ["alice", name.as_str(), "cloud.example.org"];
        let (work, _verdict) = work(&password, &names);
        assert!(work <= 25_000, "{what}: {work}");
    }
}

/// The most work that is known: a digit that stands for two letters, names of all lengths out of both, and as many ordinary
/// words as fit that are at the beginning and at the end, so each of them is looked for in all that lies between.
#[test]
fn the_most_work_that_was_found_is_bounded() {
    // 63 words that lie over each other.
    let words = "vju11ane1enaw1111amscaro11namer1kar1navypferdemonday1sabe11as1adam1ange1skypek1ngamer1came1kevajan1najoanna1eon1ea";
    let half = "vju11ane1enaw1111amscaro11namer1kar1navypferdemond";
    let login = format!("{}.{}", "l".repeat(24), "l".repeat(6));
    let parts = |lengths: RangeInclusive<usize>| -> String {
        lengths
            .map(|n| if n % 2 == 0 { "i" } else { "l" }.repeat(n))
            .collect::<Vec<_>>()
            .join(".")
    };
    let address = format!("{}@{}", parts(3..=10), parts(11..=21));
    let names = [login.as_str(), address.as_str(), "cloud.example.org"];
    for (before, after, least, most) in [
        (half, half, 150_000, 250_000),
        // Words that are at one side only cost next to nothing.
        ("", words, 10_000, 30_000),
        (words, "", 10_000, 30_000),
    ] {
        let between = "1".repeat(MAX_PASSWORD_CHARS - before.len() - after.len());
        let password = format!("{before}{between}{after}");
        let (work, easy) = work(&password, &names);
        assert!((least..=most).contains(&work), "{before} {after}: {work}");
        assert!(!easy, "{before} {after}");
    }
}

/// From one place there are never more pieces than there are places to go to, for each kind of piece.
#[test]
fn equal_and_alike_names_count_once() {
    let password: Vec<char> = "1".repeat(12).chars().collect();
    let count = |names: &[&str]| {
        Parts::of(&password, names)
            .common
            .iter()
            .map(Vec::len)
            .sum::<usize>()
    };
    let one = count(&["iii"]);
    assert_eq!(count(&["iii", "iii"]), one);
    assert_eq!(
        count(&["iii", "lll", "ili.lil"]),
        one + count(&["iiiiii"]) - count(&[])
    );
}

/// Millions of millions of ways lead through these, and the verdict comes all the same.
#[test]
fn the_longest_passwords_have_a_verdict() {
    for (unit, easy) in [
        ("aaaaaaaaaaav", false),
        ("11111112", true),
        ("passwordadminlogin", false),
        ("monkeytigerbananalionrocketsummerwinter", false),
    ] {
        let password: String = unit.chars().cycle().take(MAX_PASSWORD_CHARS).collect();
        let names = ["aaa", "a.aaaa.aaaaa"];
        assert_eq!(easy_to_guess(&password, &names), easy, "{unit}");
    }
}

#[test]
fn steps_of_three_to_five_reach_every_length() {
    for length in 3..40 {
        let row: String = "1234567890".chars().cycle().take(length).collect();
        let same = "v".repeat(length);
        assert!(easy(&format!("monkey{row}7391")), "{length}");
        assert!(easy(&format!("monkey{same}7391")), "{length}");
    }
}
