// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! 16b18b coding for FRL (6.5.8): a 16 bit character is split into a 9 bit word (the 9 LSbs) and a 7 bit word (the 7 MSbs), encoded to 10 and 8 bits with a
//! running disparity per lane (RFD -> RMD -> RED, always +-1 or +-3), bit `a` first. The special characters SR and SSB (Table 6-62) are exact.
//!
//! **UNVERIFIED (defined here).** The data code map is `HDMI_16b18b_Coding_v1.xlsx` (two sheets, 9b10b and 7b8b), which is a companion file and not part of the
//! specification text; it was not available. The tables of this module are a DOCUMENTED CONSTRUCTION that satisfies everything the text states about the code and nothing
//! more, so a stream coded here is NOT claimed to be bit-identical to a real HDMI 2.1 device's. The construction rule (the SV reference derives its own tables from the
//! same rule text, not from this code):
//!
//! * A 10 bit word `w` (bit `a` = bit 9 of the number, transmitted first) is *good* when its leading run is <= 4, its trailing run is <= 3, no run is longer than 6 and
//!   it is not of the form `x x x x ~x x x x ? ?` (that exclusion keeps the comma sequences unique after an SSB, see below). An 8 bit word is good when its leading and
//!   trailing runs are <= 3 and no run is longer than 6.
//! * Balanced good words, in ascending numeric order, code the values 0, 1, ...; good words of positive disparity (disparity +2 before +4, then ascending numeric order)
//!   code the following values and their bit complements (negative disparity) are the second code of the same value. 512 (9b) and 128 (7b) values are needed.
//! * With RFD < 0 (RMD < 0 for the 7 bit word) the positive-disparity code is sent, with RFD > 0 the negative one; a balanced code is sent as is. So RMD and RED
//!   are always +-1 or +-3 and the sub-character disparities are in {-4, -2, 0, +2, +4}.
//!
//! Properties the text states and the tests check: SR / SSB bit patterns per RFD sign (Table 6-62), the bit sequences 0b00000001000 and 0b11111110111 occur in
//! SR / SSB characters and in no stream of data characters (checked over all adjacent pairs), RFD / RMD / RED in {+-1, +-3}, every value decodes, encode and decode
//! are inverse over all 65536 characters for every initial RFD.

use std::sync::OnceLock;

/// An unencoded stream item of one lane in one character period.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sym {
    Data(u16),
    Ssb,
    Sr,
}

/// What a lane receiver makes of one 18 bit character.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dec {
    Data(u16),
    Ssb,
    Sr,
    /// Not a character of the code (a data word that is no code word, or a special 10 bit word with a wrong 8 bit word).
    Invalid,
}

/// An encoded FRL character: 18 bits, bit 17 is `a` (transmitted first), bit 0 is `z`.
pub type Enc = u32;

/// Table 6-62: (10 bit, 8 bit) for RFD > 0 and RFD < 0.
pub const SR_POS: (u16, u16) = (0b1100000001, 0b00011110);
pub const SR_NEG: (u16, u16) = (0b0011111110, 0b11100001);
pub const SSB_POS: (u16, u16) = (0b1100000001, 0b00010111);
pub const SSB_NEG: (u16, u16) = (0b0011111110, 0b11101000);

fn runs(w: u32, n: u32) -> (u32, u32, u32) {
    let bits: Vec<u32> = (0..n).map(|i| (w >> (n - 1 - i)) & 1).collect();
    let mut rl: Vec<u32> = vec![1];
    for i in 1..bits.len() {
        if bits[i] == bits[i - 1] {
            *rl.last_mut().unwrap() += 1;
        } else {
            rl.push(1);
        }
    }
    (rl[0], *rl.last().unwrap(), *rl.iter().max().unwrap())
}

fn good10(w: u32) -> bool {
    let (l, t, m) = runs(w, 10);
    if l > 4 || t > 3 || m > 6 {
        return false;
    }
    // x x x x ~x x x x ? ? and its complement
    let b: Vec<u32> = (0..10).map(|i| (w >> (9 - i)) & 1).collect();
    !(b[0] == b[1] && b[1] == b[2] && b[2] == b[3] && b[4] != b[3] && b[5] == b[3] && b[6] == b[3] && b[7] == b[3])
}

fn good8(w: u32) -> bool {
    let (l, t, m) = runs(w, 8);
    l <= 3 && t <= 3 && m <= 6
}

/// Disparity (ones minus zeros) of the `n` bit word `w`.
pub fn disparity(w: u32, n: u32) -> i32 {
    2 * (w & ((1 << n) - 1)).count_ones() as i32 - n as i32
}

struct Code {
    /// value -> (positive-or-balanced code, balanced?)
    enc: Vec<(u16, bool)>,
    /// word -> value + 1 (0: not a code word)
    dec: Vec<u16>,
}

fn build(n: u32, values: usize, good: fn(u32) -> bool) -> Code {
    let mut bal: Vec<u32> = Vec::new();
    let mut pos: Vec<(i32, u32)> = Vec::new();
    for w in 0..(1u32 << n) {
        if !good(w) {
            continue;
        }
        match disparity(w, n) {
            0 => bal.push(w),
            d if d > 0 => pos.push((d, w)),
            _ => {}
        }
    }
    pos.sort();
    assert!(bal.len() + pos.len() >= values, "16b18b construction: {n} bit code has only {} words for {values} values", bal.len() + pos.len());
    let mut enc = Vec::new();
    let mut dec = vec![0u16; 1 << n];
    for v in 0..values {
        if v < bal.len() {
            enc.push((bal[v] as u16, true));
            dec[bal[v] as usize] = v as u16 + 1;
        } else {
            let w = pos[v - bal.len()].1;
            enc.push((w as u16, false));
            dec[w as usize] = v as u16 + 1;
            dec[(!w & ((1 << n) - 1)) as usize] = v as u16 + 1;
        }
    }
    Code { enc, dec }
}

fn tables() -> &'static (Code, Code) {
    static T: OnceLock<(Code, Code)> = OnceLock::new();
    T.get_or_init(|| (build(10, 512, good10), build(8, 128, good8)))
}

/// Code words (9 bit value -> 10 bit word, 7 bit value -> 8 bit word) for a running disparity `rd` (> 0 or < 0) of the front of the sub-character.
fn pick(code: &Code, v: usize, rd: i32, n: u32) -> u16 {
    let (w, bal) = code.enc[v];
    if bal {
        w
    } else if rd < 0 {
        w
    } else {
        !w & ((1 << n) - 1)
    }
}

/// The 16b18b encoder of one lane; the running disparity is never reset (6.5.8).
#[derive(Clone, Copy, Debug)]
pub struct Encoder {
    pub rfd: i32,
}

impl Encoder {
    /// `rfd` is the initial Running Front Disparity: +3, +1, -1 or -3.
    pub fn new(rfd: i32) -> Encoder {
        assert!([3, 1, -1, -3].contains(&rfd), "RFD must be +-1 or +-3");
        Encoder { rfd }
    }

    pub fn encode(&mut self, s: Sym) -> Enc {
        let (w10, w8) = match s {
            Sym::Data(x) => {
                let t = tables();
                let w10 = pick(&t.0, (x & 0x1FF) as usize, self.rfd, 10);
                let rmd = self.rfd + disparity(w10 as u32, 10);
                let w8 = pick(&t.1, (x >> 9) as usize, rmd, 8);
                (w10, w8)
            }
            Sym::Sr => {
                if self.rfd > 0 {
                    SR_POS
                } else {
                    SR_NEG
                }
            }
            Sym::Ssb => {
                if self.rfd > 0 {
                    SSB_POS
                } else {
                    SSB_NEG
                }
            }
        };
        let c = (w10 as u32) << 8 | w8 as u32;
        self.rfd += disparity(w10 as u32, 10) + disparity(w8 as u32, 8);
        debug_assert!([3, 1, -1, -3].contains(&self.rfd));
        c
    }
}

/// Decode one 18 bit character (descrambling is the caller's).
pub fn decode(c: Enc) -> Dec {
    let (w10, w8) = ((c >> 8) as u16 & 0x3FF, c as u16 & 0xFF);
    for (sr, ssb) in [(SR_POS, SSB_POS), (SR_NEG, SSB_NEG)] {
        if w10 == sr.0 {
            return if w8 == sr.1 {
                Dec::Sr
            } else if w8 == ssb.1 {
                Dec::Ssb
            } else {
                Dec::Invalid
            };
        }
    }
    let t = tables();
    let (a, b) = (t.0.dec[w10 as usize], t.1.dec[w8 as usize]);
    if a == 0 || b == 0 { Dec::Invalid } else { Dec::Data((a - 1) | (b - 1) << 9) }
}

/// Disparity of the 10 bit and the 8 bit sub-character of an encoded character.
pub fn disparities(c: Enc) -> (i32, i32) {
    (disparity(c >> 8, 10), disparity(c & 0xFF, 8))
}

/// The number of 9 bit / 7 bit values that have a balanced code (a property of the construction, for the README).
pub fn balanced_counts() -> (usize, usize) {
    let t = tables();
    (t.0.enc.iter().filter(|e| e.1).count(), t.1.enc.iter().filter(|e| e.1).count())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bits(c: Enc, n: u32) -> Vec<u8> {
        (0..n).map(|i| ((c >> (n - 1 - i)) & 1) as u8).collect()
    }

    fn contains_comma(stream: &[u8]) -> bool {
        const A: [u8; 11] = [0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0];
        const B: [u8; 11] = [1, 1, 1, 1, 1, 1, 1, 0, 1, 1, 1];
        stream.windows(11).any(|w| w == A || w == B)
    }

    #[test]
    fn special_characters_are_table_6_62_for_every_rfd() {
        for (rfd, sr, ssb) in [(1, (0b1100000001, 0b00011110), (0b1100000001, 0b00010111)), (3, (0b1100000001, 0b00011110), (0b1100000001, 0b00010111)), (-1, (0b0011111110, 0b11100001), (0b0011111110, 0b11101000)), (-3, (0b0011111110, 0b11100001), (0b0011111110, 0b11101000))] {
            assert_eq!(Encoder::new(rfd).encode(Sym::Sr), (sr.0 as u32) << 8 | sr.1 as u32, "SR rfd {rfd}");
            assert_eq!(Encoder::new(rfd).encode(Sym::Ssb), (ssb.0 as u32) << 8 | ssb.1 as u32, "SSB rfd {rfd}");
        }
        assert_eq!(decode(0b1100000001_00011110), Dec::Sr);
        assert_eq!(decode(0b0011111110_11101000), Dec::Ssb);
        assert_eq!(decode(0b1100000001_11101000), Dec::Invalid);
    }

    #[test]
    fn the_special_characters_keep_the_disparity_in_range_and_contain_a_comma() {
        for rfd in [3, 1, -1, -3] {
            for s in [Sym::Sr, Sym::Ssb] {
                let mut e = Encoder::new(rfd);
                let c = e.encode(s);
                assert!([3, 1, -1, -3].contains(&e.rfd));
                assert!(contains_comma(&bits(c, 18)), "{s:?} rfd {rfd}");
            }
        }
    }

    #[test]
    fn every_character_round_trips_for_every_initial_rfd_with_disparities_in_range() {
        for rfd0 in [3, 1, -1, -3] {
            let mut e = Encoder::new(rfd0);
            // a long walk that visits every character value, with the disparity carried on
            for x in 0..=0xFFFFu32 {
                let before = e.rfd;
                let c = e.encode(Sym::Data(x as u16));
                assert_eq!(decode(c), Dec::Data(x as u16), "value {x:#06x} rfd {rfd0}");
                let (d10, d8) = disparities(c);
                assert!([0, 2, -2, 4, -4].contains(&d10) && [0, 2, -2, 4, -4].contains(&d8));
                let rmd = before + d10;
                assert!([3, 1, -1, -3].contains(&rmd), "RMD {rmd} (value {x:#06x})");
                assert!([3, 1, -1, -3].contains(&e.rfd), "RED {} (value {x:#06x})", e.rfd);
            }
        }
    }

    #[test]
    fn data_words_never_contain_a_comma_next_to_each_other_or_next_to_special_characters() {
        let t = tables();
        let w10: Vec<u32> = (0..1024u32).filter(|w| t.0.dec[*w as usize] != 0).collect();
        let w8: Vec<u32> = (0..256u32).filter(|w| t.1.dec[*w as usize] != 0).collect();
        assert!(w10.len() >= 512 && w8.len() >= 128);
        let mut sp: Vec<Vec<u8>> = Vec::new();
        for (a, b) in [SR_POS, SR_NEG, SSB_POS, SSB_NEG] {
            let mut v = bits(a as u32, 10);
            v.extend(bits(b as u32, 8));
            sp.push(v);
        }
        for &a in &w10 {
            for &b in &w8 {
                let mut x = bits(a, 10);
                x.extend(bits(b, 8));
                assert!(!contains_comma(&x), "{a:010b} {b:08b}");
                let mut y = bits(b, 8);
                y.extend(bits(a, 10));
                assert!(!contains_comma(&y), "{b:08b} {a:010b}");
                // data character, special character, data character
                for s in &sp {
                    let mut z = bits(a, 10);
                    z.extend(bits(b, 8));
                    z.extend(s.iter());
                    let mut z2 = s.clone();
                    z2.extend(bits(a, 10));
                    z2.extend(bits(b, 8));
                    // the only commas are the one inside the special character itself
                    let n = z.windows(11).filter(|w| *w == [0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0] || *w == [1, 1, 1, 1, 1, 1, 1, 0, 1, 1, 1]).count();
                    let n2 = z2.windows(11).filter(|w| *w == [0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0] || *w == [1, 1, 1, 1, 1, 1, 1, 0, 1, 1, 1]).count();
                    assert_eq!((n, n2), (1, 1), "{a:010b} {b:08b} next to a special character");
                }
            }
        }
    }

    #[test]
    fn construction_counts_for_the_readme() {
        let (b9, b7) = balanced_counts();
        assert!(b9 > 200 && b7 > 60, "{b9} {b7}");
    }
}
