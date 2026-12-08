// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The port monitor of the user refresh port: rules `UR-1..13` ([`crate::rules`]) on timestamped pin snapshots (picosecond resolution) plus the two things the
//! four ports cannot show, the `reg_config1` writes and the REF commands that reach the DRAM ([`Ev`]).
//!
//! Limits: a deadline is violated when the observation time is strictly later than the limit (the limit itself is allowed), so "exactly at the limit" passes and
//! "1 ps later" fails. The shadow adopts the faulty behaviour after a report (one fault, one report): a request flagged `UR-1` starts its ack clock when the
//! port becomes available, an ack flagged `UR-9` is not counted, a REF flagged `UR-12` consumes a pending count if there is one.

use crate::model::{Cfg, MAXCH, RANKS, Reg1};
use crate::rules::Rule;
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug, Default)]
pub struct Pins {
    pub en: [u8; MAXCH],
    pub ack: [u8; MAXCH],
    pub available: bool,
    pub cal_done: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Ev {
    /// A write of `reg_config1` at this instant: the new value.
    pub reg: Option<Reg1>,
    /// REF commands seen at the DRAM this instant, one bit per rank.
    pub refs: [u8; MAXCH],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Viol {
    pub rule: Rule,
    pub t: u64,
    pub ch: usize,
    pub rank: usize,
}

#[derive(Default, Clone)]
struct Rk {
    en: bool,
    ack: bool,
    /// The ack clock of the open request (None: not running).
    rise_t: Option<u64>,
    await_avail: bool,
    fall_t: Option<u64>,
    acked: bool,
    last_req: Option<u64>,
    rep_late: bool,
    rep_held: bool,
    rep_int: bool,
    suppress_fall: bool,
    /// A dropped request (UR-2, reported) may still be answered: that ack is not a UR-9 report.
    excuse_ack: bool,
    cnt: u32,
    /// REFs owed for counts already reported missing (a late REF is the same fault, not UR-10).
    credit: u32,
    pend: VecDeque<u64>,
}

pub struct Monitor {
    cfg: Cfg,
    rk: Vec<Vec<Rk>>,
    reg: Reg1,
    prev_avail: bool,
    off_since: [Option<u64>; MAXCH],
    rep_change: [bool; MAXCH],
    pub viol: Vec<Viol>,
    /// Completed handshakes (ack rises that answered a request) per channel and rank.
    pub acks: [[u64; RANKS]; MAXCH],
    /// REF commands accepted as serviced counts per channel and rank.
    pub refs: [[u64; RANKS]; MAXCH],
}

impl Monitor {
    pub fn new(cfg: Cfg) -> Monitor {
        Monitor {
            cfg,
            rk: vec![vec![Rk::default(); RANKS]; MAXCH],
            reg: Reg1::default(),
            prev_avail: false,
            off_since: [None; MAXCH],
            rep_change: [false; MAXCH],
            viol: Vec::new(),
            acks: [[0; RANKS]; MAXCH],
            refs: [[0; RANKS]; MAXCH],
        }
    }

    fn report(&mut self, rule: Rule, t: u64, ch: usize, rank: usize) {
        self.viol.push(Viol { rule, t, ch, rank });
    }

    pub fn step(&mut self, t: u64, p: &Pins, ev: &Ev) {
        let tclk = self.cfg.mc_clk_ps;
        let trefi = self.cfg.trefi_ps;
        let nch = self.cfg.channels;
        // register writes: UR-5 (mode with refresh enabled), the changeover clock of UR-6, the pause of the UR-11 clocks while refresh is disabled
        if let Some(n) = ev.reg {
            let o = self.reg;
            let any_on = |r: &Reg1| r.ref_en[..nch].iter().any(|&e| e);
            if n.ref_mode != o.ref_mode && (any_on(&o) || any_on(&n)) {
                self.report(Rule::ModeWrite, t, 0, 0);
            }
            for ch in 0..nch {
                if let Some(os) = self.off_since[ch]
                    && n.ref_en[ch]
                    && t > os + 9 * trefi
                    && !self.rep_change[ch]
                {
                    self.rep_change[ch] = true;
                    self.report(Rule::Changeover, t, ch, 0);
                }
                if o.ref_en[ch] && !n.ref_en[ch] {
                    self.off_since[ch] = Some(t);
                    self.rep_change[ch] = false;
                }
                if !o.ref_en[ch] && n.ref_en[ch] {
                    self.off_since[ch] = None;
                    for k in self.rk[ch].iter_mut() {
                        for e in k.pend.iter_mut() {
                            *e = (*e).max(t);
                        }
                    }
                }
            }
            self.reg = n;
        }
        // UR-13
        if p.available && !self.prev_avail && !p.cal_done {
            self.report(Rule::AvailEarly, t, 0, 0);
        }
        self.prev_avail = p.available;
        let live = p.available && p.cal_done;
        for ch in 0..nch {
            // UR-6: refresh disabled for longer than 9 * tREFI
            if let Some(os) = self.off_since[ch]
                && t > os + 9 * trefi
                && !self.rep_change[ch]
            {
                self.rep_change[ch] = true;
                self.report(Rule::Changeover, t, ch, 0);
            }
            for r in 0..RANKS {
                let bit = 1u8 << r;
                let en_n = p.en[ch] & bit != 0;
                let ack_n = p.ack[ch] & bit != 0;
                let mut k = std::mem::take(&mut self.rk[ch][r]);
                if k.await_avail && live {
                    k.await_avail = false;
                    k.rise_t = Some(t);
                }
                // deadlines (strictly later than the limit)
                if en_n
                    && k.en
                    && !k.acked
                    && let Some(rt) = k.rise_t
                    && t > rt + 16 * tclk
                    && !k.rep_late
                {
                    k.rep_late = true;
                    self.report(Rule::AckLate, t, ch, r);
                }
                if !en_n
                    && !k.en
                    && k.ack
                    && let Some(ft) = k.fall_t
                    && t > ft + 16 * tclk
                    && !k.rep_held
                {
                    k.rep_held = true;
                    self.report(Rule::AckHeld, t, ch, r);
                }
                if let Some(&a) = k.pend.front()
                    && self.reg.ref_en[ch]
                    && t > a + trefi / 4
                {
                    k.pend.pop_front();
                    k.cnt -= 1;
                    k.credit += 1;
                    self.report(Rule::RefMissing, t, ch, r);
                }
                if let Some(lr) = k.last_req
                    && t > lr + 7 * trefi
                    && !k.rep_int
                {
                    k.rep_int = true;
                    self.report(Rule::Interval, t, ch, r);
                }
                // edges
                if en_n && !k.en {
                    if !live {
                        self.report(Rule::ReqEarly, t, ch, r);
                        k.await_avail = true;
                        k.rise_t = None;
                    } else {
                        k.rise_t = Some(t);
                    }
                    if k.ack && ack_n {
                        self.report(Rule::ReqReassert, t, ch, r);
                        k.suppress_fall = true;
                    }
                    k.rep_late = false;
                    k.excuse_ack = false;
                    k.acked = k.ack && ack_n;
                    k.last_req = Some(t);
                    k.rep_int = false;
                }
                if !en_n && k.en {
                    if !k.acked && !ack_n {
                        self.report(Rule::DropEarly, t, ch, r);
                        k.excuse_ack = true;
                    }
                    k.fall_t = Some(t);
                    k.rep_held = false;
                    k.rise_t = None;
                    k.await_avail = false;
                }
                if ack_n && !k.ack {
                    if k.en || en_n || k.excuse_ack {
                        k.excuse_ack = false;
                        k.acked = true;
                        k.cnt += 1;
                        k.pend.push_back(t);
                        self.acks[ch][r] += 1;
                    } else {
                        self.report(Rule::AckSpurious, t, ch, r);
                    }
                }
                if !ack_n && k.ack {
                    if k.en && en_n && !k.suppress_fall {
                        self.report(Rule::AckSpurious, t, ch, r);
                    }
                    k.suppress_fall = false;
                }
                k.en = en_n;
                k.ack = ack_n;
                // REF commands at the DRAM
                if ev.refs[ch] & bit != 0 {
                    if !(p.available && self.reg.ref_en[ch]) {
                        self.report(Rule::RefDisabled, t, ch, r);
                    } else if k.cnt == 0 && k.credit > 0 {
                        k.credit -= 1;
                    } else if k.cnt == 0 {
                        self.report(Rule::RefNoCount, t, ch, r);
                    }
                    if k.cnt > 0 {
                        k.cnt -= 1;
                        k.pend.pop_front();
                        self.refs[ch][r] += 1;
                    }
                }
                self.rk[ch][r] = k;
            }
        }
    }
}
