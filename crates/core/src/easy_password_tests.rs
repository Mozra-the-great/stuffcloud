use std::collections::BTreeSet;

use super::*;

const NAMES: [&str; 3] = ["cloud.example.org", "alice", "alice.smith@example.com"];

fn easy(password: &str) -> bool {
    easy_to_guess(password, &NAMES)
}

#[test]
fn what_is_tried_first_is_easy() {
    for password in [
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
        // Full width letters are the same letters.
        "\u{ff50}\u{ff41}\u{ff53}\u{ff53}word1234",
    ] {
        assert!(easy(password), "{password}");
    }
}

#[test]
fn a_word_that_is_not_listed_or_a_second_one_is_enough() {
    for password in [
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
        "481516472093",
        // Years, dates and pairs are in many random numbers.
        "198722051133",
        "733478480431",
        "2612938824191801",
        "zwölf äp",
    ] {
        assert!(!easy(password), "{password}");
    }
}

/// Four free digits or signs next to a word, two without one; a letter counts as two.
#[test]
fn how_much_may_be_added() {
    for (password, refused) in [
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
        assert_eq!(easy(password), refused, "{password}");
    }
}

#[test]
fn the_pieces_have_a_shortest_length() {
    // Two neighbours are no row, and two equal letters no repetition; two equal digits are one.
    for (password, refused) in [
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
        assert_eq!(easy(password), refused, "{password}");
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

/// The number of ways to take a password apart grows without end; the work must not. It is counted in pieces, because a clock
/// says more about the machine: a repetition has the most, one from every place to every later one.
#[test]
fn the_longest_password_has_a_limited_number_of_pieces() {
    let fill =
        |unit: &str| -> Vec<char> { unit.chars().cycle().take(MAX_PASSWORD_CHARS).collect() };
    let most = MAX_PASSWORD_CHARS * MAX_PASSWORD_CHARS;
    for unit in [
        "1",
        "a",
        "aaaaaaaaaaav",
        "1234567890",
        "11111112",
        ORDINARY_WORDS,
    ] {
        let count = other_pieces(&fill(unit)).len();
        assert!(count <= most, "{unit}: {count}");
    }
    let repeated = places(&fill("a"), &['a'], Kind::Word);
    assert!(repeated.len() <= most, "{}", repeated.len());
    // Millions of millions of ways lead through these, and the verdict comes all the same.
    for (unit, easy) in [
        ("aaaaaaaaaaav", false),
        ("11111112", true),
        ("passwordadminlogin", false),
        ("monkeytigerbananalionrocketsummerwinter", false),
    ] {
        let password: String = fill(unit).iter().collect();
        assert_eq!(
            easy_to_guess(&password, &["aaa", "a.aaaa.aaaaa"]),
            easy,
            "{unit}"
        );
    }
}
