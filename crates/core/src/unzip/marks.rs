//! Where another program would begin to read an archive.
//!
//! [`super`] reads from the front. Most programs look for the end first, by its mark, and go on from there, and they do not agree
//! where to look: the last mark in the file, the first of the last 64 KiB, the locator of a ZIP64 end 20 bytes before the end or anywhere near it, whether
//! the end asks for it or not. Comments, extra fields, numbers and the files themselves can have such a mark in them, and then
//! two programs unpack two different sites. So this does not follow the records: it sees every byte of the archive in its order, and at the
//! end there must be no place where any of them would begin but the ones that were read.

use std::collections::VecDeque;

use super::{END, LINE, LOCATOR, WIDE_END};

/// How far from its last byte programs look into an archive: an end with the longest comment is 65 557 bytes long, and some
/// look a little further.
const TAIL: usize = 131_072;

/// Every byte of an archive, as far as another program would look for its beginning there.
pub(super) struct Marks {
    /// How many bytes there were.
    at: u64,
    /// The last four.
    last: [u8; 4],
    /// Where a mark of a line or of a ZIP64 end is, in this order: only there an end or a locator leads to something.
    places: Vec<u64>,
    /// How many of them are remembered.
    most: usize,
    /// Whether there were more.
    more: bool,
    tail: VecDeque<u8>,
}

/// The number at `at`, or zero when there is none.
fn number<const N: usize>(bytes: &[u8], at: usize) -> [u8; N] {
    bytes
        .get(at..)
        .and_then(|rest| rest.first_chunk())
        .copied()
        .unwrap_or([0; N])
}

fn count(bytes: usize) -> u64 {
    u64::try_from(bytes).unwrap_or(u64::MAX)
}

impl Marks {
    /// `most`: how many places are remembered, eight bytes each. An archive with more of them must have none to begin at in its files.
    pub(super) const fn new(most: usize) -> Self {
        Self {
            at: 0,
            last: [0; 4],
            places: Vec::new(),
            most,
            more: false,
            tail: VecDeque::new(),
        }
    }

    /// Notes the next bytes of the archive.
    pub(super) fn saw(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.at = self.at.saturating_add(1);
            let [_oldest, before @ ..] = self.last;
            let [first, second, third] = before;
            self.last = [first, second, third, byte];
            let mark = u32::from_le_bytes(self.last);
            if mark == LINE || mark == WIDE_END {
                if self.places.len() == self.most {
                    self.more = true;
                } else {
                    self.places.push(self.at.saturating_sub(4));
                }
            }
        }
        self.tail.extend(bytes);
        let old = self.tail.len().saturating_sub(TAIL);
        drop(self.tail.drain(..old));
    }

    /// How many places are remembered, eight bytes each.
    pub(super) const fn remembered(&self) -> usize {
        self.places.len()
    }

    /// Whether something that a program could read is at this place.
    fn is_begun_at(&self, place: u64) -> bool {
        self.more || self.places.binary_search(&place).is_ok()
    }

    /// Whether another program could begin at a place that is none of `read`. `directory` is where the directory begins. From there on
    /// nothing may look like an end. Before it are the files: an archive among them has an end too, but what that says
    /// counts from its own first byte, so it leads to nothing here.
    pub(super) fn are_ambiguous(&mut self, directory: u64, read: &[u64]) -> bool {
        let first = self.at.saturating_sub(count(self.tail.len()));
        let tail: &[u8] = self.tail.make_contiguous();
        let begins = tail
            .windows(4)
            .enumerate()
            .filter_map(|(index, window)| {
                let mark = u32::from_le_bytes(number(window, 0));
                let place = first.saturating_add(count(index));
                let leads_to = match mark {
                    END => u32::from_le_bytes(number(tail, index.saturating_add(16))).into(),
                    LOCATOR => u64::from_le_bytes(number(tail, index.saturating_add(8))),
                    // Nobody looks for it among the files.
                    WIDE_END if place >= directory => 0,
                    _ => return None,
                };
                (!read.contains(&place)).then_some((place, leads_to))
            })
            .collect::<Vec<_>>();
        begins
            .into_iter()
            .any(|(place, leads_to)| place >= directory || self.is_begun_at(leads_to))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Something that ends at a place that leads to `to`.
    fn end(to: u32) -> Vec<u8> {
        [&END.to_le_bytes()[..], &[0; 12], &to.to_le_bytes(), &[0; 2]].concat()
    }

    fn locator(to: u64) -> Vec<u8> {
        [
            &LOCATOR.to_le_bytes()[..],
            &[0; 4],
            &to.to_le_bytes(),
            &[0; 4],
        ]
        .concat()
    }

    /// Whether `bytes` are ambiguous, however they come.
    fn ambiguous(bytes: &[u8], directory: u64, read: &[u64], most: usize) -> bool {
        let say = |size: usize| {
            let mut marks = Marks::new(most);
            for piece in bytes.chunks(size) {
                marks.saw(piece);
            }
            marks.are_ambiguous(directory, read)
        };
        let whole = say(bytes.len());
        assert_eq!(say(3), whole);
        whole
    }

    #[test]
    fn among_the_files_a_mark_has_to_lead_somewhere() {
        for mark in [LINE, WIDE_END] {
            let file = [&[7; 5][..], &mark.to_le_bytes(), &[7; 9]].concat();
            for (to, leads) in [(4, false), (5, true), (6, false)] {
                for begin in [end(to), locator(to.into())] {
                    let all = [&file[..], &begin].concat();
                    assert_eq!(ambiguous(&all, 1_000, &[], 9), leads, "{mark:x} {to}");
                    // It was read.
                    assert!(!ambiguous(&all, 1_000, &[18], 9));
                    assert_eq!(ambiguous(&all, 1_000, &[17], 9), leads);
                }
            }
        }
        // A header is no place to begin, and neither is a ZIP64 end that nothing leads to.
        let header = [&super::super::LOCAL.to_le_bytes()[..], &end(0)].concat();
        assert!(!ambiguous(&header, 1_000, &[], 9));
        assert!(!ambiguous(&WIDE_END.to_le_bytes(), 1, &[], 9));
    }

    #[test]
    fn behind_the_files_no_mark_may_be() {
        for mark in [END, LOCATOR, WIDE_END] {
            let all = [&[7; 5][..], &mark.to_le_bytes()].concat();
            assert!(ambiguous(&all, 5, &[], 9), "{mark:x}");
            assert!(ambiguous(&all, 4, &[], 9), "{mark:x}");
            assert!(!ambiguous(&all, 6, &[], 9), "{mark:x}");
            assert!(!ambiguous(&all, 0, &[1, 5], 9), "{mark:x}");
            assert!(!ambiguous(&all[..8], 0, &[], 9), "{mark:x}");
        }
        for mark in [LINE, super::super::LOCAL, super::super::DESCRIPTOR] {
            assert!(!ambiguous(&mark.to_le_bytes(), 0, &[], 9), "{mark:x}");
        }
    }

    #[test]
    fn what_cannot_be_remembered_is_refused_when_it_counts() {
        let two = LINE.to_le_bytes().repeat(2);
        let all = [&two[..], &end(1)].concat();
        assert!(!ambiguous(&all, 1_000, &[], 2));
        assert!(ambiguous(&all, 1_000, &[], 1));
        assert!(!ambiguous(&two, 1_000, &[], 1));
    }

    #[test]
    fn it_looks_far_enough_and_forgets_the_rest() {
        let with = |behind: usize| {
            let mut marks = Marks::new(9);
            marks.saw(&END.to_le_bytes());
            marks.saw(&vec![0; behind]);
            assert!(marks.tail.len() <= TAIL);
            marks.are_ambiguous(0, &[])
        };
        assert!(with(TAIL - 4));
        assert!(!with(TAIL - 3));
    }
}
