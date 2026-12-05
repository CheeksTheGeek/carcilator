// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! FRL mode scrambling (6.5.7): one LFSR per lane (the LFSR of Equation 6-3 / Figure 6-7, i.e. `scramble::lfsr1`), 16 states per FRL character period, seeded
//! with 0xFFFF, 0xFFFE, 0xFFFD, 0xFFFC (lanes 0..3) on every SR character. Anchors: all 16 x 4 values of Table 6-59 and the first LTP words of Table 6-33.

use crate::scramble::lfsr1;

/// Seed of lane `lane` (Table 6-59).
pub fn seed(lane: usize) -> u16 {
    0xFFFF - lane as u16
}

/// 16 LFSR states (one FRL character period).
pub fn adv16(mut s: u16) -> u16 {
    for _ in 0..16 {
        s = lfsr1(s);
    }
    s
}

/// The XOR mask of a state: bit k of the mask is LQ[15 - k] (Table 6-60: SD[k] = D[k] xor LQ[15-k]).
pub fn mask(s: u16) -> u16 {
    s.reverse_bits()
}

/// The `n`th LFSR output of `lane` (Table 6-59: 0 is the seed, 1 the 16th state after it, ...).
pub fn output(lane: usize, n: usize) -> u16 {
    let mut s = seed(lane);
    for _ in 0..n {
        s = adv16(s);
    }
    s
}

/// One lane's LFSR as seen by the transmitter or the receiver.
#[derive(Clone, Copy, Debug)]
pub struct Lfsr {
    lane: usize,
    s: u16,
}

impl Lfsr {
    pub fn new(lane: usize) -> Lfsr {
        Lfsr { lane, s: seed(lane) }
    }
    /// An SR character period: the LFSR is loaded with the seed, which becomes the output used by the NEXT character; its output is not used now.
    pub fn sr(&mut self) {
        self.s = seed(self.lane);
    }
    /// One non-SR character period (data or SSB): returns the state used for this character and advances by 16 states.
    pub fn period(&mut self) -> u16 {
        let v = self.s;
        self.s = adv16(v);
        v
    }
    /// Scramble (or descramble) a 16 bit data character for one period.
    pub fn scramble(&mut self, d: u16) -> u16 {
        d ^ mask(self.period())
    }
    pub fn state(&self) -> u16 {
        self.s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Table 6-59: the seed and the 15 following LFSR output values of each of the four lanes (printed in the specification).
    const T659: [[u16; 16]; 4] = [
        [0xFFFF, 0x4B7C, 0xDDBD, 0xFEFA, 0x0A44, 0xABDC, 0x9B17, 0x67A4, 0xCFDC, 0x5F30, 0xEAD1, 0x5547, 0x693A, 0x883F, 0xF714, 0xC26C],
        [0xFFFE, 0x737D, 0x3838, 0x45B9, 0x8A08, 0x355C, 0xC1F2, 0xA879, 0xA8ED, 0x5064, 0x04D5, 0xBC31, 0x7F85, 0x25CE, 0xFAA5, 0xEEE0],
        [0xFFFD, 0x3B7E, 0x2EB6, 0xB07D, 0x32DD, 0xAEDD, 0x2EDD, 0xC01F, 0x01BE, 0x4198, 0x0ED8, 0xBFAA, 0x4444, 0xEBDC, 0xEC76, 0x9B74],
        [0xFFFC, 0x037F, 0xCB33, 0x0B3E, 0xB291, 0x305D, 0x7438, 0x0FC2, 0x668F, 0x4ECC, 0xE0DC, 0x56DC, 0x52FB, 0x462D, 0xE1C7, 0xB7F8],
    ];

    #[test]
    fn lfsr_matches_table_6_59_on_all_lanes() {
        for (lane, row) in T659.iter().enumerate() {
            for (n, want) in row.iter().enumerate() {
                assert_eq!(output(lane, n), *want, "lane {lane} output {n}");
            }
        }
    }

    #[test]
    fn the_sr_character_loads_the_seed_for_the_next_character_and_every_other_period_advances() {
        let mut l = Lfsr::new(2);
        l.sr();
        assert_eq!(l.period(), 0xFFFD);
        assert_eq!(l.period(), 0x3B7E);
        l.sr();
        assert_eq!(l.state(), 0xFFFD);
    }

    #[test]
    fn scrambling_is_an_involution_and_uses_the_bit_reversed_state() {
        let mut a = Lfsr::new(0);
        let mut b = Lfsr::new(0);
        a.sr();
        b.sr();
        for d in [0u16, 0x1234, 0xFFFF, 0x8001] {
            assert_eq!(b.scramble(a.scramble(d)), d);
        }
        // Table 6-60: SD[0] = D[0] xor LQ[15]: for the seed 0xFFFF every mask bit is 1
        assert_eq!(mask(0xFFFF), 0xFFFF);
        assert_eq!(mask(0x8000), 0x0001);
        assert_eq!(mask(0x0001), 0x8000);
    }
}
