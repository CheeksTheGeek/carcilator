// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! LFSR data training (JESD239F §5.4.1.4 - §5.4.1.6, §5.4.3.4 - §5.4.3.6): three PRBS15 / PRBS11 generators with 42 bit lookahead, the
//! 3b2S encoder, the per-lane pattern shift / inversion / mask and the eye mask, the per-lane burst error counters and the RDWTEC
//! read-out. The generators and the lane pipeline follow the example RTL of §5.4.1.5 (module `g7_prbs_lookahead`, `g7_data_lane`),
//! which Tables 62 (LFSR output), 63 and 64 (PAM3 symbols per lane) confirm.
//!
//! Symbol coding inside the pipeline (Table 4 / Table 5 internal binary representation): -1 = 00, 0 = 01, +1 = 11; bit 1 is the output of
//! the upper-eye receiver and bit 0 that of the lower-eye receiver (Table 58). One lane word is 16 symbols = 32 bits, symbol 0 in bits [1:0]
//! and the first on the wire. In NRZ mode the same 32 bits are the 32 beats (§5.4.1.6); the bit order (bit u = beat u) is defined here.

use crate::level::Level;
use crate::mutation::lit;

/// DQ[9:0] and DQE as lane 10.
pub const LANES: usize = 11;

/// LFSR group of a lane (Figure 34): group 0 = DQ[3:0], group 1 = DQ[7:4], group 2 = DQ[9:8] and DQE.
pub fn group_of(lane: usize) -> usize {
    match lane {
        0..=3 => 0,
        4..=7 => 1,
        _ => 2,
    }
}

/// The 42 bit lookahead stream of a generator: bits [14:0] (PRBS11: [10:0]) are the seed and every further bit is the XOR of two earlier
/// ones (PRBS15 x^15 + x^14 + 1: bit n = bit n-15 ^ bit n-14; PRBS11 x^11 + x^9 + 1: bit n = bit n-11 ^ bit n-9).
pub fn window(seed: u16, prbs11: bool) -> u64 {
    let (n0, a, b) = if prbs11 { (11, 11, 9) } else { (15, 15, 14) };
    let mut w = (seed as u64) & ((1u64 << n0) - 1);
    for i in n0..42 {
        w |= (((w >> (i - a)) ^ (w >> (i - b))) & 1) << i;
    }
    w
}

/// The seed of the next burst: bits [38:24] of the stream (the stream advances by 24 bits per burst).
pub fn next_seed(w: u64) -> u16 {
    ((w >> lit("lfsr_advance", 24)) & 0x7fff) as u16
}

/// The 3b2S encoder (Table 5): three bits to two symbols, `[S1 code, S0 code]` as a nibble. The code 111B maps to +1 +1.
pub fn enc3b2s(b: u8) -> u8 {
    match b & 7 {
        0b000 => 0b0100,
        0b001 => 0b0011,
        0b010 => 0b1100,
        0b011 => 0b0111,
        0b100 => 0b0000,
        0b101 => 0b0001,
        0b110 => 0b1101,
        _ => 0b1111,
    }
}

/// The 14 encoded groups of a 42 bit stream: 56 bits = 28 symbols.
pub fn symbols56(w: u64) -> u64 {
    (0..14).fold(0u64, |a, i| a | (enc3b2s(((w >> (3 * i)) & 7) as u8) as u64) << (4 * i))
}

/// One lane's burst word from the group's 56 symbol bits: 4:1 shift (0, 4, 8, 12 symbols), inversion (0 stays, +1 and -1 swap), lane mask
/// (every symbol +1), then the eye mask (`g7_eye_mask`: upper-eye bit cleared by 10B, lower-eye bit set by 01B).
pub fn lane_word(sym56: u64, shift: u8, inv: bool, mask: bool, eye: u8) -> u32 {
    let sel = ((sym56 >> (lit("lfsr_shift_bits", 8) as u32 * (shift & 3) as u32)) & 0xffff_ffff) as u32;
    let mut out = 0u32;
    for i in 0..16 {
        let mut c = (sel >> (2 * i)) & 3;
        if inv && c != 0b01 {
            c = !c & 3;
        }
        if mask {
            c |= 3;
        }
        out |= eye_mask_code(c, eye) << (2 * i);
    }
    out
}

/// `g7_eye_mask`: {raw[1] & ~eye[1], raw[0] | eye[0]}.
pub fn eye_mask_code(c: u32, eye: u8) -> u32 {
    let e = (eye & 3) as u32;
    ((c >> 1 & 1) & !(e >> 1 & 1)) << 1 | ((c & 1) | (e & 1))
}

/// The wire image of a lane word: 16 PAM3 symbols or 32 NRZ beats (bit u = beat u).
pub fn lane_levels(w: u32, pam3: bool) -> Vec<Level> {
    if pam3 {
        (0..16).map(|i| Level::from_code2(((w >> (2 * i)) & 3) as u8)).collect()
    } else {
        (0..32).map(|u| Level::from_bit(w >> u & 1 != 0)).collect()
    }
}

/// Per-lane training state of the device.
#[derive(Clone, Debug)]
pub struct Training {
    /// Seed bits [9:0] (MR24) and [14:10] (MR25) of each group and whether each half was programmed since the last invalidation.
    pub seed: [u16; 3],
    lo_set: [bool; 3],
    hi_set: [bool; 3],
    /// The generators' current seeds.
    pub cur: [u16; 3],
    pub shift: [u8; LANES],
    pub inv: [bool; LANES],
    pub mask: [bool; LANES],
    /// Burst error counters per lane: [0] = the 12-bit counter, or the upper-eye 6-bit counter in dual mode; [1] = the lower-eye 6-bit counter.
    pub cnt: [[u16; 2]; LANES],
}

impl Default for Training {
    fn default() -> Self {
        Training { seed: [0; 3], lo_set: [false; 3], hi_set: [false; 3], cur: [0; 3], shift: [0; LANES], inv: [false; LANES], mask: [false; LANES], cnt: [[0; 2]; LANES] }
    }
}

impl Training {
    /// MR24 (seed bits [9:0]) or MR25 (seed bits [14:10]) for the group of the sub-address; the generator is reloaded.
    pub fn write_seed(&mut self, mr: u8, op: u16) {
        let g = ((op >> 10) & 3) as usize;
        if g > 2 {
            return;
        }
        if mr == 24 {
            self.seed[g] = (self.seed[g] & !0x3ff) | (op & 0x3ff);
            self.lo_set[g] = true;
        } else {
            self.seed[g] = (self.seed[g] & 0x3ff) | ((op & 0x1f) << 10);
            self.hi_set[g] = true;
        }
        self.cur[g] = self.seed[g];
    }

    /// MR26: shift / inversion / mask of the lane of the I/O sub-address (0..=10; DQ0..DQ9, DQE).
    pub fn write_lane(&mut self, op: u16) {
        let l = ((op >> 8) & 0xf) as usize;
        if l < LANES {
            self.shift[l] = (op & 3) as u8;
            self.inv[l] = op >> 2 & 1 != 0;
            self.mask[l] = op >> 3 & 1 != 0;
        }
    }

    /// The seeds are no longer valid (LFSR type change, device reset): all three must be programmed again (§5.4.1.4).
    pub fn invalidate(&mut self) {
        self.lo_set = [false; 3];
        self.hi_set = [false; 3];
    }

    pub fn seeds_valid(&self) -> bool {
        self.lo_set.iter().all(|&x| x) && self.hi_set.iter().all(|&x| x)
    }

    pub fn reset_counters(&mut self) {
        self.cnt = [[0; 2]; LANES];
    }

    /// The burst words of the next RDTR / WRTR (does not advance the generators).
    pub fn words(&self, prbs11: bool, eye: u8) -> [u32; LANES] {
        let s: [u64; 3] = std::array::from_fn(|g| symbols56(window(self.cur[g], prbs11)));
        std::array::from_fn(|l| lane_word(s[group_of(l)], self.shift[l], self.inv[l], self.mask[l], eye))
    }

    /// Advance every generator by one burst (24 bits).
    pub fn advance(&mut self, prbs11: bool) {
        for g in 0..3 {
            self.cur[g] = next_seed(window(self.cur[g], prbs11));
        }
    }

    /// Count the burst of one lane received on a WRTR against the expected word. PAM3: symbol-wise compare after the receiver eye mask; a symbol
    /// error in the upper eye (bit 1) and / or the lower eye (bit 0) raises the respective counter once per burst in dual mode; in the single
    /// 12-bit mode any symbol error raises counter [0] once. NRZ (defined here): any beat error raises counter [0] once.
    pub fn count(&mut self, lane: usize, exp: u32, rx: &[Level], pam3: bool, eye: u8, dual: bool) {
        let (mut up, mut lo) = (false, false);
        if pam3 {
            for (i, l) in rx.iter().enumerate().take(16) {
                let e = (exp >> (2 * i)) & 3;
                match l.code2() {
                    Some(c) => {
                        let r = eye_mask_code(c as u32, eye);
                        up |= (r ^ e) & 2 != 0;
                        lo |= (r ^ e) & 1 != 0;
                    }
                    None => {
                        up = true;
                        lo = true;
                    }
                }
            }
        } else {
            for (u, l) in rx.iter().enumerate().take(32) {
                if l.bit() != Some(exp >> u & 1 != 0) {
                    up = true;
                }
            }
        }
        let max = if dual { lit("cnt6_max", 63) as u16 } else { lit("cnt12_max", 4095) as u16 };
        let c = &mut self.cnt[lane];
        if dual {
            if up && c[0] < max {
                c[0] += 1;
            }
            if lo && c[1] < max {
                c[1] += 1;
            }
        } else if (up || lo) && c[0] < max {
            c[0] += 1;
        }
    }

    /// The RDWTEC burst of one lane (Figure 51, Table 66): 12 bits LSB first as +1 / 0 (H / L), the rest of the burst +1 (H). Dual mode: the
    /// upper-eye counter first, then the lower-eye counter, 6 bits each.
    pub fn rdwtec_levels(&self, lane: usize, pam3: bool, dual: bool) -> Vec<Level> {
        let n = if pam3 { 16 } else { 32 };
        let c = self.cnt[lane];
        (0..n)
            .map(|u| {
                let bits = lit("rdwtec_bits", 12);
                let bit = match u as i64 {
                    x if x < bits && dual => {
                        if u < 6 { c[0] >> u & 1 } else { c[1] >> (u - 6) & 1 }
                    }
                    x if x < bits => c[0] >> u & 1,
                    _ => 1,
                };
                if pam3 {
                    if bit != 0 { Level::P1 } else { Level::Z0 }
                } else {
                    Level::from_bit(bit != 0)
                }
            })
            .collect()
    }
}
