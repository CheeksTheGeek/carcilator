// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(dead_code)]
//! Negative tests of the SuperSpeedPlus negotiation rules (`U3-N1`..`U3-N7`): LFPS bursts built at picosecond instants (SCD trains, end-of-SCD bursts, LBPM) and fed to a
//! checker that infers the line rate. `healthy()` is the clean negotiation; each negative changes exactly one thing.

use usb3::checker::*;
use usb3::mac::{Item, G2_TICK_PS, TICK_PS};
use usb3::neg::*;
use usb3::sym::Sym;
use usb3::Rule;

pub struct N {
    ev: Vec<(u64, usize, LineItem)>,
}

impl N {
    pub fn new() -> N {
        N { ev: Vec::new() }
    }

    pub fn burst(&mut self, d: usize, start: u64, len: u64) {
        self.ev.push((start, d, LineItem::Lfps));
        self.ev.push((start + len, d, LineItem::Idle));
    }

    /// An SCD train: the logic values `bits` as bursts of 1 us from `t`; returns the start time of the burst that follows the train (the interval of the last value).
    pub fn scd(&mut self, d: usize, mut t: u64, bits: &[bool]) -> u64 {
        for &b in bits {
            self.burst(d, t, 1_000_000);
            t += repeat_ps(b);
        }
        t
    }

    /// The end-of-SCD burst at `t`; returns its end.
    pub fn end_scd(&mut self, d: usize, t: u64, len: u64) -> u64 {
        self.burst(d, t, len);
        t + len
    }

    /// One LBPM of `bits` logic values (LSb first) preceded by a delimiter when `open`, followed by a delimiter; returns the time after the last delimiter's idle.
    pub fn lbpm(&mut self, d: usize, mut t: u64, byte: u8, nbits: u32, open: bool) -> u64 {
        if open {
            self.burst(d, t, PWM_PS);
            t += 2 * PWM_PS;
        }
        for i in 0..nbits {
            let lb = if byte >> i & 1 == 1 { Lb::One } else { Lb::Zero };
            self.burst(d, t, lbps_burst_ps(lb));
            t += PWM_PS;
        }
        self.burst(d, t, PWM_PS);
        t + 2 * PWM_PS
    }

    /// Consecutive LBPMs of one byte sharing delimiters.
    pub fn lbpms(&mut self, d: usize, mut t: u64, byte: u8, count: u32, open: bool) -> u64 {
        for i in 0..count {
            t = self.lbpm(d, t, byte, 8, open && i == 0);
        }
        t
    }

    /// `n` symbols (K28.5 commas) from `t`, `step` ps apart.
    pub fn symbols(&mut self, d: usize, t: u64, n: u32, step: u64, gen2: bool) {
        let mut enc = if gen2 { Encoder::new_gen2() } else { Encoder::default() };
        for i in 0..n {
            let li = enc.enc(Item::Sym(Sym { d: 0xbc, k: true }));
            self.ev.push((t + u64::from(i) * step, d, li));
        }
    }

    /// Evaluate: feed everything in time order to a checker that infers the rate.
    pub fn run(mut self, end: u64) -> (Vec<&'static str>, Checker) {
        self.ev.sort_by_key(|e| e.0);
        let mut c = Checker::new(CheckCfg::auto(CheckCfg { tseq_sets: 3, ..Default::default() }, CheckCfg { tseq_sets: 3, ..CheckCfg::gen2() }));
        for (t, d, li) in self.ev {
            c.feed_ps(d, t, li);
        }
        c.finish_ps(end);
        (c.rule_set(), c)
    }
}

/// The healthy negotiation of two Gen 2 capable ports, both directions: two SCD1, end marker, two SCD2, end marker, LBPM capability messages, PHY Ready messages, then
/// symbols at the matched rate. `mutate` may change the stream at the points where a negative differs.
pub struct Plan {
    pub scd1: [Vec<bool>; 2],
    pub scd1_end_gap: u64,
    pub scd2: [Option<Vec<bool>>; 2],
    pub caps: [u8; 2],
    pub cap_bits: u32,
    pub ready: [u8; 2],
    pub sym_step: u64,
    pub gen2_syms: bool,
    pub lbpm: bool,
    pub end_scd_len: u64,
}

impl Plan {
    pub fn healthy() -> Plan {
        let mut scd1 = Vec::new();
        scd1.extend_from_slice(&SCD1);
        scd1.extend_from_slice(&SCD1);
        let mut scd2 = Vec::new();
        scd2.extend_from_slice(&SCD2);
        scd2.extend_from_slice(&SCD2);
        Plan { scd1: [scd1.clone(), scd1], scd1_end_gap: END_SCD_IDLE_PS, scd2: [Some(scd2.clone()), Some(scd2)], caps: [cap_byte(true), cap_byte(true)], cap_bits: 8, ready: [READY_BYTE, READY_BYTE], sym_step: G2_TICK_PS, gen2_syms: true, lbpm: true, end_scd_len: END_SCD_BURST_PS }
    }

    pub fn build(&self) -> (N, u64) {
        let mut n = N::new();
        let mut end = 0;
        for d in 0..2 {
            // port 1 starts 3 us later
            let mut t = 1_000_000 + 3_000_000 * d as u64;
            t = n.scd(d, t, &self.scd1[d]);
            let e = n.end_scd(d, t, self.end_scd_len);
            t = e + self.scd1_end_gap;
            if let Some(b) = &self.scd2[d] {
                // SCD2 of a port starts after the partner's SCD1 (the first SCD1 units of both ports end within 70 us)
                t = t.max(120_000_000);
                t = n.scd(d, t, b);
                let e = n.end_scd(d, t, self.end_scd_len);
                t = e + END_SCD_IDLE_PS;
            }
            t = t.max(300_000_000);
            if self.lbpm {
                t = n.lbpms(d, t, self.caps[d], 3, true);
                let mut nn = 0;
                let _ = &mut nn;
                t = n.lbpms(d, t - 2 * PWM_PS + 2 * PWM_PS, self.ready[d], 3, false);
            }
            end = end.max(t);
        }
        for d in 0..2 {
            n.symbols(d, end + 100_000_000, 4, self.sym_step, self.gen2_syms);
        }
        (n, end + 200_000_000)
    }

    pub fn run(&self) -> Vec<&'static str> {
        let (n, end) = self.build();
        n.run(end).0
    }
}

pub fn neg_rule(rule: Rule) -> Vec<&'static str> {
    let mut p = Plan::healthy();
    match rule {
        Rule::ScdFormat => {
            // port 0's SCD1 train has a unit cut short: 7 logic values
            p.scd1[0] = [SCD1.to_vec(), SCD1[..3].to_vec()].concat();
        }
        Rule::ScdEnd => {
            // port 0 starts bursting again 10 us after its end-of-SCD burst
            p.scd1_end_gap = 10_000_000;
        }
        Rule::ScdOrder => {
            // port 0 sends SCD2 and port 1 never sent an SCD1 / SCD2 before it
            p.scd1[1] = Vec::new();
            p.scd2[0] = Some([SCD2, SCD2].concat());
            p.scd2[1] = None;
            p.lbpm = false;
            p.sym_step = TICK_PS;
            p.gen2_syms = false;
            // port 1's train is empty: nothing of port 1 is on the line before port 0's SCD2 unit
            let mut n = N::new();
            let t = n.scd(0, 1_000_000, &[SCD2, SCD2].concat());
            n.end_scd(0, t, END_SCD_BURST_PS);
            return n.run(t + 100_000_000).0;
        }
        Rule::LbpmFormat => {
            // port 0's capability LBPM has seven logic values
            p.cap_bits = 7;
            let (mut n, end) = {
                let mut n = N::new();
                let t = n.lbpm(0, 1_000_000, cap_byte(true), 7, true);
                n.lbpm(0, t, cap_byte(true), 8, false);
                (n, t + 200_000_000)
            };
            let _ = &mut n;
            return n.run(end).0;
        }
        Rule::LbpmFields => {
            // a PHY Capability LBPM with the reserved speed encoding 10b
            let mut n = N::new();
            let t = n.lbpms(0, 1_000_000, 0x08, 2, true);
            return n.run(t + 100_000_000).0;
        }
        Rule::CapMatch => {
            // port 0 (Gen 2) sends PHY Ready while port 1 (Gen 1) announced Gen 1: the match is Gen 1, port 0 never adjusted
            let mut n = N::new();
            let t1 = n.lbpms(1, 1_000_000, cap_byte(false), 3, true);
            let t0 = n.lbpms(0, 20_000_000, cap_byte(true), 3, true);
            let t0 = n.lbpms(0, t0, READY_BYTE, 3, false);
            let end = t0.max(t1) + 100_000_000;
            return n.run(end).0;
        }
        Rule::NegRate => {
            // both ports announce Gen 1 and exchange PHY Ready, then the symbols come at the Gen 2 rate
            p.caps = [cap_byte(false), cap_byte(false)];
            p.gen2_syms = false;
            p.sym_step = G2_TICK_PS;
        }
        _ => panic!("{rule:?} is not a negotiation rule"),
    }
    p.run()
}
