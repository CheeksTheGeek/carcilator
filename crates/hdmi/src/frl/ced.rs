// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! FRL character error detection (6.6) and the SCDC Character Error Detection registers 0x50 .. 0x5A (Table 10-24, 10.4.1.8).
//!
//! Detection (6.6.1): for every character the sink computes RMD (the running disparity after the 10 bit word) and RED (after the 8 bit word); a value above +3 (below -3)
//! is reset to +3 (-3) and that character counts as ONE error however many resets it needed. Only this clamp is an error: a character that decodes to nothing is not
//! counted here (the RS code deals with it).
//!
//! Defined here: the sink does not know the transmitter's initial RFD, so it keeps the set of running disparities (+-1, +-3) that are still consistent with the stream
//! (initially all four, from the moment the lane lock enables checking). A character is an error when it overruns +-3 under EVERY remaining hypothesis; the
//! hypotheses then continue from the clamped values, exactly the single-value rule of 6.6.1 applied to each. On an error-free stream the true hypothesis is never
//! clamped, so a clean stream never counts an error.

use super::c16b18b::{Enc, disparities};

/// The per-lane running disparity checker.
#[derive(Clone, Copy, Debug)]
pub struct LaneCed {
    /// Hypotheses for the running disparity: bit `(v + 3) / 2` for v in {-3, -1, 1, 3}.
    hyp: u8,
}

impl Default for LaneCed {
    fn default() -> LaneCed {
        LaneCed { hyp: 0b1111 }
    }
}

fn clamp(v: i32) -> (i32, bool) {
    if v > 3 {
        (3, true)
    } else if v < -3 {
        (-3, true)
    } else {
        (v, false)
    }
}

impl LaneCed {
    pub fn new() -> LaneCed {
        LaneCed::default()
    }

    /// Forget the hypotheses (checking was off).
    pub fn restart(&mut self) {
        self.hyp = 0b1111;
    }

    /// The hypotheses still alive, as running disparity values.
    pub fn hypotheses(&self) -> Vec<i32> {
        (0..4).filter(|i| self.hyp >> i & 1 != 0).map(|i| 2 * i - 3).collect()
    }

    /// One received character; true when it is a character error under 6.6.1.
    pub fn step(&mut self, c: Enc) -> bool {
        let (d10, d8) = disparities(c);
        let mut clean = 0u8;
        let mut all = 0u8;
        for i in 0..4 {
            if self.hyp >> i & 1 == 0 {
                continue;
            }
            let h = 2 * i as i32 - 3;
            let (rmd, e1) = clamp(h + d10);
            let (red, e2) = clamp(rmd + d8);
            let bit = 1u8 << ((red + 3) / 2);
            all |= bit;
            if !(e1 || e2) {
                clean |= bit;
            }
        }
        if clean != 0 {
            self.hyp = clean;
            false
        } else {
            self.hyp = all;
            true
        }
    }
}

/// The CED / RSCC counters of a sink with their Valid flags (6.6.2, 6.5.4.3).
#[derive(Clone, Debug, Default)]
pub struct Counters {
    pub ced: [u16; 4],
    pub valid: [bool; 4],
    pub rscc: u16,
    pub rs_valid: bool,
}

/// Counters saturate here (15 bits).
pub const MAX: u16 = 0x7FFF;

impl Counters {
    pub fn new() -> Counters {
        Counters::default()
    }
    /// The Valid flag of a lane is set as soon as error checking starts; a 0 to 1 transition clears the counter (10.4.1.8). It is never cleared by a loss of lock.
    pub fn start_lane(&mut self, lane: usize) {
        if !self.valid[lane] {
            self.ced[lane] = 0;
            self.valid[lane] = true;
        }
    }
    pub fn start_rs(&mut self) {
        if !self.rs_valid {
            self.rscc = 0;
            self.rs_valid = true;
        }
    }
    pub fn error(&mut self, lane: usize) {
        if self.valid[lane] && self.ced[lane] < MAX {
            self.ced[lane] += 1;
        }
    }
    pub fn correction(&mut self, n: usize) {
        if self.rs_valid {
            self.rscc = (self.rscc as usize + n).min(MAX as usize) as u16;
        }
    }
    /// The registers 0x50 .. 0x5A: lane 0..2 (low, high | Valid << 7), the checksum (0x56), lane 3, the RSCC. The checksum is chosen so that the byte sum of 0x50 .. 0x56
    /// (3 lanes, FRL_Rate <= 2) or 0x50 .. 0x58 (4 lanes) is zero.
    pub fn registers(&self, four_lane: bool) -> [u8; 11] {
        let mut r = [0u8; 11];
        for lane in 0..3 {
            r[2 * lane] = self.ced[lane] as u8;
            r[2 * lane + 1] = (self.ced[lane] >> 8) as u8 & 0x7F | u8::from(self.valid[lane]) << 7;
        }
        r[7] = self.ced[3] as u8;
        r[8] = (self.ced[3] >> 8) as u8 & 0x7F | u8::from(self.valid[3]) << 7;
        r[9] = self.rscc as u8;
        r[10] = (self.rscc >> 8) as u8 & 0x7F | u8::from(self.rs_valid) << 7;
        let mut sum = 0u8;
        for &b in &r[0..6] {
            sum = sum.wrapping_add(b);
        }
        if four_lane {
            sum = sum.wrapping_add(r[7]).wrapping_add(r[8]);
        }
        r[6] = 0u8.wrapping_sub(sum);
        r
    }
    /// The Source reads the registers: the counters are cleared immediately after (6.6.2, 6.5.4.3); the Valid flags stay.
    pub fn read(&mut self, four_lane: bool) -> [u8; 11] {
        let r = self.registers(four_lane);
        self.ced = [0; 4];
        self.rscc = 0;
        r
    }
}

#[cfg(test)]
mod tests {
    use super::super::c16b18b::{Encoder, Sym};
    use super::*;

    fn stream(rfd: i32, n: usize) -> Vec<Enc> {
        let mut e = Encoder::new(rfd);
        let mut s = 0x2468ACE1u32;
        (0..n)
            .map(|i| {
                s = s.wrapping_mul(1664525).wrapping_add(1013904223);
                if i % 700 == 0 { e.encode(Sym::Ssb) } else { e.encode(Sym::Data((s >> 8) as u16)) }
            })
            .collect()
    }

    #[test]
    fn a_clean_stream_never_counts_an_error_for_any_initial_rfd() {
        for rfd in [3, 1, -1, -3] {
            let mut ced = LaneCed::new();
            let errs = stream(rfd, 20000).iter().filter(|&&c| ced.step(c)).count();
            assert_eq!(errs, 0, "initial RFD {rfd}");
            assert_eq!(ced.hypotheses().len(), 1, "the hypotheses collapse to the true running disparity");
        }
    }

    #[test]
    fn a_disparity_error_is_counted_once_per_character() {
        // a character whose 10 bit word is all ones has disparity +10: RMD overruns +3 under every hypothesis
        let mut ced = LaneCed::new();
        for &c in stream(1, 100).iter() {
            assert!(!ced.step(c));
        }
        assert!(ced.step(0x3FF << 8 | 0xFF), "10 + 8 ones: both RMD and RED are reset, one error");
        // after the clamp the checker carries on from +3
        assert_eq!(ced.hypotheses(), vec![3]);
    }

    #[test]
    fn the_registers_have_the_layout_and_checksum_of_table_10_24() {
        let mut c = Counters::new();
        for l in 0..4 {
            c.start_lane(l);
        }
        c.start_rs();
        for _ in 0..0x123 {
            c.error(0);
        }
        c.error(2);
        c.error(3);
        c.correction(0x1FF);
        let r3 = c.registers(false);
        assert_eq!(&r3[0..2], &[0x23, 0x81]); // lane 0: 0x123, Valid
        assert_eq!(&r3[2..4], &[0, 0x80]);
        assert_eq!(&r3[4..6], &[1, 0x80]);
        assert_eq!((r3[9], r3[10]), (0xFF, 0x81));
        assert_eq!(r3[0..7].iter().fold(0u8, |a, &b| a.wrapping_add(b)), 0, "3 lane checksum: 0x50 .. 0x56 sum to zero");
        let r4 = c.registers(true);
        assert_eq!(r4[0..7].iter().chain(&r4[7..9]).fold(0u8, |a, &b| a.wrapping_add(b)), 0, "4 lane checksum: 0x50 .. 0x58 sum to zero");
        assert_eq!((r4[7], r4[8]), (1, 0x80));
    }

    #[test]
    fn counters_saturate_are_cleared_by_a_read_and_keep_valid() {
        let mut c = Counters::new();
        c.start_lane(1);
        c.ced[1] = MAX - 1;
        c.error(1);
        c.error(1);
        assert_eq!(c.ced[1], MAX, "no wrap round");
        c.start_rs();
        c.correction(100_000);
        assert_eq!(c.rscc, MAX);
        let r = c.read(true);
        assert_eq!((r[2], r[3]), (0xFF, 0xFF), "0x7FFF with Valid");
        assert_eq!(c.ced[1], 0);
        assert_eq!(c.rscc, 0);
        assert!(c.valid[1] && c.rs_valid, "Valid flags are not cleared by a read");
        // a lane that was never started counts nothing
        c.error(0);
        assert_eq!(c.ced[0], 0);
        // restarting an already valid lane does not clear the counter, a 0 to 1 transition does
        c.error(1);
        c.start_lane(1);
        assert_eq!(c.ced[1], 1);
    }
}
