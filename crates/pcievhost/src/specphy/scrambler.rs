// SPDX-License-Identifier: GPL-3.0-or-later
//! The 128b/130b and 1b/1b data scrambler of PCIe Base 6.0 4.2.2.4 (pp.332-333, Fig 4-18) with the per-lane seeds of the
//! specification. Unlike `codec_gen3` (which packs the keystream MSB first and derives its seeds from an arbitrary base) this
//! one is KAT-checked against Appendix C.2: a byte is scrambled LSB first.

/// Galois feedback mask for G(X) = X^23 + X^21 + X^16 + X^8 + X^5 + X^2 + 1 (taps 21, 16, 8, 5, 2, 0).
pub const FEEDBACK: u32 = (1 << 21) | (1 << 16) | (1 << 8) | (1 << 5) | (1 << 2) | 1;
/// 23-bit register mask.
pub const MASK: u32 = 0x7F_FFFF;
/// Seeds by lane number modulo 8 (4.2.2.4 p.332).
pub const SEEDS: [u32; 8] = [0x1DBFBC, 0x0607BB, 0x1EC760, 0x18C0DB, 0x010F12, 0x19CFC9, 0x0277CE, 0x1BB807];

/// Seed of a lane (`lane` is the lane number the Lane had when the Link first entered Configuration.Idle).
pub fn lane_seed(lane: usize) -> u32 {
    SEEDS[lane % 8]
}

/// Advance the register by 8 bit times. Returns the new register and the 8 keystream bits, bit i = the i-th bit produced (so
/// bit 0 scrambles bit 0 of the byte, the first bit on the wire).
pub fn advance8(mut r: u32) -> (u32, u8) {
    let mut ks = 0u8;
    for i in 0..8 {
        let out = (r >> 22) & 1;
        ks |= (out as u8) << i;
        r = (r << 1) & MASK;
        if out != 0 {
            r ^= FEEDBACK;
        }
    }
    (r, ks)
}

/// One lane's LFSR.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lfsr {
    /// Current register (what a Standard SKP OS carries).
    pub state: u32,
    seed: u32,
}

impl Lfsr {
    /// A register at the seed of lane `lane`.
    pub fn new(lane: usize) -> Self {
        let seed = lane_seed(lane);
        Lfsr { state: seed, seed }
    }

    /// The lane's seed.
    pub fn seed(&self) -> u32 {
        self.seed
    }

    /// Back to the seed (after the last symbol of an EIEOS, on Recovery / link up).
    pub fn reset(&mut self) {
        self.state = self.seed;
    }

    /// Advance 8 bit times and return the keystream byte (scrambling and descrambling are the same XOR).
    pub fn step(&mut self) -> u8 {
        let (n, ks) = advance8(self.state);
        self.state = n;
        ks
    }

    /// Scramble (or descramble) one byte and advance.
    pub fn scramble(&mut self, b: u8) -> u8 {
        b ^ self.step()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Appendix C.2 (3.0 p.813, 6.0 p.1547): first row of the 128-entry LFSR table and the scrambled 00h stream, lane 0.
    const LFSR0: [u32; 16] = [
        0x1DBFBC, 0x498C2E, 0x1186E9, 0x0FC5AD, 0x7CB75D, 0x3D8DA2, 0x0ECC8F, 0x379717, 0x046BDF, 0x21D462, 0x423FCE, 0x5177D6, 0x1447EF,
        0x67CBA0, 0x794F7A, 0x6CA2AF,
    ];
    const SCR0: [u8; 16] = [0x6C, 0xBD, 0x94, 0x98, 0x53, 0xC6, 0xD8, 0xCE, 0x50, 0x6A, 0x75, 0xC1, 0x04, 0x4F, 0xC3, 0x07];

    #[test]
    fn lane0_matches_the_appendix_c2_excerpt() {
        let mut l = Lfsr::new(0);
        for i in 0..16 {
            assert_eq!(l.state, LFSR0[i], "lfsr {i}");
            assert_eq!(l.scramble(0), SCR0[i], "scrambled 00h {i}");
        }
        // last row of the table (entries 0x78..0x7F): reached after 120 advances
        let mut l = Lfsr::new(0);
        for _ in 0..120 {
            l.step();
        }
        assert_eq!(l.state, 0x2833BF);
        l.step();
        assert_eq!(l.state, 0x73F640);
    }

    /// The whole 128 + 128 entry tables of Appendix C.2, when the extracted spec text is on disk (never in git).
    #[test]
    fn lane0_matches_the_full_appendix_when_the_text_is_present() {
        let Ok(txt) = std::fs::read_to_string("/mnt/ssd/carc-models-specs/pcie-base/phy/pcie3.txt") else { return };
        let at = txt.find("C.2.          128b/130b Data Scrambling Example").expect("C.2 heading");
        let (mut lf, mut sc) = (vec![], vec![]);
        for line in txt[at..].lines().take(400) {
            let w: Vec<&str> = line.split_whitespace().collect();
            if w.len() == 9 && w[0].len() == 2 && w[1].len() == 6 && u32::from_str_radix(w[0], 16).is_ok() {
                lf.extend(w[1..].iter().map(|x| u32::from_str_radix(x, 16).unwrap()));
            } else if w.len() == 17 && w[0].len() == 2 && w[1].len() == 2 {
                sc.extend(w[1..].iter().map(|x| u8::from_str_radix(x, 16).unwrap()));
            }
        }
        assert_eq!((lf.len(), sc.len()), (128, 128));
        let mut l = Lfsr::new(0);
        for i in 0..128 {
            assert_eq!(l.state, lf[i], "lfsr {i:#x}");
            assert_eq!(l.scramble(0), sc[i], "scr {i:#x}");
        }
    }

    #[test]
    fn seeds_follow_the_fig_4_19_xor_relations() {
        let s = SEEDS;
        assert_eq!(s[0], s[1] ^ s[7]);
        assert_eq!(s[2], s[1] ^ s[3]);
        assert_eq!(s[4], s[3] ^ s[5]);
        assert_eq!(s[6], s[5] ^ s[7]);
        assert_eq!(lane_seed(9), s[1]);
    }

    #[test]
    fn scrambling_is_an_involution_from_equal_states() {
        let mut a = Lfsr::new(3);
        let mut b = Lfsr::new(3);
        for x in 0..=255u8 {
            assert_eq!(b.scramble(a.scramble(x)), x);
        }
    }
}
