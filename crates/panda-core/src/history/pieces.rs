//! Cutting a large text into pieces by its content (DESIGN.md, "The
//! history database"): a boundary falls where a rolling hash of the last
//! 64 bytes has its top 16 bits zero, so it depends on those bytes only,
//! not on where the text begins. A change in one place changes the piece
//! it falls in (and at most the next, if it moved a boundary); every other
//! piece is cut as before, and is kept once.
//!
//! The hash is a "gear" hash, as FastCDC's (Xia et al., 2016): each byte
//! shifts it left by one and adds a constant chosen by the byte, so a byte
//! has left it 64 bytes later. The constants are fixed (made below from a
//! fixed seed by SplitMix64), the same on every device: the same bytes are
//! cut the same way everywhere, which a sync between devices could use.
//!
//! The parameters bound what a file made to defeat the cutting can do: no
//! piece is shorter than [`MIN`] (but a text's last), none longer than
//! [`MAX`], so a text of `n` bytes has at most `n / MIN + 1` pieces.

use std::ops::Range;

/// No piece is shorter than this, but a text's last.
pub const MIN: usize = 16 << 10;
/// None is longer: a run of bytes with no boundary (zeros, a run the
/// hash never hits) is cut at this length.
pub const MAX: usize = 256 << 10;
/// A boundary is where the hash's top `BITS` bits are zero: once in 2^16
/// places, so a piece is about `MIN` + 64 KiB long on average (measured:
/// DESIGN).
pub const BITS: u32 = 16;
/// The bytes the hash looks at: a byte has left it 64 bytes later.
const WINDOW: usize = 64;

/// The parameters, apart so that the tests can cut small texts finely.
#[derive(Clone, Copy, Debug)]
pub struct Cutter {
    pub min: usize,
    pub max: usize,
    pub bits: u32,
}

/// The parameters every database uses (never per database: two devices
/// must cut alike).
pub const CUTTER: Cutter = Cutter {
    min: MIN,
    max: MAX,
    bits: BITS,
};

/// The gear: a constant for each byte, from SplitMix64 with a fixed seed.
static GEAR: [u64; 256] = gear();

const fn gear() -> [u64; 256] {
    let mut table = [0u64; 256];
    let mut x: u64 = 0x5041_4e44_4120_4344; // "PANDA CD"
    let mut i = 0;
    while i < 256 {
        x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = x;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        table[i] = z ^ (z >> 31);
        i += 1;
    }
    table
}

impl Cutter {
    /// The length of the piece `bytes` begins with.
    fn first(&self, bytes: &[u8]) -> usize {
        if bytes.len() <= self.min {
            return bytes.len();
        }
        let end = bytes.len().min(self.max);
        // the hash begins a window before the first place a piece may
        // end, so that at every place tested it is the hash of the 64
        // bytes before it, whatever came earlier
        let start = self.min - WINDOW;
        let mut h: u64 = 0;
        for (i, &b) in bytes[start..end].iter().enumerate() {
            h = (h << 1).wrapping_add(GEAR[usize::from(b)]);
            if start + i + 1 >= self.min && h >> (64 - self.bits) == 0 {
                return start + i + 1;
            }
        }
        end
    }

    /// The pieces of `bytes`, in order: together, `bytes` exactly.
    pub fn cut(self, bytes: &[u8]) -> impl Iterator<Item = Range<usize>> + '_ {
        assert!(self.min >= WINDOW && self.max >= self.min && (1..64).contains(&self.bits));
        let mut at = 0;
        std::iter::from_fn(move || {
            if at == bytes.len() {
                return None;
            }
            let len = self.first(&bytes[at..]);
            let piece = at..at + len;
            at += len;
            Some(piece)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    /// Small pieces, so that short texts have many.
    const SMALL: Cutter = Cutter {
        min: 64,
        max: 1024,
        bits: 7,
    };

    /// Bytes that look random, the same at every run.
    fn noise(len: usize, seed: u64) -> Vec<u8> {
        let mut x = seed;
        (0..len)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                x as u8
            })
            .collect()
    }

    fn pieces(c: Cutter, bytes: &[u8]) -> Vec<&[u8]> {
        c.cut(bytes).map(|r| &bytes[r]).collect()
    }

    fn check_lengths(c: Cutter, bytes: &[u8]) {
        let p = pieces(c, bytes);
        for (i, piece) in p.iter().enumerate() {
            assert!(piece.len() <= c.max);
            assert!(
                piece.len() >= c.min || i + 1 == p.len(),
                "piece {i} of {}",
                p.len()
            );
            assert!(!piece.is_empty());
        }
        assert_eq!(p.concat(), bytes);
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(400))]

        /// Any bytes cut and put together give the bytes; no piece is
        /// shorter than the minimum (but the last) or longer than the
        /// maximum.
        #[test]
        fn any_bytes_cut_and_put_together(bytes in prop::collection::vec(any::<u8>(), 0..20_000)) {
            check_lengths(SMALL, &bytes);
        }

        /// Few distinct bytes (runs, repeats): the hash hits seldom or
        /// always, and the bounds hold.
        #[test]
        fn runs_and_repeats(bytes in prop::collection::vec(prop::sample::select(vec![0u8, 1, b'a', 0xff]), 0..20_000)) {
            check_lengths(SMALL, &bytes);
        }

        /// An insertion changes the pieces around it only: every piece that
        /// begins a window past the insertion's end and past the piece
        /// after it is a piece of the text before, and they end alike.
        #[test]
        fn boundaries_are_stable_under_an_insertion(
            seed in 1u64..u64::MAX,
            at in 0usize..20_000,
            inserted in prop::collection::vec(any::<u8>(), 1..300),
        ) {
            let before = noise(20_000, seed);
            let mut after = before.clone();
            after.splice(at..at, inserted.iter().copied());
            let old = pieces(SMALL, &before);
            let new = pieces(SMALL, &after);
            // the pieces before the insertion's own piece are the same
            let same_start = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
            let start_len: usize = old[..same_start].iter().map(|p| p.len()).sum();
            prop_assert!(start_len + SMALL.max >= at);
            // and from some piece on, the rest are the same pieces
            let same_end = old.iter().rev().zip(new.iter().rev()).take_while(|(a, b)| a == b).count();
            let end_len: usize = new[new.len() - same_end..].iter().map(|p| p.len()).sum();
            let changed = after.len() - start_len - end_len;
            // what differs is the insertion and at most a few pieces
            prop_assert!(changed <= inserted.len() + 3 * SMALL.max, "{changed} bytes in new pieces");
        }
    }

    /// With the real parameters: a megabyte's pieces, put together, and
    /// cut again after an insertion: only the pieces around it are new.
    #[test]
    fn the_real_parameters() {
        let before = noise(3 << 20, 7);
        check_lengths(CUTTER, &before);
        let old = pieces(CUTTER, &before);
        assert!(old.len() > 20, "{} pieces", old.len());
        let mut after = before.clone();
        after.splice(1_500_000..1_500_000, *b"one cell's change");
        let new = pieces(CUTTER, &after);
        let kept = new.iter().filter(|p| old.contains(p)).count();
        assert!(kept + 2 >= new.len(), "{kept} of {} pieces kept", new.len());
    }

    /// A text no longer than the minimum is one piece; zeros are cut at
    /// the maximum.
    #[test]
    fn edges() {
        assert!(pieces(CUTTER, b"").is_empty());
        assert_eq!(pieces(CUTTER, &[1; MIN]).len(), 1);
        let zeros = vec![0u8; 3 * MAX + 5];
        let p = pieces(CUTTER, &zeros);
        assert_eq!(
            p.iter().map(|p| p.len()).collect::<Vec<_>>(),
            [MAX, MAX, MAX, 5]
        );
    }

    /// The gear's constants and the cuts are fixed: two devices, and two
    /// builds, cut alike. (A change here makes every large text's pieces
    /// new: nothing is misread, but nothing is shared with the pieces
    /// before.)
    #[test]
    fn the_gear_is_fixed() {
        assert_eq!(
            (GEAR[0], GEAR[255]),
            (0x2d1e_3ead_2531_360e, 0x430e_25c5_30d9_fc75)
        );
        let cuts: Vec<usize> = CUTTER.cut(&noise(1 << 20, 3)).map(|r| r.end).collect();
        assert_eq!(
            cuts,
            [
                84277, 198016, 235343, 285780, 322379, 370847, 439198, 578767, 612643, 665936,
                916468, 950966, 996516, 1029202, 1048576
            ]
        );
    }
}
