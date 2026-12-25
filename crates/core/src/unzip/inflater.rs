//! DEFLATE, one block at a time.
//!
//! Inside a block every symbol has at most 15 bits and comes to a byte or more, so the work is as much as what goes in and comes out. Between
//! them it is not: a block can be empty, and setting up its codes takes longer than a hundred bytes of text. So whoever
//! unpacks for a stranger has to count the blocks, which the stream interface of `miniz_oxide` does not show.

use miniz_oxide::inflate::TINFLStatus;
use miniz_oxide::inflate::core::inflate_flags::{
    TINFL_FLAG_HAS_MORE_INPUT, TINFL_FLAG_STOP_ON_BLOCK_BOUNDARY,
    TINFL_FLAG_USING_NON_WRAPPING_OUTPUT_BUF,
};
use miniz_oxide::inflate::core::{DecompressorOxide, decompress_with_limit};

/// How far back content can refer to itself.
const REACH: usize = 32_768;

/// What came out last, and room for the next.
const WINDOW: usize = 131_072;

/// There is more input than what is given, it stops behind each block, and the window does not begin again at its front. Each of
/// them is a bit of its own.
const FLAGS: u32 = TINFL_FLAG_HAS_MORE_INPUT
    + TINFL_FLAG_STOP_ON_BLOCK_BOUNDARY
    + TINFL_FLAG_USING_NON_WRAPPING_OUTPUT_BUF;

/// Where a stream is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum At {
    /// In a block. It goes on with more input, or with more room.
    Within,
    /// Behind a block that is not the last.
    Block,
    /// Behind the last one.
    End,
}

/// It is no DEFLATE.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Damaged;

pub(super) struct Inflater {
    state: Box<DecompressorOxide>,
    /// Slides: a reference to before the first byte of a stream is found out only when that byte is at the front.
    window: Vec<u8>,
    filled: usize,
}

impl Inflater {
    pub(super) fn new() -> Self {
        Self {
            state: Box::default(),
            window: vec![0; WINDOW],
            filled: 0,
        }
    }

    /// Begins with another stream.
    pub(super) fn restart(&mut self) {
        self.state.init();
        self.filled = 0;
    }

    /// Unpacks from the front of `input` to the front of `out`, up to the end of the block: how much was taken, and how much came out.
    pub(super) fn read(
        &mut self,
        input: &[u8],
        out: &mut [u8],
    ) -> Result<(usize, usize, At), Damaged> {
        if self.filled == self.window.len() {
            let old = self.filled.saturating_sub(REACH);
            self.window.copy_within(old.., 0);
            self.filled = REACH;
        }
        let (status, taken, given) = decompress_with_limit(
            &mut self.state,
            input,
            &mut self.window,
            self.filled,
            out.len(),
            FLAGS,
        );
        let at = match status {
            TINFLStatus::NeedsMoreInput | TINFLStatus::HasMoreOutput => At::Within,
            TINFLStatus::BlockBoundary => At::Block,
            TINFLStatus::Done => At::End,
            _ => return Err(Damaged),
        };
        let end = self.filled.saturating_add(given);
        if let (Some(from), Some(to)) = (self.window.get(self.filled..end), out.get_mut(..given)) {
            to.copy_from_slice(from);
        }
        self.filled = end;
        Ok((taken, given, at))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Three times the byte before, and there is none.
    const BACK: [u8; 3] = [3, 2, 0];

    fn all(
        inflater: &mut Inflater,
        input: &[u8],
        sizes: (usize, usize),
    ) -> Result<Vec<u8>, Damaged> {
        let (mut rest, mut out, mut buffer) = (input, Vec::new(), vec![0; sizes.1]);
        loop {
            let piece = &rest[..sizes.0.min(rest.len())];
            let (taken, given, at) = inflater.read(piece, &mut buffer)?;
            assert!(taken > 0 || given > 0, "it stays where it is");
            rest = &rest[taken..];
            out.extend(&buffer[..given]);
            if at == At::End {
                return Ok(out);
            }
        }
    }

    #[test]
    fn it_reads_what_was_packed_in_pieces_of_any_size() {
        // Longer than the window, with references as far back as they go.
        let noise: Vec<u8> = (0..REACH)
            .scan(1_u32, |state, _n| {
                *state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                Some(state.to_le_bytes()[3])
            })
            .collect();
        let times = if cfg!(miri) { 1 } else { 9 };
        let content = noise.repeat(times);
        let packed = miniz_oxide::deflate::compress_to_vec(&content, 9);
        let mut inflater = Inflater::new();
        for sizes in [(65_536, 65_536), (1, 40_000), (65_536, 7), (500, 333)] {
            assert_eq!(all(&mut inflater, &packed, sizes).as_ref(), Ok(&content));
            inflater.restart();
        }
    }

    #[test]
    fn nothing_is_before_the_first_byte() {
        let mut inflater = Inflater::new();
        assert_eq!(all(&mut inflater, &BACK, (9, 9)), Err(Damaged));
        // What another stream left is not there either.
        inflater.restart();
        let page = miniz_oxide::deflate::compress_to_vec(b"a page", 6);
        assert_eq!(all(&mut inflater, &page, (9, 9)).unwrap(), b"a page");
        inflater.restart();
        assert_eq!(all(&mut inflater, &BACK, (9, 9)), Err(Damaged));
    }

    #[test]
    fn it_stops_behind_each_block() {
        // Two empty blocks, one with two bytes, and the last.
        let input = [
            0, 0, 0, 255, 255, 0, 0, 0, 255, 255, 0, 2, 0, 253, 255, 8, 9, 3, 0, 77,
        ];
        let (mut inflater, mut out) = (Inflater::new(), [0; 5]);
        let mut rest = &input[..];
        for expected in [
            (5, 0, At::Block),
            (5, 0, At::Block),
            (7, 2, At::Block),
            (2, 0, At::End),
        ] {
            assert_eq!(inflater.read(rest, &mut out), Ok(expected));
            rest = &rest[expected.0..];
        }
        assert_eq!((rest, &out[..2]), (&[77][..], &[8, 9][..]));
        inflater.restart();
        assert_eq!(inflater.read(&[], &mut out), Ok((0, 0, At::Within)));
        assert_eq!(inflater.read(&[7], &mut out), Err(Damaged));
    }
}
