// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The digital behaviour of the eUSB2 V2.0 transmitter / receiver compliance chapters (eUSB2 V2.0 supplement 1.0, 3.7.5 Transmit Compliance
//! Mode, 3.8.5 Receive Compliance Mode, 3.8.6 Receive Margining, 3.9.3 Operational Mode register, 3.9.4 Error Count register, Table 3-19 test
//! patterns): the TP Trigger bit (d7) of the Operational Mode register, the test pattern bursts the PHY transmits after it (SYNC, body, EOP, the
//! inter-packet delay THSXIPDSD) and the Error Count register of the receive tests, as a streaming checker over the bit times of the link.
//!
//! The analog parts of 3.7 / 3.8 (swing, de-emphasis, CTLE, eye masks, jitter tolerance, the margining offsets: "vendor specific") are not
//! digital behaviour. Defined here (the supplement leaves them open): the wire bits are those before NRZI; the 3 million bits of TP(1) are counted
//! after bit stuffing; TP(0) alternates 0, 1 starting with 0; the PRBS7 generator is G(X) = X7 + X6 + 1, seed 7Fh (the seed "FFh" of a 7-bit
//! register), output bit 6 with the feedback bit6 xor bit5; the stuffing counts from the first body bit; every burst restarts its generator; the
//! SYNC of a test pattern is the 40 bit HSx SYNC and its EOP 8 bit times; a read of the register follows the PHY's own update within 4 bit times.

use crate::{Ps, Violation};

/// The time of `ticks` HS1 bit times in ps (6250 / 3 ps each).
pub fn ticks_ps(ticks: u64) -> Ps {
    ticks * 6_250 / 3
}
use periph::rule_enum;

/// The time axis of the checker is the bit time of the transmitted link (one tick = one bit; at HS1 2083.33 ps): the limits are whole bit times.
pub const T_HSXIPDSD: u64 = 32;
pub const SYNC_BITS: u64 = 40;
pub const EOP_BITS: u64 = 8;
/// A read of Operational Mode d7 / Error Count follows the PHY's update within this many bit times (defined here).
pub const UPDATE_LATENCY: u64 = 4;

rule_enum! {
    /// An eUSB2 V2.0 compliance mode rule.
    pub enum V2Rule {
        TpTrigger => ("EUSB-50", "eUSB2 V2.0 3.9.3 (TP Trigger: \"set to 1 whenever the selected test pattern needs to be sent ... reset back to 0 by the PHY once the transmission of the test pattern is complete\"), 3.8.6.1 / 3.8.6.2 (the peripheral waits THSXIPDSD and sends the pattern, then resets d7), 3.6.3 Table 3-2 (THSXIPDSD 32 transmit bit times)", "after a write that sets the trigger in Compliance or Rx Margining Mode the PHY starts the pattern no earlier than THSXIPDSD (32 bit times) later, d7 reads 1 until the pattern is complete and 0 after"),
        ErrorCount => ("EUSB-51", "eUSB2 V2.0 3.8.5 (step 2: the PHY under test resets its error counter), 3.9.4 (\"does not roll over. Once it reaches the maximum value of FFh, it does not change until being reset by the PHY or explicitly written to 0\")", "the Error Count register is 0 after a write of the Operational Mode register that selects Compliance or Rx Margining Mode, counts the bit errors of the received pattern, saturates at FFh and is cleared by a write of 0"),
        TpPattern => ("EUSB-52", "eUSB2 V2.0 3.9.3 Table 3-19 (TP(0) 3 million bits of 0 and 1; TP(1) PRBS16 + stuffing 3 million bits; TP(2) PRBS16 + stuffing 8192 bits x 1k; TP(3) PRBS7 1k bits x 10k; TP(4) PRBS7 8 bits x 100k; TP(5) 64 zeros + 64 ones x 1k; all begin with the SYNC field and end with EOP)", "the burst of the selected test pattern has the SYNC (40 bits), the bits the pattern defines (PRBS16: G(X) = X16 + X5 + X4 + X3 + 1, seed FFFFh, input zero; PRBS7: G(X) = X7 + X6 + 1) and the length of its table row, and the EOP; a pattern has the number of bursts of its table row"),
        TpGap => ("EUSB-53", "eUSB2 V2.0 3.9.3 Table 3-19 (\"with THSXIPDSD inter-packet delay in between\"), 3.6.3 Table 3-2", "between the bursts of TP(2), TP(3) and TP(4) the line is idle for at least THSXIPDSD (32 transmit bit times)"),
    }
}

/// The test patterns by their TP field (d5:d3): bursts, wire bits per burst.
pub fn tp_plan(tp: u8) -> Option<(u64, u64)> {
    Some(match tp {
        0 => (1, 3_000_000),
        1 => (1, 3_000_000),
        2 => (1_000, 8_192),
        3 => (10_000, 1_000),
        4 => (100_000, 8),
        5 => (1, 128_000),
        _ => return None,
    })
}

/// The generator of the body bits of one burst.
#[derive(Clone, Debug)]
pub struct Gen {
    tp: u8,
    i: u64,
    l16: u16,
    l7: u8,
    ones: u8,
}

impl Gen {
    pub fn new(tp: u8) -> Gen {
        Gen { tp, i: 0, l16: 0xFFFF, l7: 0x7F, ones: 0 }
    }
    /// The next wire bit of the body.
    pub fn next(&mut self) -> bool {
        let i = self.i;
        self.i += 1;
        match self.tp {
            0 => i & 1 == 1,
            5 => (i % 128) >= 64,
            1 | 2 => {
                let bit = if self.ones == 6 {
                    false
                } else {
                    let out = self.l16 >> 15 & 1 == 1;
                    self.l16 <<= 1;
                    if out {
                        self.l16 ^= 0x0039;
                    }
                    out
                };
                if bit { self.ones += 1 } else { self.ones = 0 }
                bit
            }
            _ => {
                let out = self.l7 >> 6 & 1 == 1;
                let fb = ((self.l7 >> 6) ^ (self.l7 >> 5)) & 1;
                self.l7 = ((self.l7 << 1) | fb) & 0x7F;
                out
            }
        }
    }
}

/// What the PHY puts on the link in one bit time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Idle,
    Sync,
    Body(bool),
    Eop,
}

#[derive(Clone, Copy, Debug)]
pub enum V2Ev {
    /// the Operational Mode register (5) is written with `val` (a RAP write); times are in bit times
    OpWrite { t: u64, val: u8 },
    /// the Error Count register (6) is written
    CountWrite { t: u64, val: u8 },
    /// the receiver sees `n` bit errors of the received pattern
    RxErrors { t: u64, n: u32 },
    /// a read of the Operational Mode register returned `val` / of the Error Count register returned `val`
    OpRead { t: u64, val: u8 },
    CountRead { t: u64, val: u8 },
}

pub struct V2Checker {
    v: Vec<Violation<V2Rule>>,
    /// the TP field and the trigger state
    tp: u8,
    trig_t: Option<u64>,
    /// the pattern is transmitting / done at
    started: Option<u64>,
    done_t: Option<u64>,
    mode_ok: bool,
    count: u32,
    // streaming state
    phase: Phase,
    run: u64,
    pg: Option<Gen>,
    body_bits: u64,
    bursts: u64,
    gap_since: Option<u64>,
    last_t: u64,
    pub patterns: u32,
    pub reads: u32,
}

impl Default for V2Checker {
    fn default() -> V2Checker {
        V2Checker::new()
    }
}

impl V2Checker {
    pub fn new() -> V2Checker {
        V2Checker { v: Vec::new(), tp: 0, trig_t: None, started: None, done_t: None, mode_ok: false, count: 0, phase: Phase::Idle, run: 0, pg: None, body_bits: 0, bursts: 0, gap_since: None, last_t: 0, patterns: 0, reads: 0 }
    }

    pub fn violations(&self) -> &[Violation<V2Rule>] {
        &self.v
    }

    pub fn rules(&self) -> Vec<V2Rule> {
        let mut r: Vec<V2Rule> = self.v.iter().map(|x| x.rule).collect();
        r.sort();
        r.dedup();
        r
    }

    fn viol(&mut self, rule: V2Rule, t: u64, msg: String) {
        if self.v.len() < 1000 {
            self.v.push(Violation { rule, t: ticks_ps(t), msg });
        }
    }

    pub fn ev(&mut self, e: &V2Ev) {
        match *e {
            V2Ev::OpWrite { t, val } => {
                let mode = val & 3;
                self.mode_ok = mode == 1 || mode == 2;
                if self.mode_ok {
                    self.count = 0;
                }
                if val & 0x80 != 0 && self.mode_ok {
                    self.tp = (val >> 3) & 7;
                    self.trig_t = Some(t);
                    self.started = None;
                    self.done_t = None;
                    self.bursts = 0;
                    self.gap_since = None;
                }
            }
            V2Ev::CountWrite { val, .. } => self.count = u32::from(val),
            V2Ev::RxErrors { n, .. } => self.count = (self.count + n).min(255),
            V2Ev::OpRead { t, val } => {
                self.reads += 1;
                if let Some(tt) = self.trig_t {
                    let d7 = val & 0x80 != 0;
                    match self.done_t {
                        None => {
                            if !d7 && t - tt > UPDATE_LATENCY {
                                self.viol(V2Rule::TpTrigger, t, "d7 read 0 before the test pattern is complete".to_string());
                            }
                        }
                        Some(d) => {
                            if d7 && t.saturating_sub(d) > UPDATE_LATENCY {
                                self.viol(V2Rule::TpTrigger, t, "d7 still 1 after the test pattern is complete".to_string());
                            }
                        }
                    }
                }
            }
            V2Ev::CountRead { t, val } => {
                self.reads += 1;
                if u32::from(val) != self.count {
                    self.viol(V2Rule::ErrorCount, t, format!("Error Count read {val}, expected {}", self.count));
                }
            }
        }
    }

    /// One bit time at `t` with what the PHY transmits.
    pub fn bit(&mut self, t: u64, p: Phase) {
        let prev = self.phase;
        // the first SYNC after a trigger
        if p == Phase::Sync && prev == Phase::Idle {
            if let Some(tt) = self.trig_t
                && self.started.is_none()
            {
                self.started = Some(t);
                if t - tt < T_HSXIPDSD {
                    self.viol(V2Rule::TpTrigger, t, format!("the pattern starts {} bit times after the trigger write (THSXIPDSD = 32 bit times)", t - tt));
                }
            }
            if let Some(g) = self.gap_since.take()
                && t - g < T_HSXIPDSD
                && matches!(self.tp, 2..=4)
            {
                self.viol(V2Rule::TpGap, t, format!("{} bit times of idle between two bursts (THSXIPDSD = 32 bit times)", t - g));
            }
            self.run = 0;
            self.pg = Some(Gen::new(self.tp));
            self.body_bits = 0;
        }
        match p {
            Phase::Sync => self.run += 1,
            Phase::Body(bit) => {
                if prev == Phase::Sync && self.run != SYNC_BITS {
                    self.viol(V2Rule::TpPattern, t, format!("SYNC of {} bits (40)", self.run));
                }
                if prev != Phase::Body(true) && prev != Phase::Body(false) {
                    self.run = 0;
                }
                let want = self.pg.as_mut().map(|g| g.next());
                if want.is_some_and(|w| w != bit) {
                    let n = self.body_bits;
                    self.viol(V2Rule::TpPattern, t, format!("TP({}) body bit {n} is {}, the pattern has {}", self.tp, u8::from(bit), u8::from(!bit)));
                    // one report per burst: stop comparing
                    self.pg = None;
                }
                self.body_bits += 1;
                self.run += 1;
            }
            Phase::Eop => {
                if matches!(prev, Phase::Body(_)) {
                    let len = tp_plan(self.tp).map_or(0, |x| x.1);
                    if self.body_bits != len {
                        self.viol(V2Rule::TpPattern, t, format!("burst of {} body bits, TP({}) has {len}", self.body_bits, self.tp));
                    }
                    self.run = 0;
                }
                self.run += 1;
            }
            Phase::Idle => {
                if matches!(prev, Phase::Eop) {
                    if self.run != EOP_BITS {
                        self.viol(V2Rule::TpPattern, t, format!("EOP of {} bits (8)", self.run));
                    }
                    self.bursts += 1;
                    self.gap_since = Some(t);
                    // the pattern is complete with its last burst
                    if tp_plan(self.tp).is_none_or(|p| self.bursts >= p.0) {
                        self.done_t = Some(t);
                    }
                    self.run = 0;
                }
            }
        }
        // the pattern ends with the last burst: its count is judged when the next trigger comes or at the end
        self.phase = p;
        self.last_t = t;
    }

    /// A pattern is over when the line stays idle after its last burst: the bursts counted are judged.
    pub fn finish(&mut self) {
        if let (Some(_), Some(plan)) = (self.started, tp_plan(self.tp))
            && self.bursts != plan.0
        {
            self.viol(V2Rule::TpPattern, self.last_t, format!("{} bursts of TP({}), the pattern has {}", self.bursts, self.tp, plan.0));
        }
        if self.started.is_some() {
            self.patterns += 1;
        }
    }
}
