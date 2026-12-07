// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The logical sub-block of the HMC-30G-VSR physical layer, full-width (16 lanes) configuration: link serialization (HMC 2.1 Link Serialization, Table 3), scrambling
//! (Scrambling and Descrambling, Table 6), the TS1 training character (Training Sequence, Table 7), the lane run length limit (Lane Run Length Limitation), lane reversal
//! and lane polarity. Half-width and quarter-width links (Tables 4, 5) are not modelled.
//!
//! * [`Tx`] turns one beat per clock (`k` = 0 idle, 1 PRBS, 2 TS1, 3 FLIT; a NULL FLIT is the zero FLIT) into the 128 line bits of the beat: bit `u * 16 + l` is the
//!   bit lane `l` carries in unit interval `u` (Table 3). It scrambles every unit interval and builds the TS1 characters itself.
//! * [`LineChk`] is the receiver-side judge: it learns each lane's scrambler from the stream, descrambles, and reports the PH rules (scrambler polynomial, per lane seeds,
//!   run length, TS1 format, orientation that stays fixed).
//!
//! What the text leaves open is "defined here" (`docs/ref/hmc/README.md` section 8): the seed values (the text only says "Seeding values vary per lane"), that a PRBS
//! beat is all-zero data through the scrambler, that the LFSR is seeded when a transmitter starts to send after idle and advances in every unit interval of every beat
//! except idle, and that a TS1 phase starts at a character boundary with sequence 0.

use crate::mutation::limu;
use crate::pkt::{Flit, Rev};
use crate::rules::Rule;

pub const LANES: usize = 16;
/// Unit intervals per beat: 128 FLIT bits over 16 lanes (HMC 2.1 Link Serialization).
pub const UIS: usize = 8;
/// Run length limit: 101 or more consecutive identical digits must not be generated (HMC 2.1 Lane Run Length Limitation).
pub const RUN_LIMIT: u32 = 100;

/// Scrambler polynomial `1 + x^-(n - tap) + x^-n` (Table 6): PRBS31 `1 + x-28 + x-31` for protocol 2.x, PRBS15 `1 + x-14 + x-15` for 1.x. The output sequence obeys
/// `s[m] = s[m - tap] ^ s[m - n]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Poly {
    pub n: u32,
    pub tap: u32,
}

pub fn poly(rev: Rev) -> Poly {
    match rev {
        Rev::V2_1 => Poly { n: 31, tap: 28 },
        Rev::V1_1 => Poly { n: 15, tap: 14 },
    }
}

fn mask(n: u32) -> u32 {
    if n >= 32 { u32::MAX } else { (1u32 << n) - 1 }
}

/// A Fibonacci LFSR. Bit 0 of the state is the output ("XOR the LSB of the LFSR with the data").
#[derive(Clone, Debug)]
pub struct Lfsr {
    st: u32,
    p: Poly,
}

impl Lfsr {
    pub fn new(p: Poly, seed: u32) -> Lfsr {
        Lfsr { st: seed & mask(p.n), p }
    }

    pub fn state(&self) -> u32 {
        self.st
    }

    /// The next output bit; the register advances by one unit interval.
    pub fn step(&mut self) -> bool {
        let out = self.st & 1;
        let fb = (self.st ^ (self.st >> (self.p.n - self.p.tap))) & 1;
        self.st = (self.st >> 1) | (fb << (self.p.n - 1));
        out != 0
    }
}

/// The seed of the scrambler of `lane` (defined here: the text only says the seeds vary per lane). Never zero (a zero register stays zero), different on every lane.
pub fn seed(rev: Rev, lane: usize) -> u32 {
    let x = ((lane as u32 + 1).wrapping_mul(0x9E37_79B9) ^ 0x5BD1_E995).rotate_left(7);
    (x & mask(poly(rev).n)) | 1
}

/// Bit `u * 16 + l` of a beat is lane `l`, unit interval `u` (Table 3).
pub fn lane_bit(beat: Flit, lane: usize, ui: usize) -> bool {
    (beat >> (ui * LANES + lane)) & 1 != 0
}

/// The byte lane `l` carries in one beat (unit interval 0 is bit 0).
pub fn lane_byte(beat: Flit, lane: usize) -> u8 {
    (0..UIS).fold(0u8, |a, u| a | ((lane_bit(beat, lane, u) as u8) << u))
}

pub fn pack(bytes: &[u8; LANES]) -> Flit {
    let mut f: Flit = 0;
    for l in 0..LANES {
        for u in 0..UIS {
            f |= (((bytes[l] >> u) & 1) as Flit) << (u * LANES + l);
        }
    }
    f
}

/// The lane field of the TS1 character of (logical) lane `l` (Table 7 note 1): 0xC for the highest numbered active lane, 0x3 for the lowest, 0x5 for any other.
pub fn ts1_lane_field(l: usize) -> u8 {
    if l == LANES - 1 {
        0xC
    } else if l == 0 {
        0x3
    } else {
        0x5
    }
}

/// The 16-bit TS1 character (Table 7): `1111 0000 LLLL SSSS`, bit 0 sent first.
pub fn ts1_char(field: u8, seq: u8) -> u16 {
    0xF000 | ((field as u16 & 0xF) << 4) | (seq as u16 & 0xF)
}

/// Wire topology between the transmitter pins and the receiver pins: lane reversal (external lane `l` arrives as lane `15 - l`) and per-lane polarity inversion.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Orient {
    pub reversed: bool,
    pub invert: u16,
}

impl Orient {
    pub fn apply(&self, line: Flit) -> Flit {
        let mut out: Flit = 0;
        for l in 0..LANES {
            let to = if self.reversed { LANES - 1 - l } else { l };
            for u in 0..UIS {
                let b = lane_bit(line, l, u) ^ ((self.invert >> to) & 1 != 0);
                out |= (b as Flit) << (u * LANES + to);
            }
        }
        out
    }
}

/// Transmitter defects (the fault runs): each breaks exactly one PH rule.
#[derive(Clone, Debug, Default)]
pub struct TxQuirks {
    /// PH1: from the 6th beat of a training on, the generator of the training stream (PRBS beats and the NULL FLITs before the first TS1) uses this tap instead of the
    /// specified one; the scrambler is correct again from the TS1 on (a defect confined to the training pattern keeps every other rule judgeable)
    pub poly_tap: Option<u32>,
    /// PH2: lane 1 is seeded like lane 0
    pub same_seed: bool,
    /// PH3: this lane's register is seeded with zero (its scrambled stream never changes)
    pub zero_lane: Option<usize>,
    /// PH4: lane 5 sends the lane field 0x9
    pub ts1_bad_field: bool,
    /// PH4: the sequence skips a value after the 5th TS1 character
    pub ts1_seq_skip: bool,
    /// PH5: the wire's lane reversal toggles at every training after the first
    pub flip_reversal_on_retrain: bool,
    /// PH5: the wire's polarity of lane 3 toggles at every training after the first
    pub flip_polarity_on_retrain: bool,
}

/// The transmitting logical sub-block of one link direction.
#[derive(Clone, Debug)]
pub struct Tx {
    rev: Rev,
    lfsr: Vec<Lfsr>,
    /// the training generator with the wrong tap (`TxQuirks::poly_tap`)
    bad: Vec<Lfsr>,
    seen_ts1: bool,
    nbeats: u32,
    on: bool,
    last_k: u8,
    ts_half: bool,
    ts_chars: u32,
    /// the sequence field increments every `hold` TS1 characters (1, 2 or 4: HMC 2.1 Training Sequence, programmable option of the HMC transmitter)
    pub hold: u32,
    pub orient: Orient,
    pub quirks: TxQuirks,
    pub trainings: u32,
}

impl Tx {
    pub fn new(rev: Rev) -> Tx {
        Tx { rev, lfsr: vec![], bad: vec![], seen_ts1: false, nbeats: 0, on: false, last_k: 0, ts_half: false, ts_chars: 0, hold: 1, orient: Orient::default(), quirks: TxQuirks::default(), trainings: 0 }
    }

    fn start(&mut self) {
        let p = poly(self.rev);
        self.seen_ts1 = false;
        let mk = |p: Poly, q: &TxQuirks, rev: Rev| -> Vec<Lfsr> {
            (0..LANES)
                .map(|l| {
                    let s = if q.same_seed && l == 1 {
                        seed(rev, 0)
                    } else if q.zero_lane == Some(l) {
                        0
                    } else {
                        seed(rev, l)
                    };
                    Lfsr::new(p, s)
                })
                .collect()
        };
        self.bad = vec![];
        self.nbeats = 0;
        self.lfsr = mk(p, &self.quirks, self.rev);
        self.on = true;
        self.trainings += 1;
        if self.trainings >= 2 {
            if self.quirks.flip_reversal_on_retrain {
                self.orient.reversed = !self.orient.reversed;
            }
            if self.quirks.flip_polarity_on_retrain {
                self.orient.invert ^= 1 << 3;
            }
        }
    }

    fn ts1_beat(&mut self) -> Flit {
        if self.last_k != 2 {
            self.ts_half = false;
            self.ts_chars = 0;
        }
        let mut bytes = [0u8; LANES];
        if !self.ts_half {
            let skip = (self.quirks.ts1_seq_skip && self.ts_chars >= 5) as u32;
            let seq = ((self.ts_chars / self.hold + skip) % 16) as u8;
            for l in 0..LANES {
                let field = if self.quirks.ts1_bad_field && l == 5 { 0x9 } else { ts1_lane_field(l) };
                bytes[l] = (ts1_char(field, seq) & 0xFF) as u8;
            }
            self.ts_half = true;
        } else {
            bytes = [0xF0; LANES];
            self.ts_half = false;
            self.ts_chars += 1;
        }
        pack(&bytes)
    }

    /// The line bits (at the receiver pins, after the wire's orientation) of one beat. `data` is the FLIT of a `k` = 3 beat; PRBS and TS1 beats carry no data.
    pub fn beat(&mut self, k: u8, data: Flit) -> Flit {
        if k == 0 {
            self.on = false;
            self.last_k = 0;
            return 0;
        }
        if !self.on {
            self.start();
        }
        let plain = match k {
            1 => 0,
            2 => self.ts1_beat(),
            _ => data,
        };
        self.last_k = k;
        if k == 2 {
            self.seen_ts1 = true;
        }
        // the defective generator takes over the register as it is after 5 beats (the polarity and the register of the lane are learned from the first 32 unit intervals)
        if self.nbeats == 5 {
            if let Some(t) = self.quirks.poly_tap {
                self.bad = self.lfsr.iter().map(|l| Lfsr { st: l.st, p: Poly { tap: t, ..l.p } }).collect();
            }
        }
        self.nbeats += 1;
        let train_gen = !self.bad.is_empty() && !self.seen_ts1 && (k == 1 || plain == 0);
        let mut line: Flit = 0;
        for u in 0..UIS {
            for l in 0..LANES {
                let mut s = self.lfsr[l].step();
                if train_gen {
                    s = self.bad[l].step();
                }
                let b = lane_bit(plain, l, u) ^ s;
                line |= (b as Flit) << (u * LANES + l);
            }
        }
        self.orient.apply(line)
    }
}

#[derive(Clone, Debug, Default)]
struct LaneSt {
    seen: u32,
    raw: u32,
    hist: u32,
    inv: Option<bool>,
    run_bit: bool,
    run_len: u32,
}

/// One finding of the line checker.
#[derive(Clone, Debug)]
pub struct Finding {
    pub rule: Rule,
    pub t: u64,
    pub msg: String,
}

/// The receiving logical sub-block / checker of one link direction.
#[derive(Clone, Debug)]
pub struct LineChk {
    p: Poly,
    ui_ps: u64,
    hold: u32,
    on: bool,
    lanes: Vec<LaneSt>,
    seeds_done: bool,
    scr_reported: bool,
    ts_half: bool,
    ts_chars: u32,
    ts_first_seq: [u8; LANES],
    ts_rev: bool,
    last_k: u8,
    /// polarity and reversal found at the first training since reset; they must not change afterwards (Lane Reversal, Lane Polarity)
    inv_ref: Option<u16>,
    rev_ref: Option<bool>,
    pub findings: Vec<Finding>,
    pub trainings: u64,
    pub ts1_chars: u64,
    pub inverted_lanes: u32,
    pub reversed: bool,
}

impl LineChk {
    pub fn new(rev: Rev, clk_ps: u64) -> LineChk {
        LineChk {
            p: poly(rev),
            ui_ps: clk_ps / UIS as u64,
            hold: 1,
            on: false,
            lanes: vec![],
            seeds_done: false,
            scr_reported: false,
            ts_half: false,
            ts_chars: 0,
            ts_first_seq: [0; LANES],
            ts_rev: false,
            last_k: 0,
            inv_ref: None,
            rev_ref: None,
            findings: vec![],
            trainings: 0,
            ts1_chars: 0,
            inverted_lanes: 0,
            reversed: false,
        }
    }

    pub fn set_hold(&mut self, hold: u32) {
        self.hold = hold.max(1);
    }

    /// Power-on reset: the orientation may be determined again.
    pub fn reset(&mut self) {
        self.on = false;
        self.inv_ref = None;
        self.rev_ref = None;
        self.last_k = 0;
    }

    fn f(&mut self, rule: Rule, t: u64, msg: String) {
        self.findings.push(Finding { rule, t, msg });
    }

    fn restart(&mut self) {
        self.on = true;
        self.lanes = vec![LaneSt::default(); LANES];
        self.seeds_done = false;
        self.scr_reported = false;
        self.trainings += 1;
    }

    /// Judge one beat given as line bits. `known_zero`: the beat carries zero data (PRBS, NULL FLITs of the training). Returns the descrambled beat (zero for a known-zero beat).
    pub fn beat(&mut self, t: u64, k: u8, line: Flit, known_zero: bool) -> Flit {
        if k == 0 {
            self.on = false;
            self.last_k = 0;
            return 0;
        }
        if !self.on {
            self.restart();
        }
        let n = self.p.n;
        let tap = self.p.tap;
        let mut data: Flit = 0;
        let mut bad_scr: Option<(usize, usize)> = None;
        for u in 0..UIS {
            let ut = t + u as u64 * self.ui_ps;
            for l in 0..LANES {
                let x = lane_bit(line, l, u);
                let ls = &mut self.lanes[l];
                // run length (Lane Run Length Limitation): the 101st identical digit is the violation
                if ls.run_len > 0 && x == ls.run_bit {
                    ls.run_len += 1;
                    if ls.run_len as u64 == limu("run_limit", RUN_LIMIT as u64) + 1 {
                        let m = format!("lane {l}: {} consecutive {}", ls.run_len, x as u8);
                        self.f(Rule::PhyRunLength, ut, m);
                    }
                } else {
                    ls.run_bit = x;
                    ls.run_len = 1;
                }
                let ls = &mut self.lanes[l];
                // scrambler: the first n digits of a zero-data stream are the register itself, the (n+1)th fixes the polarity of the lane
                if ls.seen < n {
                    ls.raw |= (x as u32) << ls.seen;
                    ls.seen += 1;
                    continue;
                }
                if ls.inv.is_none() {
                    let inv = x ^ ((ls.raw >> (n - tap)) & 1 != 0) ^ (ls.raw & 1 != 0);
                    ls.inv = Some(inv);
                    for i in 0..n {
                        let y = ((ls.raw >> i) & 1) ^ inv as u32;
                        ls.hist |= y << (n - 1 - i);
                    }
                    ls.seen += 1;
                    let y = x ^ inv;
                    ls.hist = ((ls.hist << 1) | y as u32) & mask(n);
                    continue;
                }
                let inv = ls.inv.unwrap();
                let pred = ((ls.hist >> (tap - 1)) & 1 != 0) ^ ((ls.hist >> (n - 1)) & 1 != 0);
                let y = x ^ inv;
                let plain = y ^ pred;
                if known_zero && plain && bad_scr.is_none() {
                    bad_scr = Some((l, u));
                }
                if !known_zero {
                    // a receiver that found the lanes reversed reads physical lane l as lane 15 - l (the TS1 beats themselves are read as received)
                    let lg = if self.ts_rev && k != 2 { LANES - 1 - l } else { l };
                    data |= (plain as Flit) << (u * LANES + lg);
                }
                ls.hist = ((ls.hist << 1) | pred as u32) & mask(n);
            }
            // per lane seeds differ (Scrambling and Descrambling: "Seeding values vary per lane"): judged when every lane's register is known
            if !self.seeds_done && self.lanes.iter().all(|l| l.inv.is_some()) {
                self.seeds_done = true;
                let inv = (0..LANES).fold(0u16, |a, l| a | ((self.lanes[l].inv.unwrap() as u16) << l));
                self.inverted_lanes = inv.count_ones();
                for a in 0..LANES {
                    for b in a + 1..LANES {
                        if self.lanes[a].hist == self.lanes[b].hist {
                            self.f(Rule::PhySeeds, ut, format!("lanes {a} and {b} carry the same scrambler sequence"));
                        }
                    }
                }
                match self.inv_ref {
                    Some(r) if r != inv => self.f(Rule::PhyOrient, ut, format!("lane polarity {inv:#06x} differs from the one found at the first training ({r:#06x})")),
                    None => self.inv_ref = Some(inv),
                    _ => {}
                }
            }
        }
        if let Some((l, u)) = bad_scr {
            if !self.scr_reported {
                self.scr_reported = true;
                let ut = t + u as u64 * self.ui_ps;
                self.f(Rule::PhyScramble, ut, format!("lane {l}: scrambled zero data breaks s[m] = s[m-{tap}] ^ s[m-{n}]"));
            }
        }
        if k == 2 {
            self.ts1(t, data);
        }
        self.last_k = k;
        data
    }

    fn ts1(&mut self, t: u64, data: Flit) {
        if self.last_k != 2 {
            self.ts_half = false;
            self.ts_chars = 0;
        }
        let bytes: Vec<u8> = (0..LANES).map(|l| lane_byte(data, l)).collect();
        if !self.ts_half {
            self.ts_half = true;
            let rev = bytes[0] >> 4 == 0xC && bytes[LANES - 1] >> 4 == 0x3;
            if self.ts_chars == 0 {
                self.ts_rev = rev;
                self.reversed = rev;
                match self.rev_ref {
                    Some(r) if r != rev => self.f(Rule::PhyOrient, t, format!("lane reversal {rev} differs from the one found at the first training ({r})")),
                    None => self.rev_ref = Some(rev),
                    _ => {}
                }
                for l in 0..LANES {
                    self.ts_first_seq[l] = bytes[l] & 0xF;
                }
            }
            for p in 0..LANES {
                let l = if self.ts_rev { LANES - 1 - p } else { p };
                let field = bytes[p] >> 4;
                if field != ts1_lane_field(l) {
                    self.f(Rule::PhyTs1, t, format!("lane {p}: TS1 lane field {field:#x}, expected {:#x}", ts1_lane_field(l)));
                }
                let want = (self.ts_first_seq[p] as u32 + self.ts_chars / self.hold) % 16;
                if (bytes[p] & 0xF) as u32 != want {
                    self.f(Rule::PhyTs1, t, format!("lane {p}: TS1 sequence {}, expected {want}", bytes[p] & 0xF));
                }
            }
        } else {
            self.ts_half = false;
            self.ts_chars += 1;
            self.ts1_chars += 1;
            for p in 0..LANES {
                if bytes[p] != 0xF0 {
                    self.f(Rule::PhyTs1, t, format!("lane {p}: TS1 upper byte {:#04x}, expected 0xF0 (bits 15:12 = 0xF, 11:8 = 0x0)", bytes[p]));
                }
            }
        }
    }
}
