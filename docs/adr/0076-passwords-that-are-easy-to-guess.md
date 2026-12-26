# ADR 0076: A new password that is easy to guess is refused by rules of our own, without a list of leaked ones

- Status: Accepted
- Date: 2026-12-26
- Decided in: issue [#513](https://github.com/Mozra-the-great/stuffcloud/issues/513)
- Adds to the password policy of [ADR 0005](0005-auth-model.md) and to the rule for sites in [ADR 0063](0063-the-password-of-a-site.md); both stay as they are

## Context

- With the defaults an instance accepted `password1234`: it is long enough and neither the login name nor the address. Only a file of the operator (`STUFFCLOUD_PASSWORD_BLOCKLIST_FILE`) refused it.
- The owner decided on 2026-12-25 that a short list is part of the program and holds by default, and asked whether one with a compatible licence could be kept up to date automatically.
- The public lists come from leaked accounts. [SecLists](https://github.com/danielmiessler/SecLists) states MIT for its repository, but it collected the files elsewhere. For the two big ones (the 100,000 of the NCSC, the lists of xato) we found no licence
  of the source itself, only reports in the press that the author of the second gave it to the public domain. That is not enough for `docs/THIRD-PARTY-ASSETS.md`.
- A plain list of 12 characters and more is also a poor tool: people reach that length with a common word and an ending, and there are more endings than a list has lines.

## Decision

1. **Rules of our own** (`crates/core/src/easy_password.rs`): a password is refused only when **all** of it can be taken apart into pieces that are tried first. The pieces are
   - words that people write into such a form ("password", "admin", "welcome", with small words around them), and names (number 3);
   - at most **one** ordinary word or first name, however often;
   - rows of keys, letters and digits, repetitions, years and dates;
   - three words at most in all, where the same one again and again counts once;
   - four more digits or signs next to a word, two without one. A letter counts as two. Without a word a year, a date and a pair of equal digits count as one, because long random numbers have them by chance.

   The words are about 2,000, German and English, about 16 KB in the program, and nothing is loaded or hashed. They were written for this from general knowledge. The lists named below were used to measure, and what was missed showed which kinds of words were missing (teams,
   bands, brands, places and so on). No list was copied, and there is no data of persons.
2. **The rule against false alarms**: a word is enough when three of its letters or more are in none of these pieces, and so are two different ordinary ones, or four words of any kind. So a passphrase passes, even one like "the new secret password", of which each word is known.
3. **Names** count like the word "password": the login name, the parts of the e-mail address, "stuffcloud", and the host of the app address with its parts. There is no setting for a name of the instance, so its address is its name. For the password
   of a site, the name and the address of the site count too. A part of a name with fewer than three characters is ignored: it would be found by chance everywhere, so a very short name refuses nothing.
4. **How it is compared**: NFKC, without case and accents, and a digit or sign that is often written for a letter counts as that letter too (`P@ssw0rd`). Spaces and `-_.,` between the pieces are ignored, but only if eight characters remain and at most a third of
   the password goes. A password that is made of signs stays what it is. What is hashed does not change.
5. **Everywhere a password is set**: sign-up, invitation, reset, change, the first admin, and the password of a site through the API and on the host. The minimum lengths stay (12 for accounts, 8 for sites).
6. **Existing passwords go on working**, at the login and at the step-up: nothing is checked there. The password in the variables of the first admin is checked only while that account is still to be made. Later the variables are ignored, and an instance that
   still has them must start after an update.
7. **The file of the operator adds to this.** It is compared exactly, as before.
8. **The answer says why and what helps** (another word or two), and never which part was found. The web app has no copy of the words.
9. **The work is bounded**: at most 256 characters, and the ways to take them apart are counted place by place instead of tried one after the other. The longest password with the most ways takes 2.4 ms (release build).

## What it covers

Measured on 2026-12-26 with two files of SecLists (`100k-most-used-passwords-NCSC.txt`, `xato-net-10-million-passwords-100000.txt`), without any name. Each number is "refused of those that are long enough".

| Among the first | NCSC, 8 characters (sites) | xato, 8 characters | NCSC, 12 characters (accounts) | xato, 12 characters |
|---|---|---|---|---|
| 1,000 lines | 297 of 335 (89 %) | 176 of 203 (87 %) | 5 of 9 | none is long enough |
| 10,000 lines | 2,277 of 3,884 (59 %) | 2,202 of 3,336 (66 %) | 48 of 72 (67 %) | 17 of 24 (71 %) |
| 100,000 lines | 24,182 of 47,324 (51 %) | 24,182 of 39,329 (61 %) | 389 of 1,212 (32 %) | 199 of 488 (41 %) |

What is missed: words of other languages, Russian words typed on an English keyboard, rarer names and words, and strings that look random and are on the lists because of programs that used them. An operator who wants those refused gives a file.

False alarms, with 50,000 random passwords per kind (fewer where some were too short), and names of an account and an instance:

| Random password | Refused |
|---|---|
| 3 or 4 words, together or with spaces | 0 of 199,992 |
| 2 words, at least 12 characters | 122 of 89,905 (0.14 %) |
| 1 word, at least 8 characters | 880 of 21,376 (4 %) |
| 12 or 16 letters and digits | 1 of 100,000 |
| 12 or 16 letters, digits and signs | 0 of 100,000 |
| 8 letters and digits; 8 letters, digits and signs | 43 and 8 of 50,000 |
| 8, 12 and 16 digits | 17 %, 5 % and 2 % |

The passphrases are made of the long word list of the EFF (7,776 words). A single common word is refused on purpose. A number made of random digits is refused now and then because it happens to consist of rows and dates; the answer says what helps, and one more word
is better than any of these digits.

## A list that is kept up to date

Nothing of this is built. A list may be included when its source itself states a licence that is compatible with the GPL-3.0, it has passwords only (no names or addresses of accounts), and somebody maintains it. Then there are three ways:

| Way | What it means | Judgement |
|---|---|---|
| With each release | A pinned file with a hash and a row in `docs/THIRD-PARTY-ASSETS.md`, renewed by a pull request | The best one for a list with a licence: nothing goes out, and a review sees each change. We found no such list |
| Fetched by the instance | An option of the operator, off by default, with a fixed address, a limit of the size and a check of the file | Tells the source that the instance exists and when it runs. A file that is replaced there would refuse good passwords or none, so it needs a signature or a hash, which again needs somebody who maintains it |
| A question to a service for each new password | An option, off by default. Pwned Passwords takes the first 5 hexadecimal digits of the SHA-1 of a password and answers with the ends of all hashes that begin so; its [documentation](https://haveibeenpwned.com/API/v3) says that there are no licensing or attribution requirements | Covers by far the most. The service learns the address of the instance, when somebody sets a password, and 20 bits of its hash: one of about a million groups. Neither the password nor its whole hash goes out, but whoever has the later hash or a short list of candidates can use the group to sort them. It would be the second outside request of the server besides mail and the sign-in provider, needs a timeout and a decision what happens without an answer, and SHA-1 in the crypto gate |

The same service offers its hashes for download. An operator can make a file from any such source today, but `STUFFCLOUD_PASSWORD_BLOCKLIST_FILE` takes passwords, not hashes. Reading hashes would be the smallest useful next step.

## Consequences

- Positive: the first guesses fail on every instance, without a file and without a request to anybody.
- Positive: endings do not help. `password2027!` is refused in 2027 too.
- Negative: whoever uses one common word with a number for a site has to add a word.
- Negative: it is no check against leaked passwords. OWASP ASVS 6.2.12 stays open without a file of the operator, and 6.2.4 is met only in part.
- Negative: a word list has to be cared for. A missed kind of word is a change of the list, not of the rule.

## Alternatives considered

- **SecLists as it is**: the best coverage, but the origin of the licence is not clear, and the data is from leaks.
- **zxcvbn or a port of it**: an estimate instead of a rule, with a word list from the same leaks, and a dependency. Nobody could say in one sentence why a password is refused.
- **Refusing every password that contains a common word**: would refuse passphrases.
- **Two ordinary words count as easy too**: a few hundred thousand pairs are not many, but the rule would hit short passphrases, and the waits after wrong passwords (ADR 0005, ADR 0073) make so many guesses slow.

## Links

- [ADR 0005](0005-auth-model.md), [ADR 0063](0063-the-password-of-a-site.md), [docs/security/auth.md](../security/auth.md) (section 6, V6.2)
