//! Passwords that are easy to guess (#513, ADR 0076): [`easy_to_guess`] takes a password apart into the pieces that somebody
//! tries first.
//!
//! - **The rule.** A password is refused only when *all* of it is made of such pieces: words of a login ("password", "admin"
//!   and the names that the caller gives), at most **one** ordinary word or first name (however often), rows of keys, letters
//!   or digits, repetitions, years and dates, and a few more digits or signs ([`FREE_WITH_WORD`], [`FREE_WITHOUT_WORD`]).
//!   It passes with a word of which three letters are in none of these pieces, and hardly any passphrase of three words is
//!   refused. Two ordinary words usually pass, but not when the second one is short enough to count as free characters.
//! - **How it is compared** (`fold`): NFKC, without case and accents; a digit or sign that is often written for a letter
//!   counts as that letter too (`stands_for`). Spaces and `-_.,` between the pieces are ignored, unless the password is
//!   largely made of them (`without_separators`). What is hashed does not change.
//! - The words are a choice of ours (German and English), not a list that was taken over; ADR 0076 says how they were found.
//! - The time is bounded: at most [`MAX_PASSWORD_CHARS`] characters are looked at, and the ways to take them apart are counted
//!   place by place (`follow`), not tried one after the other. How many pieces begin at a place is bounded by the length of
//!   the password, however many names there are (`Parts::of`).
//! - The lists are read once (`Listed`). From each place of a password only the words and rows are followed that go on with
//!   the next character, so a word more in a list costs next to nothing.
//!
//! Nothing here says which piece it was: an answer never repeats a part of the password.

use std::collections::BTreeMap;
use std::ops::RangeInclusive;
use std::sync::LazyLock;

use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

use crate::account::{MAX_PASSWORD_CHARS, MIN_PASSWORD_FLOOR, normalize_password};

/// Digits and signs that may be left over next to a word: ten thousand endings are tried in no time. A letter counts as
/// `FREE_LETTER` of them.
pub const FREE_WITH_WORD: usize = 4;
/// The same for a password without any word, for example a row of keys.
pub const FREE_WITHOUT_WORD: usize = 2;
/// How much of this a single letter uses up.
const FREE_LETTER: usize = 2;
/// Most words in a password that is refused. The same one again and again counts once. More make it a passphrase, whatever
/// they are.
pub const MAX_WORDS: usize = 3;
/// Shortest part of a name that counts, in characters. A shorter one would be found by chance.
pub const MIN_NAME_CHARS: usize = 3;
/// Shortest row of keys, letters or digits, and shortest repetition of one of them.
const MIN_ROW: usize = 3;
/// Longest step along a row or a repetition. Every longer one is made of steps of three to five characters.
const LONGEST_STEP: usize = 5;
/// Longest unit that is easy to guess because it is only repeated.
const MAX_UNIT: usize = 4;

/// The name of the software.
const SOFTWARE: &str = "stuffcloud";

/// What people write when a form asks for a password. Any number of these may be combined.
const LOGIN_WORDS: &str = "
access account admin administrator anmelden anmeldung backup benutzer besucher changeit changeme changenow chef
computer database default demo docker einloggen email enter example freigabe gast geheim geheimnis geheimwort grafana
guest guru hallo hello home homeassistant homelab initial internet jellyfin kennwoerter kennwort kennworter key konto
kubernetes letmein login logon mail manager master member nextcloud office pass passcode passphrase passw passwd
passwoerter password passwords passwort passworter pihole portainer postgres privat private proxmox public raspberry
root schluessel schlussel secret secure security server service setup sicher sicherheit site start superuser support
synology sysadmin system temp temporary test tester testing truenas user username webmaster website welcome wifi
willkommen wlan word wort zugang zuhause
";

/// Small words around the others. They leave no more room for free digits than there is without a word.
const SMALL_WORDS: &str = "
and best big das der die for fuer fur ich ist mein meine mine my neu neue neues new not now our the this top und unser
very your
";

/// Ordinary words that many people pick. A password that is refused has only one of them or of [`FIRST_NAMES`], however often.
const ORDINARY_WORDS: &str = "
academy addicted adidas adler africa airborne airforce airplane alabama alaska algebra always amazing america amerika
amsterdam android angel angels animal animals apple april arctic arizona army arsenal artist asia assassin astronaut
athens athletic athletics atlanta august australia austria auto autumn awesome baby babyboy babygirl badminton ballet
baltimore banana banane bandit barbarian barbie barcelona baron baseball basketball bassist batman bayern bayernmunich
beach bear bears beautiful beer belgien belgium beloved berlin bibliothek biene bier biology bird birthday biscuit
black blackhawks blau blessed blessing blink blitz blue bluebird bluesky blume blumen bond bonjour bookworm boomer
borussia boston bowling boxing brasil brazil bremen brisbane british broncos brooklyn brother bruins bubble bubblegum
bubbles budapest buddy buffalo builder bulldog bulldogs bunny bunt business butter butterfly calendar california callme
callofduty camaro camel camera canada candy canyon captain cardinal cardinals caribbean carolina carpenter casino
catwoman celebrity celtic celtics champion change charming cheese cheetah chelsea chemie chemistry cherry chevrolet
chevy chicago chicken chief children chilling china chocolate christmas church cincinnati cinderella civilization
classic cloud clouds cobra cocacola coffee college colombia colonel color colorado colour columbus comet commander
communication company computers construction control converse cookie cookies cooking cooper corona
correcthorsebatterystaple corvette cosmos cougar cougars counterstrike courage cowboy cowboys coyote crazy creation
creative cricket crystal cupcake cutie cycling daddy dallas dance dancer dancing darkness darkside darling daylight
deadpool debian december delfin demon denver desert desire destiny detective detroit deutschland dezember diablo
diamant diamond diamonds dictionary dienstag dinosaur director disney doctor dodgers dogs dolphin dolphins donald
donkeykong donnerstag dortmund doughnut drache dragon dragonball dragonballz dragonfly dragons dream dreamer dreams
dresden driver drowssap drummer dschungel dublin ducati eagle eagles earth ebay eclipse egal egypt einhorn electric
electrician electronics elefant elephant emerald emperor engel engineer engineering england ente erdbeere erde erdnuss
esel eternity europa europe everton excellent explorer fabulous facebook faith faithful falcon falcons familie family
famous fantastic fantasy farbe farmer favorite feather februar february fender fenster ferrari feuer feuerwehr fighter
finalfantasy fire fireball firebird firefly firefox fireman fish fishing fitness florida flower flowers fluss football
forest forever forgotten fortnite france frankfurt frankreich freedom freiheit freitag freund freunde friday friend
friendly friends friendship frodo frosch frozen fruehling fruhling fuball fuckoff fuckyou funny furniture fussball
galaxy game gamer games gandalf gangster garden garfield garnet garten gateway gecko general genesis geography georgia
germany geschichte gewitter ghost gibson gillette ginger gitarre glacier gladiator glamour glasgow glitter glory
glucklich gluecklich god godbless godfather godzilla gold golden golf goodluck google gorgeous gorilla grandma
grandmother grandpa gratitude grau gray green grey griechenland gruen grun gucci guinness guitar gummibaer gummibar
gymnast gymnastics hacker halflife halo hamburg hammer hamster handball handsome hannover happiness happy hardware
harlem harley harleydavidson harmony harrypotter hase hawaii hawk hawks heart heaven heavymetal heineken hellfire
hellokitty helpme herbst hercules herz himmel hiphop hirsch history hockey hogwarts holiday holland homer honda honesty
honey honeybee hopeful horizon hornet hornets horse hospital hotmail house houston hund hunde hunter hurricane hyper
hyundai icecream ichliebe ichliebedich iforgot igel iloveme iloveyou imissyou india indiana indianapolis indonesia
infinity innocent insel instagram international iphone ireland ironman island istanbul italia italy jaguar jaguars
jamaica jamesbond januar january japan jedi jesus joker juli july june jungle juni justdoit justice justme juventus
kaese kaffee kangaroo kaninchen kansas karate karma kartoffel kase katze katzen kawasaki kentucky keyboard killer
kindergarten king kingkong kisses kissme kitchen kitten kitty knight knuddel koala koeln koenig koln konig korea kuchen
kuschel kuss lacrosse lakers lamborghini language laptop lasvegas laughter lavender lawyer leagueoflegends legend lego
legolas leipzig leopard liberty library liebe liebedich liebling lieutenant lightning lila lilie linkedin linux lion
lions lisbon liverpool loewe logitech lollipop lollipops london lonely longhorn longhorns lordoftherings losangeles
loser louisiana love loveable lovely loveme lover loveyou lowe loyalty lucky macbook madrid maerz magic magnolia major
malaysia mama manchester manchesterunited mango manhattan marathon march marine mariners marines marlboro marriage
marseille marshall marshmallow marvel maryland marz maserati mathematics mathematik matrix maus maverick maybach
mechanic meer mega melbourne melone memories memphis mercedes mercury mexico miami michigan mickey mickeymouse
microsoft midnight milano military milwaukee minecraft minions minnesota miracle missyou mitsubishi mittwoch mommy mond
monday money monitor monkey monster montag montana montreal moon moonlight morgen moscow moskau mother motorcycle
motorola motorrad mountain mountains mouse muenchen munchen music musik mustang mustangs mylove myspace mysql naruto
nashville nature navy nebel nebraska needforspeed neptune netflix network nevermind neworleans newspaper newyork nichts
niemals nigeria nike ninja nintendo nissan nokia notebook nothing november nuernberg nurnberg nurse nutella oakland
ocean october octopus oesterreich officer ohio oklahoma oktober omega onepiece openit opensesame orange orchid orlando
ostern osterreich ottawa otter outlaw overwatch packers pacman pakistan panasonic pancake pancakes panda panther
panthers papa paradies paradise paris parrot party passion passport patience patriots peace peaches peanut peanutbutter
peanuts peekaboo peking pencil penguin people pepper pepsi perfect peugeot pferd pferde philadelphia philippines
phoenix photo physics physik piano piglet pikachu pilot pineapple pinguin pink pinocchio pirat pirate pirates pistons
pittsburgh pizza platinum playboy player playstation please plumber pluto pokemon poland polen police pontiac popcorn
popular porsche portland portugal potato power precious precision president prince princesa princess printer prinz
prinzessin professional professor programmer promise puma pumpkin puppy purple python queen question rabbit racing
radio raiders railroad rainbow random ranger rangers raven ravens realmadrid red reddevils redrose redsox regenbogen
reggae remember rememberme renault research residentevil respect ritter river roblox rock rocket rocknroll rockstar
romance romantic rosa rose rosen rot ruby rugby runner russia russland sadness sailor salamander samstag samsung
samurai sandiego sandwich sanfrancisco santiago sapphire saturday saturn saxophone scandinavia scarface schalke schatz
schatzi schlange schmetterling schnee schnitzel schokolade school schule schwarz schwein schweiz science scientist
scooby scoobydoo scooter scorpion scotland seagull seattle september serenity sergeant sexy shadow shark sharks sheriff
shining shit shoes shopping shrek silver simpsons singapore skateboard skater skating skeleton skiing sky skyline skype
skyrim skywalker smile smiley snake snickers sniper snooker snoopy snow snowball snowboard snowflake soccer softball
software soldat soldier sommer sonic sonne sonnenblume sonnenschein sonntag sonyericsson southpark spaghetti spain
spanien spartan spatz special speedy spider spiderman spirit spitfire spongebob spotify spring squarepants squirrel
stallion star starcraft starfish stargate starlight stars startrek starwars steelers stein stern sterne stingray
stockholm storm strand strawberries strawberry strength student sturm stuttgart subaru success suesse sugar summer sun
sunday sunflower sunglasses sunrise sunset sunshine super superhero superman supernova superstar surfer surfing susse
suzuki swan sweden sweet sweetheart sweetie swimmer swimming switzerland swordfish sydney table teacher technical
techno technology teddy teddybear telefon telephone television tenderness tennessee tennis tequila tetris teufel texas
thankyou thunder thunderbird thursday tiger tigers tinkerbell tisch titanic titanium toaster together toilet tokyo
tomate tomato tornado toronto toshiba toyota tractor training transformers traum traumfrau treasure trinity trooper
tropical trouble trucker trumpet trumpets trust trustme trustno truth tuerkei tuesday tulip tulpe turkei turkey turtle
twilight twitter ubuntu ukraine ultra umbrella understand undertaker unicorn unitedstates universe universitaet
universitat university uranus urlaub valentine vampire vancouver vanilla vegetable venezuela venice venus vergessen
vermont veteran victory vietnam viking vikings violet violin virginia vodka vogel volcano volkswagen volley volleyball
vulkan wald wallpaper walrus warcraft warhammer warrior warriors washington wasser water waterfall watermelon weather
webdesign wedding wednesday weihnachten whatever whatsapp whatsup whiskey whisky white wien wildcat wildcats wildfire
wildflower window windows windowsxp winner winter wisconsin wisdom wizard wohnung wolf wolverine wolverines wolves
wonderful wonderland world worldofwarcraft wrestling yahoo yamaha yankees yellow yoda yourself youtube zebra zelda
zombie zuerich zurich
";

/// First names that are common in German and English, from general knowledge.
const FIRST_NAMES: &str = "
adam adrian alan albert alejandro alex alexander alexandra alexandre alexis alfred alice allison amanda amber amelie
andrea andreas andrew angela angelica angelina anna anne anthony antoine antonio arthur ashley austin axel barbara
bella ben benedikt benjamin bernd beverly bianca bill billy bobby brandon brian brittany brooke bruce bryan calvin
cameron carla carlos carmen carol carolin caroline carsten catherine cedric celine chad chantal charles charlie
charlotte chloe chris christa christian christina christine christoph christopher clara claudia clemens colin connor
cornelia courtney cristian cristina curtis cynthia damian daniel daniela danielle danny david debbie deborah denise
dennis derek detlef diana diane dieter dirk dominik donna doris dorothy douglas dustin dylan edward elena elias
elisabeth elizabeth elke ellen emanuel emilia emily emma emmanuel eric erik erika ernst ethan eugen eva evelyn fabian
fabio felix ferdinand fernando finn florian francesco francis frank franziska frederik friedrich fritz gabriel gabriele
gareth gary georg george gerald gerhard giovanni gisela giuseppe gloria gordon grace gregory guenter gunther gustav
hailey hannah hans harald harold harrison harry heather heidi heike heiko heinrich heinz helena helmut henry herbert
hermann holger holly howard hugo ian ines ingrid irene iris isabel isabell isabella isabelle ivan jack jackson jacob
jacqueline jaime jakob james jamie jan janet janina jasmin jasmine jason jeffrey jennifer jenny jens jeremy jerome
jesse jessica jill joachim joan joanna jochen joel joerg johann johanna johannes john johnny jonas jonathan jonathon
jordan jorge jose josef joseph josephine joshua juan judith juergen julia julian juliane juliette justin karen karin
karina karl karla karsten katharina kathleen kathrin kathy katrin keith kelly kenneth kerstin kevin kim kimberly
kirsten klaus konrad konstantin kristen kristian kristin kristina kurt larry lars laura lauren laurent lawrence lea
lena leo leon leonard leonardo leonie lewis liam lina linda lisa lothar louis louise luca lucas lucia ludwig luis luisa
lukas lutz lydia madison maja malte manfred manuel manuela marcel marco marcus margaret margarete margarita margit
maria marianne marie marilyn marina mario marion marissa mark markus marlene marlon marta martha martin martina marvin
mary mathias mathilda matthew matthias maurice max maximilian megan meike melanie melissa melvin merlin mia michael
michaela michelle miguel mike miriam mitchell mohamed mohammed monika monique morgan muhammad mustafa nadine nadja
nancy natalia natalie natasha nathalie nathan nathaniel nele nelson nicholas nick nicki nico nicola nicolas nicole
niklas nils nina noah nora norbert norman olaf olga oliver olivia oscar oskar otto pablo pamela pascal patricia patrick
patrik paul paula paulina pauline pedro peggy penelope peter petra phil philip philipp philippe phillip pia pierre
rachel rafael raimund rainer ralf ramona randy raphael raymond rebecca regina reinhard renate rene ricardo richard rita
robert roberto robin rodney roger roland roman ronald ronny rosemarie rosie roswitha rudolf russell ruth ryan sabine
sally salvatore samantha samira samuel sandra sandy sara sarah sascha scott sean sebastian selina sergio seth shane
shannon sharon shawn sheila shelby sherry sidney siegfried sigrid silke silvana silvia simon sina sofia sofie sonja
sophia sophie spencer stacey stefan stefanie stefano stella stephanie stephen steve steven stuart sue susan susanne
sven svenja svetlana sylvia tamara tammy tanja tatjana taylor teresa terry theo theodor theresa thomas thorsten tiffany
till tim timo timothy tina tobias todd tom tony torben torsten tracy trevor tristan troy tyler udo ulrich ursel ursula
ute uwe valentin valentina valerie vanessa vera verena veronica veronika victoria viktor viktoria vincent vivian
vladimir volker walter wendy werner wilhelm willi william williams winfried wolfgang xavier yannick yasmin yvette
yvonne zachary zoe
";

/// Rows that a finger follows, and rows in the head. Each is read in both directions, from any place.
const ROWS: &[&str] = &[
    "1234567890123456789",
    "abcdefghijklmnopqrstuvwxyz",
    "aabbccddeeffgghhiijjkkllmm",
    "qwertyuiopasdfghjklzxcvbnm",
    "qwertzuiopasdfghjklyxcvbnm",
    "azertyuiopqsdfghjklmwxcvbn",
    "1q2w3e4r5t6y7u8i9o0p",
    "1q2w3e4r5t6z7u8i9o0p",
    "q1w2e3r4t5y6u7i8o9p0",
    "q1w2e3r4t5z6u7i8o9p0",
    "1a2b3c4d5e6f7g8h9i0j",
    "a1b2c3d4e5f6g7h8i9j0",
    "a1s2d3f4g5h6j7k8l9",
    "1qaz2wsx3edc4rfv5tgb6yhn7ujm8ik9ol0p",
    "1qay2wsx3edc4rfv5tgb6zhn7ujm8ik9ol0p",
    "zaq1xsw2cde3vfr4bgt5nhy6mju7ki8lo90p",
    "yaq1xsw2cde3vfr4bgt5nhz6mju7ki8lo90p",
    "qazwsxedcrfvtgbyhnujmikolp",
    "qaywsxedcrfvtgbzhnujmikolp",
    "qweasdzxc",
    "qweasdyxc",
    "12qwaszx",
    "12qw34er56ty78ui90op",
    "qawsedrftgyhujikolp",
    "1a2s3d4f5g6h7j8k9l",
    "1029384756",
    "11223344556677889900",
    "102030405060708090",
    "123698745",
    "147258369",
    "741852963",
    "789456123",
    "159357",
    "1357924680",
    "2468013579",
    // A German keyboard has more letters in a row (`fold` takes the dots away), and more signs.
    "qwertzuiopu+",
    "asdfghjkloa#",
    "yxcvbnm,.-",
    "qwertyuiop[]",
    "asdfghjkl;'",
    "zxcvbnm,./",
    // With shift.
    "!@#$%^&*()",
    "!\"§$%&/()=",
    "!qaz@wsx#edc$rfv%tgb^yhn&ujm*ik(ol)p",
    "!qay\"wsx§edc$rfv%tgb&zhn/ujm(ik)ol=p",
];

/// The form in which passwords and words are compared: without case and accents.
fn fold(text: &str) -> Vec<char> {
    if text.is_ascii() {
        // Nothing else changes in such a text, and nearly all names and most passwords are one.
        return text.chars().map(|c| c.to_ascii_lowercase()).collect();
    }
    normalize_password(text)
        .to_lowercase()
        .replace('ß', "ss")
        .nfkd()
        .filter(|c| !is_combining_mark(*c))
        .collect()
}

/// Whether the same sign is between all characters, as in `p.a.s.s`.
fn is_spaced_out(text: &[char]) -> bool {
    let Some(sign) = text.get(1).filter(|sign| !sign.is_alphanumeric()) else {
        return false;
    };
    text.chunks(2).all(|pair| match pair {
        [one] => one.is_alphanumeric(),
        [one, next] => one.is_alphanumeric() && next == sign,
        _ => false,
    })
}

/// The text without the spaces and signs that people put between words, or between all characters. Otherwise they stay when the
/// rest would be too short for a password, or when they are more than a third of it: then they are what makes it hard to guess.
fn without_separators(text: Vec<char>) -> Vec<char> {
    if is_spaced_out(&text) {
        return text.into_iter().step_by(2).collect();
    }
    let rest: Vec<char> = text
        .iter()
        .copied()
        .filter(|c| !c.is_whitespace() && !matches!(c, '-' | '_' | '.' | ','))
        .collect();
    let separators = text.len().saturating_sub(rest.len());
    if rest.len() < MIN_PASSWORD_FLOOR || separators.saturating_mul(2) > rest.len() {
        text
    } else {
        rest
    }
}

/// The letters for which a digit or sign is often written.
const fn written_for(typed: char) -> &'static [char] {
    match typed {
        '4' | '@' => &['a'],
        '8' => &['b'],
        '3' | '€' => &['e'],
        '!' => &['i'],
        '1' | '|' => &['i', 'l'],
        '0' => &['o'],
        '5' | '$' => &['s'],
        '7' => &['t'],
        _ => &[],
    }
}

/// Whether `typed` is the letter, or a digit or sign that is often written for it.
fn stands_for(typed: char, letter: char) -> bool {
    typed == letter || written_for(typed).contains(&letter)
}

/// The words of a name: each part between its signs, and all of them together.
fn name_words(name: &str) -> Vec<Vec<char>> {
    let parts = || name.split(|c: char| !c.is_alphanumeric());
    parts()
        .map(fold)
        .chain([fold(&parts().collect::<String>())])
        .filter(|word| word.len() >= MIN_NAME_CHARS)
        .collect()
}

/// What a piece of a password is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    /// A word that leaves room for [`FREE_WITH_WORD`] more characters.
    Word,
    /// One of [`SMALL_WORDS`], which leaves no more room.
    SmallWord,
    /// The word that ends here once more, which is no further word.
    Again,
    /// Two equal digits or signs, a year or a date: nothing next to a word. Without one it uses up one of the free digits, because
    /// a long random number has some of these by chance.
    Numbers,
    /// Anything else, with how much of the free digits and signs it uses up.
    Other(usize),
}

/// One piece of a password, from a place that its owner knows to the place `to`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Piece {
    to: usize,
    kind: Kind,
}

/// For each place of a password the pieces that begin there.
type Pieces = Vec<Vec<Piece>>;

/// Whether `text` begins with the word `letters`.
fn begins_with(text: &[char], letters: &[char]) -> bool {
    text.len() >= letters.len()
        && text
            .iter()
            .zip(letters)
            .all(|(typed, letter)| stands_for(*typed, *letter))
}

/// Adds the word `letters`, which is in the password from the place `from` on, to the pieces that begin `here`.
fn add_word(here: &mut Vec<Piece>, password: &[char], from: usize, letters: &[char], kind: Kind) {
    let to = from.saturating_add(letters.len());
    here.push(Piece { to, kind });
    if from
        .checked_sub(letters.len())
        .and_then(|before| password.get(before..))
        .is_some_and(|before| begins_with(before, letters))
    {
        here.push(Piece {
            to,
            kind: Kind::Again,
        });
    }
}

/// Words or rows by their letters: a step of the tree for each letter, shared by all that begin alike.
#[derive(Debug, Default)]
struct Tree {
    next: BTreeMap<char, Self>,
    /// The word that ends here.
    word: Option<(&'static str, Kind)>,
}

impl Tree {
    /// The step after these letters, made when nothing begins like this yet.
    fn at(&mut self, letters: impl Iterator<Item = char>) -> &mut Self {
        letters.fold(self, |step, letter| step.next.entry(letter).or_default())
    }

    /// The tree of the words of these lists.
    fn of_words(lists: &[(&'static str, Kind)]) -> Self {
        let mut tree = Self::default();
        for (words, kind) in lists {
            for word in words.split_whitespace() {
                tree.at(word.chars()).word = Some((word, *kind));
            }
        }
        tree
    }

    /// The tree of every part of [`ROWS`] in both directions, up to [`LONGEST_STEP`].
    fn of_rows() -> Self {
        let mut tree = Self::default();
        for row in ROWS {
            let there: Vec<char> = row.chars().collect();
            let back: Vec<char> = row.chars().rev().collect();
            for row in [there, back] {
                for at in 0..row.len() {
                    let _end = tree.at(row.iter().skip(at).take(LONGEST_STEP).copied());
                }
            }
        }
        tree
    }

    /// Every word with which `text` begins, as [`stands_for`] says.
    fn words(&self, text: &[char]) -> Vec<(&'static str, Kind)> {
        let mut found = Vec::new();
        let mut steps = vec![self];
        for typed in text {
            steps = steps
                .iter()
                .flat_map(|step| {
                    [typed]
                        .into_iter()
                        .chain(written_for(*typed))
                        .filter_map(|letter| step.next.get(letter))
                })
                .collect();
            if steps.is_empty() {
                break;
            }
            found.extend(steps.iter().filter_map(|step| step.word));
        }
        found
    }

    /// How many characters from the beginning of `text` on are in the tree one after the other.
    fn depth(&self, text: &[char]) -> usize {
        text.iter()
            .scan(self, |step, typed| {
                *step = step.next.get(typed)?;
                Some(())
            })
            .count()
    }
}

/// The lists in the form in which passwords are compared with them.
struct Listed {
    /// Words that may be combined freely.
    common: Tree,
    /// Words of which a password has one at most.
    ordinary: Tree,
    rows: Tree,
}

static LISTED: LazyLock<Listed> = LazyLock::new(|| Listed {
    common: Tree::of_words(&[
        (SOFTWARE, Kind::Word),
        (LOGIN_WORDS, Kind::Word),
        (SMALL_WORDS, Kind::SmallWord),
    ]),
    ordinary: Tree::of_words(&[(ORDINARY_WORDS, Kind::Word), (FIRST_NAMES, Kind::Word)]),
    rows: Tree::of_rows(),
});

/// The number that these digits write; `None` with anything else among them.
fn number(digits: &[char]) -> Option<u32> {
    digits.iter().try_fold(0_u32, |number, digit| {
        number.checked_mul(10)?.checked_add(digit.to_digit(10)?)
    })
}

/// Whether the four digits are a day and a month, in either order.
fn is_day(digits: &[char]) -> bool {
    let Some((first, second)) = digits.split_at_checked(2) else {
        return false;
    };
    let (Some(first), Some(second)) = (number(first), number(second)) else {
        return false;
    };
    let fits = |day: u32, month: u32| (1..=31).contains(&day) && (1..=12).contains(&month);
    fits(first, second) || fits(second, first)
}

/// Whether the four digits are a year that somebody would pick.
fn is_year(digits: &[char]) -> bool {
    number(digits).is_some_and(|year| (1900..=2099).contains(&year))
}

/// Whether the eight digits are a date: `19870531`, `31051987`, `05311987`.
fn is_date(digits: &[char]) -> bool {
    digits.split_at_checked(4).is_some_and(|(first, second)| {
        (is_year(first) && is_day(second)) || (is_day(first) && is_year(second))
    })
}

/// Whether the six digits are a date: `310587`, `053187`, `870531`.
fn is_short_date(digits: &[char]) -> bool {
    number(digits).is_some()
        && (digits.get(..4).is_some_and(is_day) || digits.get(2..).is_some_and(is_day))
}

/// Every piece that is no word: rows, repetitions, years, dates, and single characters. From each place there are ten at most.
fn other_pieces(password: &[char]) -> Pieces {
    (0..password.len())
        .map(|from| {
            let rest = password.get(from..).unwrap_or_default();
            let mut pieces = Vec::new();
            let mut piece = |length: usize, kind: Kind| {
                pieces.push(Piece {
                    to: from.saturating_add(length),
                    kind,
                });
            };
            let letter = rest
                .first()
                .is_some_and(|c| c.is_alphanumeric() && !c.is_ascii_digit());
            let same = rest
                .iter()
                .take(LONGEST_STEP)
                .take_while(|c| Some(*c) == rest.first())
                .count();
            for length in MIN_ROW..=LISTED.rows.depth(rest).max(same) {
                piece(length, Kind::Other(0));
            }
            // Two equal letters are in many words.
            if same >= 2 && !letter {
                piece(2, Kind::Numbers);
            }
            if rest.get(..4).is_some_and(is_year) {
                piece(4, Kind::Numbers);
            }
            if rest.get(..6).is_some_and(is_short_date) {
                piece(6, Kind::Numbers);
            }
            if rest.get(..8).is_some_and(is_date) {
                piece(8, Kind::Numbers);
            }
            piece(1, Kind::Other(if letter { FREE_LETTER } else { 1 }));
            pieces
        })
        .collect()
}

/// The fewest free characters on a way to a place, for each number of words on that way, up to [`MAX_WORDS`].
#[derive(Debug, Clone, Copy)]
struct Fewest {
    /// On ways without a [`Kind::Word`].
    without: [usize; MAX_WORDS + 1],
    /// On ways with one.
    with: [usize; MAX_WORDS + 1],
}

impl Fewest {
    /// No way leads here.
    const NONE: Self = Self {
        without: [usize::MAX; MAX_WORDS + 1],
        with: [usize::MAX; MAX_WORDS + 1],
    };

    /// Takes the ways of `from` that go on with a piece of this kind, when they are better.
    fn arrive(&mut self, from: &Self, kind: Kind) {
        let keep = |to: &mut [usize], from: &[usize], free: usize| {
            for (to, from) in to.iter_mut().zip(from) {
                *to = (*to).min(from.saturating_add(free));
            }
        };
        // One word more: what was at a number of words is now at the next one.
        match kind {
            Kind::Word => {
                keep(self.with.split_at_mut(1).1, &from.without, 0);
                keep(self.with.split_at_mut(1).1, &from.with, 0);
            }
            Kind::SmallWord => {
                keep(self.without.split_at_mut(1).1, &from.without, 0);
                keep(self.with.split_at_mut(1).1, &from.with, 0);
            }
            Kind::Again => {
                keep(&mut self.without, &from.without, 0);
                keep(&mut self.with, &from.with, 0);
            }
            Kind::Numbers => {
                keep(&mut self.without, &from.without, 1);
                keep(&mut self.with, &from.with, 0);
            }
            Kind::Other(free) => {
                keep(&mut self.without, &from.without, free);
                keep(&mut self.with, &from.with, free);
            }
        }
    }

    /// Whether one of the ways has few enough free characters.
    fn is_easy(&self) -> bool {
        self.without.iter().any(|free| *free <= FREE_WITHOUT_WORD)
            || self.with.iter().any(|free| *free <= FREE_WITH_WORD)
    }
}

/// Goes on from each of the places `from` with every piece that begins there.
fn follow(ways: &mut [Fewest], common: &Pieces, word: &Pieces, from: &RangeInclusive<usize>) {
    for (place, (common, word)) in common.iter().zip(word).enumerate() {
        if !from.contains(&place) {
            continue;
        }
        let here = ways.get(place).copied().unwrap_or(Fewest::NONE);
        for piece in common.iter().chain(word) {
            if let Some(to) = ways.get_mut(piece.to) {
                to.arrive(&here, piece.kind);
            }
        }
    }
}

/// From the first to the last place where a word begins. Before them every way is one without the word, and after them the
/// word is not looked for any more.
fn span(word: &Pieces) -> RangeInclusive<usize> {
    let first = word.iter().position(|pieces| !pieces.is_empty());
    let last = word.iter().rposition(|pieces| !pieces.is_empty());
    first.unwrap_or_default()..=last.unwrap_or_default()
}

/// Whether the text is one short unit again and again, the last time perhaps cut off.
fn repeats_a_unit(password: &[char]) -> bool {
    (1..=MAX_UNIT).any(|unit| {
        password.len() >= unit.saturating_mul(2)
            && password
                .iter()
                .zip(password.iter().skip(unit))
                .all(|(one, next)| one == next)
    })
}

/// The pieces of a password: those that may be combined freely, and for each ordinary word that is in it its places.
struct Parts {
    common: Pieces,
    ordinary: Vec<Pieces>,
}

impl Parts {
    /// Several words that lead from one place to the same other one count once. So the number of pieces from a place depends on
    /// the length of the password and not on how many names there are.
    fn of(password: &[char], names: &[&str]) -> Self {
        let mut common = other_pieces(password);
        let names: Vec<Vec<char>> = names.iter().flat_map(|name| name_words(name)).collect();
        let mut ordinary: BTreeMap<&str, Pieces> = BTreeMap::new();
        for (from, here) in common.iter_mut().enumerate() {
            let rest = password.get(from..).unwrap_or_default();
            for letters in names.iter().filter(|name| begins_with(rest, name)) {
                add_word(here, password, from, letters, Kind::Word);
            }
            for (word, kind) in LISTED.common.words(rest) {
                let letters: Vec<char> = word.chars().collect();
                add_word(here, password, from, &letters, kind);
            }
            here.sort_unstable();
            here.dedup();
            for (word, kind) in LISTED.ordinary.words(rest) {
                let letters: Vec<char> = word.chars().collect();
                let places = ordinary
                    .entry(word)
                    .or_insert_with(|| vec![Vec::new(); password.len()]);
                if let Some(here) = places.get_mut(from) {
                    add_word(here, password, from, &letters, kind);
                }
            }
        }
        let ordinary = ordinary.into_values().collect();
        Self { common, ordinary }
    }

    /// Whether they cover the password from the first to the last character, with one ordinary word at most and few enough free
    /// characters. The common pieces are looked at twice, and once more for each ordinary word between its places.
    fn cover(&self) -> bool {
        let none = vec![Vec::new(); self.common.len()];
        let everywhere = 0..=self.common.len();
        let mut without = vec![Fewest::NONE; self.common.len().saturating_add(1)];
        if let Some(start) = without.first_mut() {
            start.without = [0; MAX_WORDS + 1];
        }
        follow(&mut without, &self.common, &none, &everywhere);
        // The best of the ways with any of the words. They go on alike when the word does not come any more.
        let mut all = without.clone();
        for word in &self.ordinary {
            let mut with = without.clone();
            follow(&mut with, &self.common, word, &span(word));
            for (all, with) in all.iter_mut().zip(&with) {
                all.arrive(with, Kind::Again);
            }
        }
        follow(&mut all, &self.common, &none, &everywhere);
        all.last().is_some_and(Fewest::is_easy)
    }
}

/// Whether somebody who knows `names` (of the account, the instance, the site) guesses this password soon, see the
/// description of the module. The name of the software always counts.
///
/// This takes milliseconds for the longest passwords, so a server does not call it on a thread that serves requests.
#[must_use]
pub fn easy_to_guess(password: &str, names: &[&str]) -> bool {
    let password = without_separators(fold(password));
    if password.len() > MAX_PASSWORD_CHARS {
        return false;
    }
    repeats_a_unit(&password) || Parts::of(&password, names).cover()
}

#[cfg(test)]
#[path = "easy_password_tests.rs"]
mod tests;
