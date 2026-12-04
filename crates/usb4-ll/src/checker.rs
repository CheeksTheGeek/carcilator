// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The USB4 Logical Layer link checker: watches both directions of the line (`feed`) and reports every rule of `rules::Rule` that an observed transmitter
//! breaks. Simulator independent; the Carcilator foreign module and the Rust tests use the same `feed` / `finish` interface.
//!
//! Direction 0 is Port A's transmitter (A to B), direction 1 is Port B's. Every violation is flagged by its own rule, with the time of the offending unit.

use crate::enc23::Os;
use crate::gen4::{self, Ctl, TsKind};
use crate::lane::*;
use crate::line::*;
use crate::port::{decide, Decision};
use crate::rules::Rule;
use crate::sb::{self, lc, EltKind, LtKind, RxEvent, SbRx, Txn};
use crate::t::*;
use periph::Violation;
use std::collections::BTreeSet;

mod ext;
mod asym;
mod rxc;
mod arr;
pub mod lp4;

#[derive(Clone, Debug)]
pub struct CheckCfg {
    /// Divisor of the timers of 1 ms and above (defined here; 1 = the specification values). Must equal the Ports' `Cfg::tscale`.
    pub tscale: u64,
    /// Port A is the Downstream Facing Port (the Host Router side).
    pub a_is_dfp: bool,
    pub cable_gen3: bool,
    pub cable_gen4: bool,
    pub cable_asym: bool,
    /// The Transport Layer of the test sends Idle Packets only, so the first bytes of a link are checked against them (rule U4L-C11).
    pub tl_idle_only: bool,
    pub retimers: u8,
    /// A Gen 4 Link Recovery is expected (Connection Manager request, injected error): an ELT_Recovery with no other cause is a spurious one (U4L-D2) only when this is false.
    pub recovery_expected: bool,
    /// Enable Gen 4 Link Recovery (PORT_CS_19) of the Ports under check: a Gen 4 CLx exit that does not reach CL0 in time is answered by a Link Recovery (true) or a Disconnect (false).
    pub recovery_enabled: bool,
    /// Measurement tolerance in ps added to every timed limit (0 = ps-exact; the line model quantises edge times to the `lclk` period, README section 1).
    pub tol: u64,
    /// The Pattern field of a SET_TX_COMPLIANCE given to the Ports under test: the Raw units are then checked as that pattern (rule U4L-K1).
    pub comp: Option<u8>,
    /// The PM Secondary bit of the Lane 0 Adapter of Port A / Port B, when the observer knows it (a register, not a pin): the crossing-request rules U4L-L10 / L11 need it.
    pub pms: Option<[bool; 2]>,
    /// A Disconnect that lasted tDisconnectTx is intended (Router reset, Downstream Port Reset) and the Ports start Lane Initialization again: the checker starts over when SBTX is released
    /// (violations and counts are kept; defined here, off: the Port stays disconnected and the checker goes on checking that).
    pub reconnect: bool,
    /// Neither Port objects to any CLx state (the observer cannot see objections): a Port that is asked and has no objection answers with the CLx_ACK, never CL_NACK (U4L-L11).
    pub no_objection: bool,
    /// Maximum violations kept per rule.
    pub per_rule_cap: usize,
}

impl Default for CheckCfg {
    fn default() -> CheckCfg {
        CheckCfg { tscale: 1, a_is_dfp: true, cable_gen3: true, cable_gen4: false, cable_asym: false, tl_idle_only: true, retimers: 0, recovery_expected: true, recovery_enabled: true, tol: 0, comp: None, pms: None, no_objection: false, reconnect: false, per_rule_cap: 8 }
    }
}

impl CheckCfg {
    pub fn scaled(&self, ps: u64) -> u64 {
        if ps >= MS { ps / self.tscale.max(1) } else { ps }
    }
    /// Longest allowed Broadcast RT interval: 5 ms scaled, never below 300 us (a Broadcast RT takes 80 us on the wire; defined here).
    pub fn lane_params_max(&self) -> u64 {
        self.scaled(T_LANE_PARAMS_MAX).max(300 * US)
    }
}

#[derive(Clone, Debug, Default)]
struct SbObs {
    level: Option<bool>,
    edge_t: u64,
    // symbol in progress
    in_sym: bool,
    sym_t0: u64,
    nbits: usize,
    bits: u16,
    last_end: u64,
    pub high_since: Option<u64>,
    first_high: Option<u64>,
    pend_s1: Option<(u64, String)>,
    /// A pulse that is not a whole number of UIs and ended in a falling edge: a Disconnect starts there when the low lasts, a framing error otherwise (judged at the next rising edge).
    pend_s2: Option<(u64, String)>,
    /// The current low period was reported as a Disconnect.
    disc_hooked: bool,
}

#[derive(Clone, Debug)]
struct Lane23 {
    rx: LaneRx23,
    gn: Option<Gen>,
    mode: u8, // 0 none, 1 slos1, 2 slos2, 3 ts1, 4 ts2, 5 data, 6 other os
    slos_n: Option<usize>,
    slos_len: usize,
    slos1_full: u32,
    slos2_full: u32,
    ts1: u32,
    ts2: u32,
    saw_ts2_run: bool,
    fec_started: bool,
    active: bool,
    data_seen: bool,
    first_data_t: u64,
    first_active_t: u64,
    deskew_seen: u32,
    /// A De-skew Ordered Set was sent on this lane since the last TS1: a Symmetric Link.
    sym: bool,
    data_first_bytes: Vec<u8>,
    wake: bool,
    /// The lane saw LFPS before this sequence (a CLx exit): TS2 may follow SLOS1 directly (CL0s exit, 4.2.1.6.5.1.1 step 4).
    after_lfps: bool,
}

#[derive(Clone, Debug)]
struct Lane4 {
    rx: LaneRx4,
    active: bool,
    first_t: u64,
    kind: Option<TsKind>,
    ind: u8,
    cnt_ind2: u32,
    cnt_ind4: u32,
    cnt_ind6: u32,
    ts4_count: u32,
    ts4_ctr: i32,
    ts4_first_t: u64,
    blocks: u32,
    sets_since_first: u32,
    last_lfps_t: u64,
    lfps_cycles: u32,
    lfps_level: bool,
    lfps_rise_t: u64,
    lfps_fall_t: u64,
    lfps_first_t: u64,
    pub share: Option<Vec<(u16, bool)>>,
    share_t: u64,
    ei_since: Option<u64>,
    /// The last unit of the lane was electrical idle.
    ei_now: bool,
    cl_off_n: u32,
    cl_off_state: u8,
    cl_off_last: u64,
    cl_off_bad: bool,
    cl_off_runs: Vec<(u8, u32)>,
    /// Time of the first Set of the RS-FEC block / Training Sequence in progress.
    blk_t0: u64,
}

#[derive(Clone, Debug, Default)]
struct DirState {
    sb: SbObs,
    rx: Option<SbRx>,
    // transactions
    cmd: Option<(Txn, u64)>,
    cmds_from_peer_since: u32,
    bcast: Vec<u64>,
    bcast_params: Option<(u8, u8)>,
    read12: bool,
    reg12: Option<u32>,
    resume: [bool; 3],
    tx_ever: [bool; 3],
    lanes_active_first: Option<u64>,
    gate_checked: bool,
}

pub struct Checker {
    pub cfg: CheckCfg,
    v: Vec<Violation<Rule>>,
    d: [DirState; 2],
    l23: [[Lane23; 3]; 2],
    l4: [[Lane4; 3]; 2],
    t_last: u64,
    restart: bool,
    /// Intended Disconnects seen (`CheckCfg::reconnect`).
    pub disconnects: u32,
    both_high_since: Option<u64>,
    p2_done: Option<u64>,
    ssc_prev: [bool; 2],
    ssc_t: [u64; 2],
    decision_checked: bool,
    gnr: [Option<Gen>; 2],
    pub dec: [Option<Decision>; 2],
    counts: std::collections::BTreeMap<&'static str, usize>,
    /// LFPS cycles this direction had sent when the partner's first LFPS cycle appeared.
    cyc_at: [u32; 2],
    cl: [ClDir; 2],
    /// Time (ps) of the last Gen 2 / Gen 3 TSNOS per direction and lane, and the one of lane 0 not yet matched on lane 1.
    tsn3: [[u64; 2]; 2],
    tsn3_pend: [u64; 2],
    pc: [[Option<crate::comp::PatCheck>; 3]; 2],
    rc: RecChk,
    cl4_state: [u8; 2],
    ext: ext::Ext,
}

#[derive(Clone, Debug, Default)]
struct RecChk {
    active: bool,
    init: usize,
    elt: [Option<u64>; 2],
    txoff_checked: [bool; 2],
    abort_checked: [bool; 2],
    low: [bool; 2],
    restarted: bool,
    reset: [bool; 2],
    pub done: u32,
}

fn new_l23(_l: usize) -> Lane23 {
    Lane23 {
        rx: LaneRx23::new(Gen::G3),
        gn: None,
        mode: 0,
        slos_n: None,
        slos_len: 16,
        slos1_full: 0,
        slos2_full: 0,
        ts1: 0,
        ts2: 0,
        saw_ts2_run: false,
        fec_started: false,
        active: false,
        data_seen: false,
        first_data_t: 0,
        first_active_t: 0,
        deskew_seen: 0,
        sym: false,
        data_first_bytes: Vec::new(),
        wake: false,
        after_lfps: false,
    }
}

fn new_l4(l: usize) -> Lane4 {
    Lane4 {
        rx: LaneRx4::new(l),
        active: false,
        first_t: 0,
        kind: None,
        ind: 0,
        cnt_ind2: 0,
        cnt_ind4: 0,
        cnt_ind6: 0,
        ts4_count: 0,
        ts4_ctr: -1,
        ts4_first_t: 0,
        blocks: 0,
        sets_since_first: 0,
        last_lfps_t: 0,
        lfps_cycles: 0,
        lfps_level: false,
        lfps_rise_t: 0,
        lfps_fall_t: 0,
        lfps_first_t: 0,
        share: None,
        share_t: 0,
        ei_since: None,
        ei_now: false,
        cl_off_n: 0,
        cl_off_state: 0,
        cl_off_last: 0,
        cl_off_bad: false,
        cl_off_runs: Vec::new(),
        blk_t0: 0,
    }
}

impl Checker {
    pub fn new(cfg: CheckCfg) -> Checker {
        let mk = || [new_l23(0), new_l23(1), new_l23(2)];
        let mk4 = || [new_l4(0), new_l4(1), new_l4(2)];
        Checker {
            cfg,
            v: Vec::new(),
            d: [DirState::default(), DirState::default()],
            l23: [mk(), mk()],
            l4: [mk4(), mk4()],
            t_last: 0,
            both_high_since: None,
            p2_done: None,
            ssc_prev: [false; 2],
            ssc_t: [0; 2],
            decision_checked: false,
            gnr: [None; 2],
            dec: [None; 2],
            counts: Default::default(),
            cyc_at: [0; 2],
            cl: [ClDir::default(), ClDir::default()],
            tsn3: [[0; 2]; 2],
            restart: false,
            disconnects: 0,
            tsn3_pend: [0; 2],
            pc: Default::default(),
            rc: RecChk::default(),
            cl4_state: [0; 2],
            ext: ext::Ext::default(),
        }
    }

    pub fn violations(&self) -> &[Violation<Rule>] {
        &self.v
    }

    /// Tell the checker the generation direction `d` runs at (the Broadcast RT of Phase 4 announces it; a test that feeds a lane without the sideband sets it here).
    pub fn assume_gen(&mut self, d: usize, g: Gen) {
        self.gnr[d] = Some(g);
    }

    pub fn rule_ids(&self) -> BTreeSet<&'static str> {
        self.v.iter().map(|x| x.rule.id()).collect()
    }

    fn flag(&mut self, r: Rule, t: u64, msg: String) {
        let c = self.counts.entry(r.id()).or_insert(0);
        *c += 1;
        if *c <= self.cfg.per_rule_cap {
            self.v.push(Violation { rule: r, t, msg });
        }
    }

    // ----------------------------------------------------------------------------------------------------------------------------------------------
    // feed
    // ----------------------------------------------------------------------------------------------------------------------------------------------

    /// Observe both directions at time `t`: `a` are the pins Port A drives, `b` the pins Port B drives.
    pub fn feed(&mut self, t: u64, a: &Pins, b: &Pins) {
        self.t_last = t;
        for (d, p) in [(0usize, a), (1usize, b)] {
            self.feed_sb(d, t, p.sb);
            for l in 0..3 {
                self.feed_lane(d, l, t, &p.lane[l]);
            }
            self.feed_ssc(d, t, p.ssc);
        }
        self.rec_step(t);
        self.tsn3_tick(t);
        if std::mem::take(&mut self.restart) {
            self.restart_after_disconnect(t);
        }
        self.ext_tick(t);
        // both lines high long enough: Phase 2 is complete (4.1.2.2)
        let both = self.d[0].sb.level == Some(true) && self.d[1].sb.level == Some(true);
        if both {
            let s = *self.both_high_since.get_or_insert(t);
            if self.p2_done.is_none() && t - s >= T_CONNECT_RX_MIN {
                self.p2_done = Some(t);
            }
        } else {
            self.both_high_since = None;
        }
    }

    // ---- Gen 4 Link Recovery ------------------------------------------------------------------------------------------------------------------

    /// An ELT_Recovery Transaction of direction `d` ended at `t`.
    fn rec_elt(&mut self, d: usize, t: u64) {
        self.lp_elt(d, t);
        self.ext_rec_elt(d, t);
        let g4_cl0 = self.gnr[d] == Some(Gen::G4) && (self.l4[d][0].rx.scrambling() || self.rc.active || self.ext.lp.ex.active);
        if !g4_cl0 {
            self.flag(Rule::RecoveryGen, t, format!("dir {d}: ELT_Recovery outside a Gen 4 Link in CL0"));
        }
        if !self.rc.active && !self.cfg.recovery_expected {
            self.ext_recovery_cause(d, t);
        }
        if !self.rc.active {
            self.rc = RecChk { active: true, init: d, elt: [None; 2], ..RecChk::default() };
            self.rc.elt[d] = Some(t);
        } else if self.rc.elt[d].is_none() {
            self.rc.elt[d] = Some(t);
            let init = self.rc.init;
            if d != init {
                // the response is bounded to the first bit (a Transaction of three Symbols is 30 UI long, defined here)
                let first_bit = t.saturating_sub(30 * SB_UI_NOM);
                let t0 = self.rc.elt[init].unwrap_or(t);
                if first_bit > t0 + T_RECOVERY_RESPONSE_MAX + self.cfg.tol {
                    self.flag(Rule::RecoveryTiming, t, format!("dir {d}: ELT_Recovery response {} ps after the first one (max {} ps)", first_bit - t0, T_RECOVERY_RESPONSE_MAX));
                }
            }
        }
    }

    fn rec_step(&mut self, t: u64) {
        if !self.rc.active {
            return;
        }
        let tol = self.cfg.tol;
        for x in 0..2 {
            // a long low on SBTX (longer than any Symbol can be low) is a Disconnect
            let sb = &self.d[x].sb;
            if sb.level == Some(false) && t.saturating_sub(sb.edge_t) >= 30 * US && self.rc.elt[x].is_some() {
                self.rc.low[x] = true;
            }
            if let Some(te) = self.rc.elt[1 - x] {
                if !self.rc.txoff_checked[x] && t > te + T_RECOVERY_TX_OFF_MAX + tol {
                    self.rc.txoff_checked[x] = true;
                    if !self.l4[x][0].ei_now {
                        self.flag(Rule::RecoveryTiming, t, format!("dir {x}: transmitter still on {} ps after the partner's ELT_Recovery (max {} ps)", t - te, T_RECOVERY_TX_OFF_MAX));
                    }
                }
            }
        }
        for x in 0..2 {
            if !self.rc.reset[x] && self.rc.elt.iter().all(|e| e.is_some()) && self.l4[x][0].ei_now {
                // this direction restarts Lane Initialization from Phase 4: no tLTPhase4 wait, the Broadcast RT sequence starts anew
                self.rc.reset[x] = true;
                self.l4[x] = [new_l4(0), new_l4(1), new_l4(2)];
                self.d[x].bcast.clear();
                self.d[x].gate_checked = true;
            }
        }
        if self.rc.reset == [true, true] {
            self.rc.restarted = true;
            self.ext.lp = lp4::Lp4::default();
            self.ext.rec_err = None;
        }
        if self.rc.restarted && (0..2).all(|x| self.l4[x][0].rx.scrambling()) {
            self.rc.done += 1;
            self.rc = RecChk { done: self.rc.done, ..RecChk::default() };
            return;
        }
        for x in 0..2 {
            if let Some(te) = self.rc.elt[x] {
                if !self.rc.abort_checked[x] && t > te + self.cfg.scaled(T_RECOVERY_ABORT_MAX) + 150 * US + tol {
                    self.rc.abort_checked[x] = true;
                    if !self.rc.low[x] {
                        self.flag(Rule::RecoveryAbort, t, format!("dir {x}: not in CL0 {} ps after ELT_Recovery and no Disconnect", t - te));
                    }
                }
            }
        }
    }

    fn feed_ssc(&mut self, d: usize, t: u64, ssc: bool) {
        if ssc && !self.ssc_prev[d] {
            self.ssc_t[d] = t;
        }
        self.ssc_prev[d] = ssc;
    }

    // ----------------------------------------------------------------------------------------------------------------------------------------------
    // sideband
    // ----------------------------------------------------------------------------------------------------------------------------------------------

    fn feed_sb(&mut self, d: usize, t: u64, lvl: Option<bool>) {
        let Some(l) = lvl else {
            self.flag(Rule::UnknownBits, t, format!("dir {d}: sideband level is x / z"));
            return;
        };
        let tol = self.cfg.tol;
        let prev = self.d[d].sb.level;
        let ev = prev.is_none() || prev != Some(l);
        if !l && !ev && !self.d[d].sb.disc_hooked && t.saturating_sub(self.d[d].sb.edge_t) >= 30 * US {
            // SBTX low far longer than any Symbol can be low: a Disconnect that began at the falling edge
            self.d[d].sb.disc_hooked = true;
            let tf = self.d[d].sb.edge_t;
            self.ext_disconnect(d, tf);
        }
        if ev {
            self.d[d].sb.disc_hooked = false;
            let (ptime, plvl) = (self.d[d].sb.edge_t, prev);
            if l && plvl == Some(false) && self.cfg.reconnect && t.saturating_sub(ptime) + tol + 2 * TICK_G23_PS >= self.cfg.scaled(T_DISCONNECT_TX_MIN) {
                self.restart = true;
            }
            if let (Some(_), true) = (plvl, self.d[d].sb.in_sym) {
                // pulse inside a symbol: an integer number of UIs of 970 .. 1030 ns
                let dur = t - ptime;
                let k = ((dur + SB_UI_NOM / 2) / SB_UI_NOM).max(1);
                if dur + tol < k * SB_UI_MIN || dur > k * SB_UI_MAX + tol {
                    let m = format!("dir {d}: pulse of {dur} ps is not {k} UI of 970 .. 1030 ns");
                    if self.cfg.reconnect && !l {
                        self.d[d].sb.pend_s2 = Some((t, m));
                    } else {
                        self.flag(Rule::SbBitTime, t, m);
                    }
                }
            }
            self.d[d].sb.edge_t = t;
            if l {
                self.d[d].sb.high_since = Some(t);
                if self.d[d].sb.first_high.is_none() {
                    self.d[d].sb.first_high = Some(t);
                }
            } else {
                self.d[d].sb.high_since = None;
            }
            if l {
                if let Some((tp, m)) = self.d[d].sb.pend_s2.take() {
                    if t.saturating_sub(tp) <= 10 * SB_UI_MAX + tol {
                        self.flag(Rule::SbBitTime, tp, m);
                    }
                }
                if let Some((tp, m)) = self.d[d].sb.pend_s1.take() {
                    if t.saturating_sub(self.d[d].sb.sym_t0) <= 10 * SB_UI_MAX + tol {
                        self.flag(Rule::SbFraming, tp, m);
                    }
                }
            }
            // start of a symbol: falling edge with the receiver idle
            if !l && !self.d[d].sb.in_sym && prev == Some(true) {
                let gap = t.saturating_sub(self.d[d].sb.last_end);
                if self.d[d].sb.last_end != 0 && gap > T_SB_INTER_SYMBOL_GAP_MAX && self.d[d].rx.as_ref().is_some_and(|r| r.in_txn()) {
                    self.flag(Rule::SbSymbolGap, t, format!("dir {d}: {gap} ps between Symbols of one Transaction"));
                }
                // Device Router must not drive high before 25 us of high SBRX (rule I1) is checked at the rising edge below
                self.d[d].sb.in_sym = true;
                self.d[d].sb.sym_t0 = t;
                self.d[d].sb.nbits = 0;
                self.d[d].sb.bits = 0;
                if self.d[d].rx.is_none() {
                    self.d[d].rx = Some(SbRx::new());
                }
            }
            if l && prev == Some(false) && !self.d[d].sb.in_sym {
                self.check_early_high(d, t);
            }
            if l && prev.is_none() {
                self.check_early_high(d, t);
            }
        }
        self.d[d].sb.level = Some(l);
        // a low longer than any Symbol can be low (start bit + eight 0 bits = 9 UI) is a Disconnect (SBTX low for tDisconnectTx), not a Symbol
        if !l && self.d[d].sb.in_sym && t.saturating_sub(self.d[d].sb.edge_t) > 10 * SB_UI_MAX {
            self.d[d].sb.in_sym = false;
            self.d[d].sb.last_end = 0;
            self.d[d].rx = None;
        }
        // sample bits at mid-bit
        if self.d[d].sb.in_sym {
            let t0 = self.d[d].sb.sym_t0;
            let k = self.d[d].sb.nbits;
            if t >= t0 + (k as u64) * SB_UI_NOM + SB_UI_NOM / 2 {
                self.d[d].sb.bits |= (l as u16) << k;
                self.d[d].sb.nbits += 1;
                if self.d[d].sb.nbits == 10 {
                    let b = ((self.d[d].sb.bits >> 1) & 0xFF) as u8;
                    let stop = (self.d[d].sb.bits >> 9) & 1;
                    self.d[d].sb.in_sym = false;
                    self.d[d].sb.last_end = t0 + 10 * SB_UI_NOM;
                    if stop == 0 && (self.cfg.reconnect || (b == 0 && self.d[d].sb.bits == 0)) {
                        // all ten bits low: a Disconnect that has not yet lasted long enough to tell; judged at the next rising edge
                        self.d[d].sb.pend_s1 = Some((t, format!("dir {d}: stop bit of Symbol {b:02x} is 0")));
                    } else if stop == 0 {
                        self.flag(Rule::SbFraming, t, format!("dir {d}: stop bit of Symbol {b:02x} is 0"));
                    } else {
                        self.sb_symbol(d, t, b);
                    }
                }
            }
        }
    }

    fn check_early_high(&mut self, d: usize, t: u64) {
        // the Device Router (UFP) side may drive high only after SBRX (the other direction) has been high for tConnectRx
        let ufp = if self.cfg.a_is_dfp { 1 } else { 0 };
        if d == ufp {
            let other = &self.d[1 - d].sb;
            let ok = other.high_since.is_some_and(|h| t.saturating_sub(h) + self.cfg.tol >= T_CONNECT_RX_MIN);
            if !ok && !self.d[d].sb.first_high.is_some_and(|f| f < t) {
                self.flag(Rule::InitUfpEarlyHigh, t, "UFP drove SBTX high before SBRX was high for 25 us".to_string());
            }
        }
    }

    fn sb_symbol(&mut self, d: usize, t: u64, b: u8) {
        let mut rx = self.d[d].rx.take().unwrap_or_else(SbRx::new);
        let ev = rx.push(b);
        self.d[d].rx = Some(rx);
        match ev {
            Some(RxEvent::Txn(x)) => self.on_txn(d, t, x),
            Some(RxEvent::BadComplement) => self.flag(Rule::SbComplement, t, format!("dir {d}: LT / ELT complement Symbol is not the complement")),
            Some(RxEvent::BadCrc) => self.flag(Rule::SbCrc, t, format!("dir {d}: AT / RT Transaction with a bad CRC or without data")),
            Some(RxEvent::Discard) => self.flag(Rule::SbStuffing, t, format!("dir {d}: Transaction too long or ended without DLE ETX")),
            None => {}
        }
    }

    fn on_txn(&mut self, d: usize, t: u64, x: Txn) {
        self.asym_txn(d, t, &x);
        match &x {
            Txn::Lt { lse } => {
                let kind = LtKind::from_bits(lse & 7);
                let lane = (lse >> 5) & 1;
                if kind.is_none() || lse & 0x10 != 0 {
                    self.flag(Rule::SbLtFields, t, format!("dir {d}: LT with LSE {lse:02x}"));
                }
                match kind {
                    Some(LtKind::LrOff) if lane != 0 => self.flag(Rule::SbLtFields, t, "LT_LRoff with LSELane 1".into()),
                    Some(LtKind::SwitchRx2Tx) | Some(LtKind::SwitchAck) if lane != 1 => self.flag(Rule::SbLtFields, t, "LT_Switch with LSELane 0".into()),
                    Some(LtKind::Resume) => {
                        self.d[d].resume[lane as usize] = true;
                    }
                    _ => {}
                }
            }
            Txn::Elt { els } => {
                let k = (els >> 4) & 3;
                if k == EltKind::Recovery as u8 && els & 7 == 0 {
                    self.rec_elt(d, t);
                }
                if els & 7 != 0 || (k != EltKind::OpDone as u8 && k != EltKind::Recovery as u8) {
                    self.flag(Rule::SbLtFields, t, format!("dir {d}: ELT with ELSE {els:02x}"));
                }
            }
            Txn::At { stx, data } => self.on_at(d, t, *stx, data, &x),
            Txn::Rt { stx, data } => {
                if stx & 0x20 != 0 {
                    self.on_broadcast(d, t, *stx, data);
                } else {
                    self.on_at(d, t, *stx, data, &x);
                }
            }
        }
    }

    fn on_broadcast(&mut self, d: usize, t: u64, stx: u8, data: &[u8]) {
        if stx != sb::STX_RT_BROADCAST || data.len() != 2 {
            self.flag(Rule::SbStx, t, format!("dir {d}: Broadcast RT with STX {stx:02x} and {} data Symbols", data.len()));
            if data.len() != 2 {
                return;
            }
        }
        let (b2, b3) = (data[0], data[1]);
        let g = b3 >> 4;
        if b2 & 0xE2 != 0 || b2 & 0x10 != 0 || b2 & 1 == 0 || !matches!(g, 1 | 2 | 4) || (g == 4 && b2 & 0x08 != 0) {
            self.flag(Rule::SbBroadcastParams, t, format!("dir {d}: Broadcast RT parameters {b2:02x} {b3:02x}"));
        }
        // Phase 3 must have read register 12 first (4.1.2.3)
        if self.d[d].bcast.is_empty() && !self.d[d].read12 {
            self.flag(Rule::InitReadLinkConfig, t, format!("dir {d}: first Broadcast RT before the Link Configuration register was read"));
        }
        if let Some(&p) = self.d[d].bcast.last() {
            let dt = t - p;
            let (lo, hi) = (self.cfg.scaled(T_LANE_PARAMS_LANEINIT_MIN), self.cfg.lane_params_max());
            if dt + self.cfg.tol < lo || dt > hi + self.cfg.tol {
                self.flag(Rule::InitBroadcastInterval, t, format!("dir {d}: Broadcast RT interval {dt} ps outside {lo} .. {hi}"));
            }
        }
        self.d[d].bcast.push(t);
        self.d[d].bcast_params = Some((b2, b3));
        self.gnr[d] = Gen::from_code(g);
        self.check_decision(t);
    }

    fn check_decision(&mut self, t: u64) {
        if self.decision_checked {
            return;
        }
        let (Some(ra), Some(rb)) = (self.d[0].reg12, self.d[1].reg12) else { return };
        if self.d[0].bcast_params.is_none() || self.d[1].bcast_params.is_none() {
            return;
        }
        self.decision_checked = true;
        let da = decide(ra, rb, self.cfg.cable_gen3, self.cfg.cable_gen4, self.cfg.cable_asym);
        let db = decide(rb, ra, self.cfg.cable_gen3, self.cfg.cable_gen4, self.cfg.cable_asym);
        self.dec = [Some(da), Some(db)];
        for (d, dd) in [(0usize, da), (1usize, db)] {
            let (b2, b3) = self.d[d].bcast_params.unwrap();
            let want_g = match dd.gn {
                Some(Gen::G4) => 4,
                Some(Gen::G3) => 2,
                _ => 1,
            };
            let want_b3 = (want_g << 4) | ((dd.asym == 1) as u8) << 3 | ((dd.asym == 2) as u8) << 2 | (dd.en[1] as u8) << 1 | dd.en[0] as u8;
            let fec = b2 & 4 != 0;
            if b3 != want_b3 || fec != dd.fec {
                self.flag(Rule::InitDecision, t, format!("dir {d}: Broadcast RT {b2:02x} {b3:02x}, Table 4-30 gives gen {want_g} fec {} b3 {want_b3:02x}", dd.fec));
            }
        }
    }

    fn on_at(&mut self, d: usize, t: u64, stx: u8, data: &[u8], x: &Txn) {
        let is_rt = matches!(x, Txn::Rt { .. });
        let cmd = stx & 1 == 1;
        if !is_rt {
            // Table 4-7: StartAT 00b, ReturnBounce 0, Recipient 1, Bounce 0, Responder 0; CmdNotResp is free and bit 5 is reserved
            if stx & 0xDE != 0x04 {
                self.flag(Rule::SbStx, t, format!("dir {d}: AT STX {stx:02x}"));
            }
        }
        if data.len() > sb::MAX_DATA {
            self.flag(Rule::SbStuffing, t, "more than 66 Data Symbols".into());
        }
        if cmd {
            // length rules
            if data.len() >= 2 {
                let (len, w) = ((data[1] & 0x7F) as usize, data[1] & 0x80 != 0);
                if len > 64 || (w && data.len() != 2 + len) || (!w && data.len() != 2) {
                    self.flag(Rule::SbCmdLength, t, format!("dir {d}: Command LEN {len} with {} Data Symbols", data.len()));
                }
            }
            // a command from the other direction is an arriving command for our outstanding one
            if self.d[d].cmd.is_some() {
                let (old, t0) = self.d[d].cmd.clone().unwrap();
                let same = old == *x;
                let waited = t.saturating_sub(t0) + self.cfg.tol >= self.cfg.scaled(T_AT_TIMEOUT_MIN);
                let two = self.d[d].cmds_from_peer_since >= 2;
                if !same || !(waited || two) {
                    self.flag(Rule::SbCmdExclusive, t, format!("dir {d}: Command while a Response is awaited (same={same}, waited={waited}, peer commands={})", self.d[d].cmds_from_peer_since));
                }
            }
            self.d[d].cmd = Some((x.clone(), t));
            self.d[d].cmds_from_peer_since = 0;
            self.d[1 - d].cmds_from_peer_since += 1;
        } else {
            // a Response to the other direction's Command
            let o = 1 - d;
            let Some((c, t0)) = self.d[o].cmd.take() else { return };
            let cd = match &c {
                Txn::At { data, .. } | Txn::Rt { data, .. } => data.clone(),
                _ => vec![],
            };
            let dur = 10 * SB_UI_NOM * (data.len() as u64 + 6);
            if t.saturating_sub(t0) > self.cfg.scaled(T_CMD_RESPONSE_MAX) + dur + self.cfg.tol {
                self.flag(Rule::SbCmdResponseTime, t, format!("dir {d}: Response {} ps after the Command", t - t0));
            }
            self.check_response(d, t, &cd, data);
            if cd.len() >= 2 && cd[0] == 12 && cd[1] == 3 && cd[1] & 0x80 == 0 {
                self.d[o].read12 = true;
                if data.len() == 5 && data[0] == 12 && data[1] == 3 {
                    self.d[d].reg12 = Some(data[2] as u32 | (data[3] as u32) << 8 | (data[4] as u32) << 16);
                    self.check_decision(t);
                }
            }
        }
    }

    fn check_response(&mut self, d: usize, t: u64, cmd: &[u8], resp: &[u8]) {
        if cmd.len() < 2 || resp.len() < 2 {
            return;
        }
        if cmd[0] == 12 && cmd[1] & 0x80 == 0 && resp.len() == 5 && resp[0] == 12 && resp[1] == 3 {
            self.asym_reg12(d, t, resp[2]);
        }
        let (reg, len, w) = (cmd[0], (cmd[1] & 0x7F) as usize, cmd[1] & 0x80 != 0);
        let (rreg, rlen, rw) = (resp[0], (resp[1] & 0x7F) as usize, resp[1] & 0x80 != 0);
        let size = sb::reg_size(reg);
        let mut bad = rreg != reg || rw != w;
        if !w {
            bad |= resp.len() != 2 + rlen || rlen > len || size.map_or(rlen != 0, |s| rlen > s) || (size.is_some() && cmd.len() == 2 && rlen != len.min(size.unwrap()));
        } else {
            bad |= resp.len() != 3 || resp[2] > 1 || (resp[2] == 0 && Some(rlen) != size) || (resp[2] == 1 && rlen != 0);
        }
        if bad {
            self.flag(Rule::SbResponseFields, t, format!("dir {d}: Response {resp:02x?} to Command {cmd:02x?}"));
        }
    }

    // ----------------------------------------------------------------------------------------------------------------------------------------------
    // lanes
    // ----------------------------------------------------------------------------------------------------------------------------------------------

    fn feed_lane(&mut self, d: usize, l: usize, t: u64, w: &Word) {
        if w.kind != Kind::Ei && w.unk {
            self.flag(Rule::UnknownBits, t, format!("dir {d} lane {l}: unit has x / z bits"));
            return;
        }
        // lane activity gate (rule I4)
        if w.kind != Kind::Ei && w.kind != Kind::Lfps && self.d[d].lanes_active_first.is_none() {
            self.d[d].lanes_active_first = Some(t);
            self.check_gate(d, t);
        }
        self.ext_unit(d, l, t, w);
        let gn = self.gnr[d];
        self.l4[d][l].ei_now = w.kind == Kind::Ei;
        match w.kind {
            Kind::Ei => {
                if l == 0 {
                    self.cl_ei(d, t);
                }
                if l == 0 {
                    let tl = self.l4[d][0].last_lfps_t + TICK_G4_PS;
                    self.lp_lfps_end(d, tl);
                }
                if self.l4[d][l].cl_off_n > 0 {
                    // the end of a Gen 4 CLx entry run on this lane
                    self.ext_cl_off_end(d, l, t);
                    self.l4[d][l] = new_l4(l);
                }
                let g4 = &mut self.l4[d][l];
                if g4.ei_since.is_none() {
                    g4.ei_since = Some(t);
                }
                // an LFPS cycle is measured inside one burst: idle ends the burst
                g4.lfps_rise_t = 0;
                g4.lfps_fall_t = 0;
                g4.lfps_level = false;
                self.lane_idle(d, l, t);
            }
            Kind::Lfps => {
                self.lane_idle(d, l, t);
                self.l23[d][l].after_lfps = true;
                if l == 0 && !self.cl[d].in_burst {
                    self.cl_close(d, t);
                }
                self.lane4_lfps(d, l, t, w);
                if l == 0 {
                    let c = self.l4[d][0].lfps_cycles;
                    self.cl_lfps(d, t, w.d & 1 == 1, c);
                }
            }
            Kind::Set => {
                if matches!(gn, Some(Gen::G2) | Some(Gen::G3)) {
                    self.flag(Rule::UnitKind, t, format!("dir {d} lane {l}: Gen 4 Set at {gn:?}"));
                    return;
                }
                if w.trits().is_none() {
                    self.flag(Rule::IllegalTrit, t, format!("dir {d} lane {l}: Set with trit 3"));
                    return;
                }
                self.lane4_set(d, l, t, w);
            }
            Kind::Raw if self.cfg.comp.is_some() && w.d != crate::enc23::START_RS_FEC as u128 => self.comp_unit(d, l, t, w),
            Kind::Blk | Kind::Fec | Kind::Raw => {
                if gn == Some(Gen::G4) {
                    self.flag(Rule::UnitKind, t, format!("dir {d} lane {l}: Gen 2 / 3 unit at Gen 4"));
                    return;
                }
                self.lane23_unit(d, l, t, w);
            }
        }
        self.l4[d][l].ei_since = None;
    }

    /// A pattern unit of a transmitter in TX Compliance mode (8.3.2.2.1): the stream must be the pattern of the Pattern field.
    fn comp_unit(&mut self, d: usize, l: usize, t: u64, w: &Word) {
        let Some(pat) = self.cfg.comp.and_then(crate::comp::Pat::from_code) else { return };
        let chk = self.pc[d][l].get_or_insert_with(|| crate::comp::PatCheck::new(pat));
        let ok = if pat.is_gen4() {
            match gen4::unpack_set(w.d as u64) {
                Some(s) => chk.push_set(&s),
                None => false,
            }
        } else {
            chk.push_unit23(w.d)
        };
        if !ok {
            self.flag(Rule::CompPattern, t, format!("dir {d} lane {l}: the stream is not {pat:?}"));
        }
    }

    fn check_gate(&mut self, d: usize, t: u64) {
        let Some(p2) = self.p2_done else { return };
        let g = self.d[d].gate_checked;
        if g {
            return;
        }
        self.d[d].gate_checked = true;
        let nb = self.d[d].bcast.len();
        let rxd = self.d[1 - d].bcast.len();
        let el = t.saturating_sub(p2);
        let min = self.cfg.scaled(T_LT_PHASE4_MIN);
        if nb < 2 || rxd < 1 || el + self.cfg.tol + 2 * T_CONNECT_RX_MIN < min {
            self.flag(Rule::InitPhase4Gate, t, format!("dir {d}: transmitter start after {el} ps, {nb} Broadcast RT sent, {rxd} received (need {min} ps, 2, 1)"));
        }
    }

    /// An intended Disconnect is over (SBTX released after tDisconnectTx): both Ports start Lane Initialization again, so does the checker.
    fn restart_after_disconnect(&mut self, t: u64) {
        let (v, counts, disc) = (std::mem::take(&mut self.v), std::mem::take(&mut self.counts), self.disconnects + 1);
        // the sideband levels carry on (a line that is high stays high: the UFP's first rising edge of the new connection is still judged against SBRX)
        let sb: Vec<_> = self.d.iter().map(|x| (x.sb.level, x.sb.edge_t, x.sb.high_since)).collect();
        *self = Checker::new(self.cfg.clone());
        for (d, (lv, et, hs)) in sb.into_iter().enumerate() {
            self.d[d].sb.level = lv;
            self.d[d].sb.edge_t = et;
            self.d[d].sb.high_since = hs;
        }
        self.v = v;
        self.counts = counts;
        self.disconnects = disc;
        self.t_last = t;
    }

    /// A Gen 2 / Gen 3 TSNOS on lane `l` of direction `d` at `t`: on a Symmetric Link it is on both Lanes in the same unit (4.2.2.2).
    fn tsn3_item(&mut self, d: usize, l: usize, t: u64) {
        if l > 1 || !self.l23[d][0].sym {
            return;
        }
        self.tsn3[d][l] = t;
        if l == 0 {
            self.tsn3_pend[d] = t;
        } else if self.tsn3_pend[d] != 0 {
            let t0 = self.tsn3_pend[d];
            if t.abs_diff(t0) > self.cfg.tol {
                self.flag(Rule::TsnosLanes, t, format!("dir {d}: TSNOS on lane 1 {} ps after lane 0", t as i64 - t0 as i64));
            }
            self.tsn3_pend[d] = 0;
        }
    }

    fn tsn3_tick(&mut self, t: u64) {
        for d in 0..2 {
            let p = self.tsn3_pend[d];
            if p != 0 && t > p + 4 * TICK_G23_PS + self.cfg.tol && self.tsn3[d][1] < p {
                self.tsn3_pend[d] = 0;
                self.flag(Rule::TsnosLanes, t, format!("dir {d}: TSNOS on lane 0 at {p} ps but none on lane 1"));
            }
        }
    }

    /// Electrical idle or LFPS on a lane ends whatever sequence ran there: a new Training (or CLx exit) starts from a clean slate.
    fn lane_idle(&mut self, d: usize, l: usize, _t: u64) {
        let ln = &mut self.l23[d][l];
        if ln.mode != 0 || ln.active {
            let g = ln.gn.unwrap_or(Gen::G3);
            // a Symmetric Link stays one through a CL0s exit (the lane's transmitter was off, its De-skew Ordered Set is still due again)
            let sym = ln.sym;
            *ln = new_l23(l);
            ln.sym = sym;
            ln.after_lfps = false;
            ln.gn = Some(g);
            ln.rx = LaneRx23::new(g);
            ln.slos_len = if g == Gen::G2 { 32 } else { 16 };
        }
    }

    // ---- Gen 2 / Gen 3 ------------------------------------------------------------------------------------------------------------------------

    fn infer_gen(&mut self, d: usize, _l: usize, w: &Word) -> Gen {
        if let Some(g) = self.gnr[d] {
            return g;
        }
        if w.kind == Kind::Blk && matches!(w.s, 1 | 2) { Gen::G2 } else { Gen::G3 }
    }

    fn lane23_unit(&mut self, d: usize, l: usize, t: u64, w: &Word) {
        let g = self.infer_gen(d, l, w);
        {
            let ln = &mut self.l23[d][l];
            if ln.gn != Some(g) {
                ln.gn = Some(g);
                ln.rx = LaneRx23::new(g);
                ln.slos_len = if g == Gen::G2 && !ln.fec_started { 32 } else { 16 };
            }
            if !ln.active {
                ln.active = true;
                ln.first_active_t = t;
            }
        }
        self.d[d].tx_ever[l] = true;
        if w.kind == Kind::Blk {
            let ok = match g {
                Gen::G2 => matches!(w.s, 1 | 2),
                _ => matches!(w.s, 5 | 10),
            };
            if !ok {
                self.ext.anom_t[d] = t;
                self.flag(Rule::SyncHeader, t, format!("dir {d} lane {l}: sync bits {:b} at {g:?}", w.s));
                return;
            }
        }
        if w.kind == Kind::Raw {
            // START_RS_FEC (only this Raw value is legal outside compliance)
            if w.d != crate::enc23::START_RS_FEC as u128 {
                self.flag(Rule::UnitKind, t, "Raw unit that is not START_RS_FEC".into());
                return;
            }
            let want = self.d[d].bcast_params.is_none_or(|(b2, _)| b2 & 4 != 0);
            let ln = self.l23[d][l].clone();
            let ok = ((ln.mode == 2 && ln.slos2_full >= 1) || (ln.mode == 1 && ln.after_lfps && ln.slos1_full >= 1)) && ln.slos_n == Some(ln.slos_len - 1) && !ln.fec_started;
            if !ok || !want {
                self.flag(Rule::FecStart23, t, format!("dir {d} lane {l}: START_RS_FEC out of place (after SLOS2: {ok}, FEC enabled: {want}, mode {} n {:?} full {} started {})", ln.mode, ln.slos_n, ln.slos2_full, ln.fec_started));
            }
            self.l23[d][l].fec_started = true;
            self.l23[d][l].rx.push(w);
            return;
        }
        let items = self.l23[d][l].rx.push(w);
        for it in items {
            self.item23(d, l, t, it);
        }
    }

    fn item23(&mut self, d: usize, l: usize, t: u64, it: Rx23) {
        self.ext_item23(d, l, t, &it);
        if l == 0 {
            match &it {
                Rx23::Os(o) if Self::is_cl_os(*o) => self.cl_item(d, t, *o),
                Rx23::Data(_) => self.cl_data(d, t),
                Rx23::FecCorrected(_) | Rx23::StartFec => {}
                _ => self.cl_close(d, t),
            }
        }
        let g = self.l23[d][l].gn.unwrap_or(Gen::G3);
        let (n_ts1, n_ts2) = if g == Gen::G2 { (32u32, 16u32) } else { (16, 8) };
        match it {
            Rx23::Slos { two, n } => {
                let ln = &mut self.l23[d][l];
                let len = ln.slos_len;
                let start_ok = ln.mode == if two { 2 } else { 1 } && ln.slos_n.is_some_and(|p| (p + 1) % len == n);
                let fresh = n == 0 && !(ln.mode == if two { 2 } else { 1 } && ln.slos_n.is_some_and(|p| p + 1 != len));
                let bad = !(start_ok || fresh);
                let prev_mode = ln.mode;
                let s1 = ln.slos1_full;
                if n == len - 1 {
                    if two { ln.slos2_full += 1 } else { ln.slos1_full += 1 }
                }
                ln.mode = if two { 2 } else { 1 };
                ln.slos_n = Some(n);
                if matches!(prev_mode, 3..=5) {
                    // restart of Training (error recovery): counters restart
                    ln.ts1 = 0;
                    ln.ts2 = 0;
                    ln.slos1_full = if two { 0 } else { u32::from(n == len - 1) };
                    ln.slos2_full = if two { u32::from(n == len - 1) } else { 0 };
                    ln.fec_started = false;
                    ln.data_seen = false;
                }
                if bad {
                    self.flag(Rule::SlosContent, t, format!("dir {d} lane {l}: SLOS{} Symbol {n} out of sequence", if two { 2 } else { 1 }));
                }
                if two && prev_mode == 1 && s1 < 2 && n == 0 && prev_mode != 2 {
                    self.flag(Rule::TrainLock1, t, format!("dir {d} lane {l}: LOCK2 after {s1} complete SLOS1"));
                }
                if two && prev_mode == 0 {
                    self.flag(Rule::TrainOrder, t, format!("dir {d} lane {l}: Training starts with SLOS2"));
                }
            }
            Rx23::Wake { .. } => {
                self.l23[d][l].wake = true;
            }
            Rx23::Ts(ts) => {
                let raw = self.l23[d][l].rx.last_ts_raw.swap_bytes();
                if ts.lane as usize != l || ts.lbt != ts.lbt2 || (raw >> 29) & 7 != 0 {
                    self.flag(Rule::TsFields, t, format!("dir {d} lane {l}: TS fields lane {} lbt {} lbt2 {} rsvd {}", ts.lane, ts.lbt, ts.lbt2, (raw >> 29) & 7));
                }
                if ts.lbt == 1 {
                    // Lane Bonding: after the de-skew Ordered Set(s) the lane seeds are used (4.3.1.5 item 3)
                    let rx = &mut self.l23[d][l].rx;
                    rx.deskew_seed = Some(if l == 0 { crate::scr23::SEED_LANE0 } else { crate::scr23::SEED_LANE1 });
                    rx.deskew_need = if g == Gen::G3 { 2 } else { 1 };
                    rx.deskew_cnt = 0;
                }
                self.ts_item(d, l, t, ts.two, ts.lbt, n_ts1, n_ts2);
            }
            Rx23::Os(o) => {
                let ln = &mut self.l23[d][l];
                let prev = ln.mode;
                self.os_pre(d, l, t, prev, g, n_ts2);
                let ln = &mut self.l23[d][l];
                match o {
                    Os::Skip => {
                        if ln.mode == 1 || ln.mode == 2 {
                            self.flag(Rule::Skip23, t, format!("dir {d} lane {l}: SKIP between SLOS"));
                        }
                    }
                    Os::Deskew => {
                        ln.deskew_seen += 1;
                        ln.sym = true;
                        ln.mode = 6;
                        let need = if g == Gen::G3 { 2 } else { 1 };
                        let seen = ln.deskew_seen;
                        if seen > need {
                            self.flag(Rule::DeskewSend, t, format!("dir {d} lane {l}: {seen} de-skew Ordered Sets"));
                        }
                    }
                    _ => ln.mode = 6,
                }
                if o == Os::Tsnos {
                    self.tsn3_item(d, l, t);
                }
            }
            Rx23::BadOs => {
                let raw = self.l23[d][l].rx.last_raw.swap_bytes();
                let tsid = (raw >> 10) & 0x3F;
                if self.l23[d][l].rx.last_scr_ok && (tsid == 0b10_0110 || tsid == 0b01_1001) {
                    self.flag(Rule::TsFields, t, format!("dir {d} lane {l}: TS with invalid fields {raw:016x}"));
                } else {
                    self.flag(Rule::OsContent, t, format!("dir {d} lane {l}: undefined Ordered Set {raw:016x}"));
                }
            }
            Rx23::BadSync => self.flag(Rule::SyncHeader, t, "illegal sync".into()),
            Rx23::FecUncorrectable => self.flag(Rule::FecBlock23, t, format!("dir {d} lane {l}: uncorrectable RS-FEC block")),
            Rx23::FecCorrected(n) => self.flag(Rule::FecBlock23, t, format!("dir {d} lane {l}: RS-FEC block needed {n} corrections")),
            Rx23::StartFec => {}
            Rx23::Data(b) => {
                let ln = &mut self.l23[d][l];
                let prev = ln.mode;
                self.os_pre(d, l, t, prev, g, n_ts2);
                let ln = &mut self.l23[d][l];
                ln.mode = 5;
                if ln.rx.deskew_seed.is_some() {
                    // a Symmetric Link (bonding TS seen) must send the de-skew Ordered Set(s) before the first data (4.4.4)
                    ln.rx.deskew_seed = None;
                    self.flag(Rule::DeskewSend, t, format!("dir {d} lane {l}: data without the de-skew Ordered Set"));
                }
                let ln = &mut self.l23[d][l];
                if !ln.data_seen {
                    ln.data_seen = true;
                    ln.first_data_t = t;
                    ln.data_first_bytes = b.clone();
                    if self.cfg.tl_idle_only {
                        let sym = self.l23[d][l].deskew_seen > 0;
                        let ok = if sym { b.iter().enumerate().all(|(i, &x)| x == IDLE_PACKET[(2 * i + l) % 4]) } else { b.chunks(4).all(|c| c == IDLE_PACKET || c.len() < 4) };
                        if !ok {
                            self.flag(Rule::StartOfData23, t, format!("dir {d} lane {l}: first Data Symbol {:02x?} (deskew seen {}, sym {sym})", &b[..b.len().min(8)], self.l23[d][l].deskew_seen));
                        }
                    }
                }
            }
        }
    }

    /// State entered by the first item after a run: closes the run it ends and checks its minimum count.
    fn os_pre(&mut self, d: usize, l: usize, t: u64, prev: u8, _g: Gen, n_ts2: u32) {
        let ln = &mut self.l23[d][l];
        if prev == 4 && !ln.saw_ts2_run {
            ln.saw_ts2_run = true;
            if ln.ts2 < n_ts2 {
                let c = ln.ts2;
                self.flag(Rule::TrainTs2Count, t, format!("dir {d} lane {l}: left TS2 after {c} (need {n_ts2})"));
            }
        }
    }

    fn ts_item(&mut self, d: usize, l: usize, t: u64, two: bool, lbt: u8, n_ts1: u32, _n_ts2: u32) {
        let ln = &mut self.l23[d][l];
        let prev = ln.mode;
        if !two {
            if prev != 3 {
                // entry to TS1: after SLOS2 (>= 2 complete) or from CL0 (bonding)
                if prev == 2 {
                    let f = ln.slos2_full;
                    if f < 2 {
                        self.flag(Rule::TrainLock2, t, format!("dir {d} lane {l}: TS1 after {f} complete SLOS2"));
                    }
                } else if prev == 1 || prev == 0 || ((prev == 4 || prev == 5 || prev == 6) && lbt == 0) {
                    self.flag(Rule::TrainOrder, t, format!("dir {d} lane {l}: TS1 after mode {prev}"));
                }
                if !self.l23[d][l].fec_started && prev == 2 {
                    let want = self.d[d].bcast_params.is_some_and(|(b2, _)| b2 & 4 != 0);
                    if want {
                        self.flag(Rule::FecStart23, t, format!("dir {d} lane {l}: RS-FEC enabled in Phase 3 but not started before the first TS1"));
                    }
                }
                let ln = &mut self.l23[d][l];
                ln.ts1 = 0;
                ln.ts2 = 0;
                ln.saw_ts2_run = false;
            }
            let ln = &mut self.l23[d][l];
            ln.ts1 += 1;
            ln.mode = 3;
            ln.deskew_seen = 0;
            ln.sym = false;
        } else {
            if prev != 4 {
                if prev == 3 {
                    let c = ln.ts1;
                    if c < n_ts1 {
                        self.flag(Rule::TrainTs1Count, t, format!("dir {d} lane {l}: TS2 after {c} TS1 (need {n_ts1})"));
                    }
                } else if prev == 2 || (prev == 1 && !self.l23[d][l].after_lfps) || prev == 0 {
                    self.flag(Rule::TrainOrder, t, format!("dir {d} lane {l}: TS2 after mode {prev}"));
                }
                let g3 = self.gnr[d] == Some(Gen::G3);
                let ln = &mut self.l23[d][l];
                ln.ts2 = 0;
                ln.saw_ts2_run = false;
                if ln.sym && lbt == 0 {
                    // a TS2 run on a lane of a Symmetric Link that already sent its De-skew Ordered Set, without Lane Bonding Target: the CL0s exit (4.2.1.6.5.1.1); the Link resumes
                    // Symmetric operation whatever the TS2 says, ends with the De-skew Ordered Set again and loads the lane seeds with it
                    ln.deskew_seen = 0;
                    ln.rx.deskew_seed = Some(if l == 0 { crate::scr23::SEED_LANE0 } else { crate::scr23::SEED_LANE1 });
                    ln.rx.deskew_need = if g3 { 2 } else { 1 };
                    ln.rx.deskew_cnt = 0;
                }
            }
            let ln = &mut self.l23[d][l];
            ln.ts2 += 1;
            ln.mode = 4;
        }
    }

    // ---- Gen 4 -----------------------------------------------------------------------------------------------------------------------------------

    fn lane4_lfps(&mut self, d: usize, l: usize, t: u64, w: &Word) {
        let lvl = w.d & 1 == 1;
        let ln = &mut self.l4[d][l];
        if ln.lfps_first_t == 0 {
            ln.lfps_first_t = t;
            if l == 0 {
                self.cyc_at[1 - d] = self.l4[1 - d][0].lfps_cycles;
            }
        }
        let ln = &mut self.l4[d][l];
        if lvl != ln.lfps_level {
            if lvl {
                // rising edge: closes a cycle
                if ln.lfps_rise_t != 0 {
                    let period = t - ln.lfps_rise_t;
                    let high = ln.lfps_fall_t.saturating_sub(ln.lfps_rise_t);
                    let tol = self.cfg.tol;
                    let (pmin, pmax) = (LFPS_T_PERIOD_MIN, LFPS_T_PERIOD_MAX);
                    let duty_lo = LFPS_DUTY_MIN_PCT * period / 100;
                    let duty_hi = LFPS_DUTY_MAX_PCT * period / 100;
                    if period + tol < pmin || period > pmax + tol || high + tol < duty_lo || high > duty_hi + tol {
                        self.flag(Rule::LfpsShape, t, format!("dir {d} lane {l}: LFPS cycle period {period} ps high {high} ps"));
                    }
                }
                let ln = &mut self.l4[d][l];
                ln.lfps_rise_t = t;
                ln.lfps_cycles += 1;
                if l == 0 {
                    self.lp_lfps_rise(d, t);
                    self.rxc_lfps(d, t);
                }
            } else {
                ln.lfps_fall_t = t;
            }
            let ln = &mut self.l4[d][l];
            ln.lfps_level = lvl;
        }
        self.l4[d][l].last_lfps_t = t;
        let new_lane = l != 0 && (self.ext.asym.is_new_lane(d, l) || (self.l4[d][l].lfps_cycles == 1 && self.asym_lfps(d, l, t)));
        if l != 0 && self.gnr[d] == Some(Gen::G4) && !new_lane {
            // only Lane 0 sends LFPS in Lane Initialization (4.1.2.4 step 4b)
            self.flag(Rule::InitLfpsHandshake, t, format!("dir {d}: LFPS on lane {l}"));
        }
    }

    fn lane4_set(&mut self, d: usize, l: usize, t: u64, w: &Word) {
        if w.first {
            self.l4[d][l].blk_t0 = t;
        }
        if l == 0 {
            let tl = self.l4[d][0].last_lfps_t + TICK_G4_PS;
            self.lp_lfps_end(d, tl);
        }
        // the end of LFPS: tPreData and the stop rule
        {
            let ln = &mut self.l4[d][l];
            if !ln.active {
                ln.active = true;
                ln.first_t = t;
                if l == 0 && ln.lfps_first_t != 0 {
                    // idle time between the last LFPS and the first TS1
                    let idle = t.saturating_sub(ln.last_lfps_t) - TICK_G4_PS;
                    let tol = self.cfg.tol;
                    if idle + tol < T_PRE_DATA_MIN || idle > T_PRE_DATA_MAX + tol {
                        self.flag(Rule::InitPreData, t, format!("dir {d}: {idle} ps of idle between the last LFPS cycle and TS1"));
                    }
                    // LFPS stop rule: >= 16 cycles after the partner's first LFPS, and within tStopLFPS1 after that
                    let mine = self.l4[d][0].lfps_cycles;
                    let (theirs, partner_first, cyc_at, _) = self.partner_lfps(d);
                    let my_first = self.l4[d][0].lfps_first_t;
                    // cycles this lane sent after the partner's first LFPS cycle
                    let after = if partner_first >= my_first { mine.saturating_sub(cyc_at) } else { mine };
                    if !self.ext.lp.cl0s_init(d) && (theirs == 0 || after + 1 < LFPS_MIN_CYCLES_INIT) {
                        self.flag(Rule::InitLfpsHandshake, t, format!("dir {d}: LFPS stopped after {after} cycles since the partner's LFPS ({theirs} received)"));
                    }
                }
                if l != 0 && !self.l4[d][0].active {
                    self.flag(Rule::InitLfpsHandshake, t, format!("dir {d}: lane {l} transmits before lane 0 finished LFPS"));
                }
            }
        }
        {
            let ln = &mut self.l4[d][l];
            ln.sets_since_first = if w.first { 1 } else { ln.sets_since_first + 1 };
        }
        let item = self.l4[d][l].rx.push(w);
        if let Some(it) = item {
            self.item4(d, l, t, it);
        }
    }

    fn item4(&mut self, d: usize, l: usize, t: u64, it: Rx4) {
        match it {
            Rx4::Ts { kind, value, body_ok } => {
                if !body_ok {
                    self.flag(Rule::Ts4Body, t, format!("dir {d} lane {l}: TS body is not the pseudo-random pattern of the seed"));
                }
                if l == 0 || self.ext.asym.is_new_lane(d, l) {
                    let t0 = self.l4[d][l].blk_t0;
                    self.lp_ts(d, t0, t, kind, value);
                }
                self.ts4_seq(d, l, t, kind, value);
            }
            Rx4::Other => {
                let h = self.l4[d][l].rx.last_hdr;
                self.diagnose_header(d, l, t, &h);
            }
            Rx4::Block { syms, .. } => self.block4(d, l, t, syms),
            Rx4::BlockUncorrectable => {
                self.ext.anom_t[d] = t;
                self.flag(Rule::FecBlock4, t, "uncorrectable block".into())
            }
            Rx4::BadSet => {
                self.ext.anom_t[d] = t;
                self.flag(Rule::IllegalTrit, t, "bad set".into())
            }
            Rx4::FirstOs(c) => match c {
                Ctl::Unbond => self.asym_unbond_first(d, l, t),
                Ctl::Deskew(0) => self.asym_deskew_first(d, l),
                _ => {}
            },
            Rx4::ClOff { state, index } => {
                let rt = self.cfg.retimers;
                let ln = &mut self.l4[d][l];
                match ln.cl_off_runs.last_mut() {
                    Some((i, c)) if *i == index => *c += 1,
                    _ => ln.cl_off_runs.push((index, 1)),
                }
                if ln.cl_off_n > 0 && (ln.cl_off_state != state || index > rt) {
                    ln.cl_off_bad = true;
                }
                if ln.cl_off_n == 0 {
                    ln.cl_off_state = state;
                    ln.cl_off_bad = index != 0;
                }
                ln.cl_off_n += 1;
                ln.cl_off_last = t;
            }
        }
    }

    fn diagnose_header(&mut self, d: usize, l: usize, t: u64, h: &[u8; 28]) {
        if h.contains(&1) {
            self.flag(Rule::Ts4Pam2, t, format!("dir {d} lane {l}: header uses 1t"));
            return;
        }
        let mut bits = 0u32;
        for &x in h.iter() {
            bits = (bits << 1) | (x == 2) as u32;
        }
        if (bits >> 16) & 0xFFF != 0x7E0 {
            self.flag(Rule::Ts4Cursor, t, format!("dir {d} lane {l}: Cursor {:03x}", (bits >> 16) & 0xFFF));
            return;
        }
        let (a, b) = ((bits >> 12) & 0xF, (bits >> 8) & 0xF);
        if (bits >> 8) & 0xFF == 0xF0 {
            self.flag(Rule::Ts4Counter, t, format!("dir {d} lane {l}: TS4 Counter {:x} complement {:x}", (bits >> 4) & 0xF, bits & 0xF));
        } else if bits & 0xFF != 0x0F {
            self.flag(Rule::Ts4Counter, t, format!("dir {d} lane {l}: TS Counter {:02x}", bits & 0xFF));
        } else if a != (!b & 0xF) || !matches!(a, 1..=6) {
            self.flag(Rule::Ts4Indication, t, format!("dir {d} lane {l}: Indication {a:x} complement {b:x}"));
        } else {
            self.flag(Rule::Ts4Indication, t, format!("dir {d} lane {l}: unparsed header"));
        }
    }

    fn ts4_seq(&mut self, d: usize, l: usize, t: u64, kind: TsKind, value: u8) {
        let ordk = |k: TsKind| match k {
            TsKind::Ts1 => 1,
            TsKind::Ts2 => 2,
            TsKind::Ts3 => 3,
            TsKind::Ts4 => 4,
        };
        let prev = self.l4[d][l].kind;
        let prev_ind = self.l4[d][l].ind;
        // order
        if let Some(p) = prev {
            let bad = ordk(kind) < ordk(p) || ordk(kind) > ordk(p) + 1 || (kind == p && kind != TsKind::Ts4 && value < prev_ind);
            if bad {
                self.flag(Rule::Ts4Order, t, format!("dir {d} lane {l}: {kind:?}({value}) after {p:?}({prev_ind})"));
            }
        } else if kind != TsKind::Ts1 && self.l4[d][l].blocks == 0 {
            self.flag(Rule::Ts4Order, t, format!("dir {d} lane {l}: Training starts with {kind:?}"));
        }
        // counts of the Indication-2/4/6 TS before the next sub-state
        if let Some(p) = prev {
            if p != kind {
                let ln = &self.l4[d][l];
                let (need, got, what) = match p {
                    TsKind::Ts1 => (16, ln.cnt_ind2, "TS1(2)"),
                    TsKind::Ts2 => (16, ln.cnt_ind4, "TS2(4)"),
                    TsKind::Ts3 => (16, ln.cnt_ind6, "TS3(6)"),
                    TsKind::Ts4 => (0, 0, ""),
                };
                if got < need && !self.ext.lp.cl0s_init(d) && !self.ext.asym.is_new_lane(d, l) {
                    self.flag(Rule::Ts4Count, t, format!("dir {d} lane {l}: left {p:?} after {got} {what} (need {need})"));
                }
            }
        }
        {
            let ln = &mut self.l4[d][l];
            if prev != Some(kind) {
                ln.cnt_ind2 = 0;
                ln.cnt_ind4 = 0;
                ln.cnt_ind6 = 0;
            }
            match (kind, value) {
                (TsKind::Ts1, 2) => ln.cnt_ind2 += 1,
                (TsKind::Ts2, 4) => ln.cnt_ind4 += 1,
                (TsKind::Ts3, 6) => ln.cnt_ind6 += 1,
                _ => {}
            }
            ln.kind = Some(kind);
            ln.ind = value;
        }
        if kind == TsKind::Ts4 {
            self.ts4_counter(d, l, t, value);
            if value == 15 {
                // scrambling and pre-coding start with the first trit after TS4(Fh) (4.3.2.7)
                if self.ext.asym.is_new_lane(d, l) {
                    self.asym_ts4_f(d, l);
                } else {
                    let n = self.lanes_in_use4(d);
                    self.l4[d][l].rx.activate(n);
                }
            }
        }
    }

    fn ts4_counter(&mut self, d: usize, l: usize, t: u64, ctr: u8) {
        if self.ext.asym.is_new_lane(d, l) {
            // the new lane joins a running Link: the SSC is active already and the Counter counts up one TS4 at a time
            self.l4[d][l].ts4_ctr = ctr as i32;
            return;
        }
        let first = self.l4[d][l].ts4_ctr < 0;
        if first {
            self.l4[d][l].ts4_first_t = t;
            self.l4[d][l].ts4_count = 0;
            if ctr != 0 {
                self.flag(Rule::Ts4Seq, t, format!("dir {d} lane {l}: first TS4 has Counter {ctr}"));
            }
        }
        let prev = self.l4[d][l].ts4_ctr;
        if !first {
            let okstep = (prev == 0 && (ctr == 0 || ctr == 1)) || (prev >= 1 && ctr as i32 == prev + 1) || (ctr as i32 == prev && prev == 0);
            if !okstep {
                self.flag(Rule::Ts4Seq, t, format!("dir {d} lane {l}: TS4 Counter {prev} then {ctr}"));
            }
            // Counter leaves 0 only tSSCActivated after SSC activation (and SSC activation precedes it)
            if prev == 0 && ctr == 1 {
                let sscv = self.ssc_t[d];
                if sscv == 0 || !self.ssc_prev[d] {
                    self.flag(Rule::SscTiming, t, format!("dir {d}: TS4 Counter left 0 without SSC activation"));
                } else if t + self.cfg.tol < sscv + T_SSC_ACTIVATED_MIN {
                    self.flag(Rule::SscTiming, t, format!("dir {d}: Counter left 0 {} ps after SSC activation (min {} ps)", t - sscv, T_SSC_ACTIVATED_MIN));
                } else if t > sscv + T_SSC_ACTIVATED_MAX + self.cfg.tol {
                    self.flag(Rule::SscTiming, t, format!("dir {d}: Counter stayed 0 {} ps after SSC activation (max {} ps)", t - sscv, T_SSC_ACTIVATED_MAX));
                }
            }
        }
        if ctr == 0 && !self.ssc_prev[d] && t > self.l4[d][l].ts4_first_t + T_ACTIVATE_SSC_MAX + self.cfg.tol {
            let from_cld = true; // Lane Initialization from CLd allows 1000 us (Table 4-73)
            if !from_cld || t > self.l4[d][l].ts4_first_t + T_ACTIVATE_SSC_MAX_FROM_CLD {
                self.flag(Rule::SscTiming, t, format!("dir {d}: SSC not active {} ps after the first TS4", t - self.l4[d][l].ts4_first_t));
            }
        }
        self.l4[d][l].ts4_ctr = ctr as i32;
    }

    fn block4(&mut self, d: usize, l: usize, t: u64, syms: Vec<(u16, bool)>) {
        let n = (gen4::BLOCK_SYMS / syms.len().max(1)).clamp(1, 3);
        self.l4[d][l].share = Some(syms);
        self.l4[d][l].share_t = t;
        if (0..n).all(|k| self.l4[d][k].share.is_some()) {
            if self.l4[d][0].blocks == 0 && n > 1 {
                let times = [self.l4[d][0].share_t, self.l4[d][1].share_t, self.l4[d][2].share_t];
                self.ext_deskew4(d, n, t, times);
            }
            let shares: Vec<Vec<(u16, bool)>> = (0..n).map(|k| self.l4[d][k].share.take().unwrap()).collect();
            let first_block = self.l4[d][0].blocks == 0;
            self.l4[d][0].blocks += 1;
            match merge_block(&shares) {
                Err(()) => {
                    self.ext.anom_t[d] = t;
                    if !first_block {
                        self.ext.unc_t[d] = t;
                    }
                    if first_block {
                        self.flag(Rule::Scrambling4, t, format!("dir {d}: the first block after TS4(F) is not a code word (scrambler / pre-coder start)"));
                    } else {
                        self.flag(Rule::FecBlock4, t, format!("dir {d}: uncorrectable block"));
                    }
                }
                Ok((all, corrected)) => {
                    if corrected > 0 {
                        self.ext.anom_t[d] = t;
                        self.flag(Rule::FecBlock4, t, format!("dir {d}: block needed {corrected} corrections"));
                    }
                    self.block4_content(d, n, t, first_block, &all);
                }
            }
        }
    }

    fn lanes_in_use4(&self, d: usize) -> usize {
        (0..3).filter(|&k| self.l4[d][k].active).count().max(1)
    }

    fn block4_content(&mut self, d: usize, n: usize, t: u64, first: bool, all: &[(u16, bool)]) {
        let lead = if all[0].1 {
            Ctl::from_trits(gen4::sym_to_trits(all[0].0, true)).map(|c| (c, all.chunks(4).take(gen4::BLOCK_PAYLOAD_SETS).take_while(|g| g.iter().all(|s| s.1 && s.0 == all[0].0)).count()))
        } else {
            None
        };
        let t_start = self.l4[d][0].blk_t0;
        self.lp_block(d, t_start, t, lead, first);
        self.ext_tl_check(d, t_start, all);
        if let Some((Ctl::Unbond, k)) = lead {
            self.asym_unbond_block(d, t, k, n);
        }
        self.asym_block(d, t, n, all);
        // Gen 4 TSNOS (7.2.2): 24 Sets of three TSNOS Control Symbols and the Symbols Delay Data Symbol at the start of the block, one Symbols Delay (at most 1000) in all of them
        let mut tsn_sets = 0;
        if all[0].1 && Ctl::from_trits(gen4::sym_to_trits(all[0].0, true)) == Some(Ctl::Tsnos) {
            let sets: Vec<&[(u16, bool)]> = all.chunks(4).take(gen4::BLOCK_PAYLOAD_SETS).collect();
            tsn_sets = sets.iter().take_while(|g| g.len() == 4 && g[..3].iter().all(|s| s.1 && s.0 == all[0].0) && !g[3].1).count();
            let d0 = all[3].0;
            if tsn_sets != 24 {
                self.flag(Rule::TsnosGen4, t, format!("dir {d}: {tsn_sets} TSNOS Sets at the start of the block (24 required)"));
            } else if sets.iter().take(24).any(|g| g[3].0 != d0) {
                self.flag(Rule::TsnosGen4, t, format!("dir {d}: the Symbols Delay differs between the 24 TSNOS"));
            } else if d0 > 1000 {
                self.flag(Rule::TsnosGen4, t, format!("dir {d}: Symbols Delay {d0} above 1000"));
            }
        }
        // control Symbols must be known and an Ordered Set is four identical control Symbols
        for (j, s) in all.iter().take(480).collect::<Vec<_>>().chunks(4).enumerate().skip(tsn_sets) {
            let ctl: Vec<bool> = s.iter().map(|x| x.1).collect();
            if ctl.iter().any(|&c| c) {
                let ok = ctl.iter().all(|&c| c) && s.iter().all(|x| x.0 == s[0].0) && Ctl::from_trits(gen4::sym_to_trits(s[0].0, true)).is_some();
                if !ok {
                    self.flag(Rule::ControlSym4, t, format!("dir {d}: Set {j} has malformed control Symbols"));
                    break;
                }
            }
        }
        if first {
            let want = gen4::deskew_payload(n);
            if all[..480] != want[..] {
                self.flag(Rule::DeskewBlock4, t, format!("dir {d}: the first block after TS4(F) is not the De-skew Block"));
            }
        }
    }

    pub fn finish(&mut self, t: u64) {
        self.t_last = t;
        // LT_Resume for every transmitting lane at Gen 2 / Gen 3, and only those
        for d in 0..2 {
            if matches!(self.gnr[d], Some(Gen::G2) | Some(Gen::G3)) {
                for l in 0..2 {
                    let active = self.l23[d][l].active || self.d[d].tx_ever[l];
                    let res = self.d[d].resume[l];
                    if active != res {
                        self.flag(Rule::InitLtResume, t, format!("dir {d} lane {l}: transmits {active}, LT_Resume sent {res}"));
                    }
                }
            }
        }
        self.check_decision(t);
    }
}


// ---- low power (Gen 2 / Gen 3) --------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
struct ClDir {
    run: Option<(Os, u32, u64)>,
    last_t: u64,
    req_last: u64,
    ack_first: u64,
    nack_last: u64,
    off_first: u64,
    in_burst: bool,
    burst_c0: u32,
    burst_t0: u64,
    clx_end_t: u64,
    clx_run_done: bool,
    /// The last request run of this direction: its Ordered Set, first and last time.
    req_kind: Option<Os>,
    req_start: u64,
    req_end: u64,
    /// The CL_NACK run in progress replaced a request of this Port (crossing requests).
    cross_nack: bool,
    /// The end of the last such run of the PM primary: checked against the end of the partner's request run when that run closes.
    cross_nack_end: Option<u64>,
    bursts: u32,
    exit_dir_first: bool,
}

impl Checker {
    fn cl_tick_ps(&self, _d: usize) -> u64 {
        TICK_G23_PS
    }

    fn is_cl_os(o: Os) -> bool {
        matches!(o, Os::Cl1Req | Os::Cl2Req | Os::Cl1Ack | Os::Cl2Ack | Os::Cl0sAck | Os::ClNack | Os::ClOff)
    }

    /// A CLx Ordered Set seen on lane 0 of direction `d` (USB4 4.2.1.6.1.2).
    fn cl_item(&mut self, d: usize, t: u64, o: Os) {
        let tick = self.cl_tick_ps(d);
        let fec = self.l23[d][0].fec_started;
        let blk = if fec { 25 * tick } else { 0 };
        let tol = self.cfg.tol;
        let cur = self.cl[d].run;
        match cur {
            Some((ro, n, t0)) if ro == o => {
                self.cl[d].run = Some((ro, n + 1, t0));
                if matches!(o, Os::Cl1Req | Os::Cl2Req) {
                    self.cl[d].req_end = t;
                }
            }
            _ => {
                self.cl_close(d, t);
                self.cl[d].run = Some((o, 1, t));
                // start of a run
                match o {
                    Os::Cl1Req | Os::Cl2Req => {
                        self.cl[d].req_kind = Some(o);
                        self.cl[d].req_start = t;
                        self.cl[d].req_end = t;
                        // a new request starts a new exchange: the response of the previous one no longer counts
                        self.cl[1 - d].ack_first = 0;
                        let nack = self.cl[1 - d].nack_last;
                        if nack != 0 && t < nack + T_CLX_RETRY_MIN {
                            self.flag(Rule::ClRetry, t, format!("dir {d}: request {} ps after the CL_NACK", t - nack));
                        }
                    }
                    Os::Cl1Ack | Os::Cl2Ack | Os::Cl0sAck | Os::ClNack => {
                        self.cl_cross(d, t, o);
                        // the first response within tCLxRequest of the (last) request received
                        let req = self.cl[1 - d].req_last;
                        let host = (d == 0) == self.cfg.a_is_dfp;
                        let lim = if host { T_CLX_REQUEST_MAX_HOST } else { T_CLX_REQUEST_MAX_DEVICE };
                        if req != 0 && t > req + lim + blk + tol {
                            self.flag(Rule::ClRequestTime, t, format!("dir {d}: first response {} ps after the request (max {lim} ps)", t - req));
                        }
                        self.cl[d].ack_first = t;
                    }
                    Os::ClOff => {
                        let ack = self.cl[1 - d].ack_first;
                        if ack != 0 && t > ack + T_CLX_RESPONSE_MAX + blk + tol {
                            self.flag(Rule::ClResponseTime, t, format!("dir {d}: first CL_OFF {} ps after the response (max {} ps)", t - ack, T_CLX_RESPONSE_MAX));
                        }
                        self.cl[d].off_first = t;
                    }
                    _ => {}
                }
            }
        }
        if matches!(o, Os::Cl1Req | Os::Cl2Req) && cur.is_none_or(|(ro, _, _)| ro != o) {
            self.cl[d].req_last = t; // the start of a request run: tCLxRequest counts from the request, not from every repeat (defined here)
        }
        self.cl[d].last_t = t;
    }

    /// A response run starts in direction `d` right after this Port's own request run, while the partner's request was in the air too: crossing requests (4.2.1.6.1.2).
    fn cl_cross(&mut self, d: usize, t: u64, o: Os) {
        let (me, pr) = (&self.cl[d], &self.cl[1 - d]);
        let (Some(own), Some(par)) = (me.req_kind, pr.req_kind) else { return };
        // this Port's request was replaced by the response (nothing else in between), and the partner's request overlapped it
        if t > me.req_end + 40 * TICK_G23_PS + self.cfg.tol || pr.req_end + US < me.req_start || pr.req_start > t {
            return;
        }
        let pms = self.cfg.pms.map(|p| p[d]);
        let msg = |what: &str| format!("dir {d}: {what} after sending {} and receiving {}", own.name(), par.name());
        if own == par {
            self.cl[d].cross_nack = o == Os::ClNack;
            if pms == Some(false) && o != Os::ClNack {
                self.flag(Rule::ClCrossPrimary, t, msg(&format!("the PM primary answers {}", o.name())));
            }
            if pms == Some(true) && self.cfg.no_objection && o == Os::ClNack {
                self.flag(Rule::ClCrossSecondary, t, msg("the PM secondary rejects"));
            }
        } else if own == Os::Cl2Req {
            if o != Os::Cl1Ack {
                self.flag(Rule::ClCrossKinds, t, msg(&format!("{} instead of CL1_ACK", o.name())));
            }
        } else {
            self.flag(Rule::ClCrossKinds, t, msg(&format!("{} instead of going on with CL1_REQ", o.name())));
        }
    }

    /// The run of CLx Ordered Sets ends (any other item, idle or LFPS): its length is checked.
    fn cl_close(&mut self, d: usize, t: u64) {
        let Some((o, n, _t0)) = self.cl[d].run.take() else { return };
        let fec = self.l23[d][0].fec_started;
        let extra = if fec { 28 } else { 16 };
        match o {
            Os::Cl1Ack | Os::Cl2Ack | Os::ClOff => {
                if n < 375 || n > 375 + extra {
                    self.flag(if o == Os::ClOff { Rule::ClOffCount } else { Rule::ClAckCount }, t, format!("dir {d}: {} sent {n} times (375 required)", o.name()));
                }
            }
            Os::Cl0sAck | Os::ClNack => {
                let primary_cross = o == Os::ClNack && self.cl[d].cross_nack && self.cfg.pms.is_some_and(|p| !p[d]);
                if primary_cross {
                    // the rejection of a crossing request lasts as long as the partner's request arrives (U4L-L10)
                    let (end, pend) = (self.cl[d].last_t, self.cl[1 - d].req_end);
                    self.cl[d].cross_nack_end = Some(end);
                    if end > pend + 2 * US + self.cfg.tol {
                        self.flag(Rule::ClCrossPrimary, t, format!("dir {d}: the CL_NACK went on {} ps after the partner's request ended", end - pend));
                    }
                } else if n != 16 {
                    self.flag(Rule::ClAckCount, t, format!("dir {d}: {} sent {n} times (16 required)", o.name()));
                }
                if o == Os::ClNack {
                    self.cl[d].nack_last = t;
                    self.cl[d].cross_nack = false;
                }
            }
            Os::Cl1Req | Os::Cl2Req => {
                // REQ ends when the response arrives (the requester then sends CL_OFF) or on an error. A request that a PM primary rejected with CL_NACK (crossing requests) must
                // not outlast that CL_NACK: the primary rejects for as long as the request arrives (U4L-L10)
                if let Some(nend) = self.cl[1 - d].cross_nack_end.take() {
                    let (start, last) = (self.cl[d].req_start, self.cl[d].last_t);
                    if start <= nend && nend + self.cfg.tol + 2 * TICK_G23_PS < last {
                        self.flag(Rule::ClCrossPrimary, t, format!("dir {}: the CL_NACK ended {} ps before the partner's request did", 1 - d, last - nend));
                    }
                }
            }
            _ => {}
        }
        if matches!(o, Os::Cl1Ack | Os::Cl2Ack | Os::ClOff) {
            self.cl[d].clx_end_t = self.cl[d].last_t;
            self.cl[d].clx_run_done = true;
        }
    }

    /// Electrical idle starts on lane 0: the transmitter must be off within tTxOff of the last CL_OFF / ACK (4.2.1.6.1.2).
    fn cl_ei(&mut self, d: usize, t: u64) {
        if self.cl[d].in_burst {
            self.cl_burst_end(d, t);
        }
        if self.cl[d].run.is_some() {
            self.cl_close(d, t);
        }
        if self.cl[d].clx_run_done {
            self.cl[d].clx_run_done = false;
            let last = self.cl[d].clx_end_t;
            let fec = self.l23[d][0].fec_started;
            let blk = if fec { 25 * TICK_G23_PS } else { 0 };
            let lim = T_TX_OFF_MAX_G23 + blk + TICK_G23_PS;
            if t > last + lim + self.cfg.tol {
                self.flag(Rule::ClTxOff, t, format!("dir {d}: transmitter idle {} ps after the last CL_OFF / ACK (max {lim} ps)", t - last));
            }
        }
    }

    fn cl_data(&mut self, d: usize, t: u64) {
        // an ordered set run in progress that is a request must go on back to back (rule L1)
        if let Some((o, _, _)) = self.cl[d].run {
            if matches!(o, Os::Cl1Req | Os::Cl2Req) && self.cl[1 - d].ack_first == 0 {
                self.flag(Rule::ClReqBackToBack, t, format!("dir {d}: data between request Ordered Sets"));
            }
        }
        self.cl_close(d, t);
    }

    fn cl_lfps(&mut self, d: usize, t: u64, lvl: bool, cycles_now: u32) {
        if !self.cl[d].in_burst {
            self.cl[d].in_burst = true;
            self.cl[d].burst_c0 = cycles_now - u32::from(lvl);
            self.cl[d].burst_t0 = t;
            // the first of the two directions to send LFPS after a quiet period is the initiator of the exit
            self.cl[d].exit_dir_first = !self.cl[1 - d].in_burst && self.cl[1 - d].bursts == self.cl[d].bursts;
        }
    }

    fn cl_burst_end(&mut self, d: usize, t: u64) {
        if self.gnr[d] == Some(Gen::G4) {
            // the LFPS of a Gen 4 exit has its own rules (U4L-H7, U4L-H8)
            self.cl[d].in_burst = false;
            self.cl[d].bursts += 1;
            return;
        }
        let c = self.l4[d][0].lfps_cycles - self.cl[d].burst_c0;
        self.cl[d].in_burst = false;
        self.cl[d].bursts += 1;
        let min = if self.cl[d].exit_dir_first { LFPS_MIN_CYCLES_INIT } else { LFPS_MIN_CYCLES_RESPONSE };
        if c < min {
            self.flag(Rule::ClLfpsExit, t, format!("dir {d}: LFPS burst of {c} cycles (min {min})"));
        }
        if !self.cl[d].exit_dir_first && (c as u64) * LFPS_T_PERIOD_MIN > T_LFPS_DURATION_MAX {
            self.flag(Rule::ClLfpsExit, t, format!("dir {d}: response LFPS burst of {c} cycles exceeds tLFPSDuration"));
        }
        self.cl[d].burst_t0 = t;
    }
}


#[allow(dead_code)]
fn lc_unused() -> u32 {
    lc::EN_REQ_L0
}

impl Checker {
    /// Test hooks (`#[doc(hidden)]`) of `tests/boundary_tsn3.rs`: a Gen 2 / Gen 3 TSNOS on lane `l` of direction `d` at `t` (on a Symmetric Link when `symmetric`), and the periodic check.
    #[doc(hidden)]
    pub fn test_tsn3_item(&mut self, d: usize, l: usize, t: u64, symmetric: bool) {
        self.l23[d][0].sym = symmetric;
        self.tsn3_item(d, l, t);
    }

    #[doc(hidden)]
    pub fn test_tsn3_tick(&mut self, t: u64) {
        self.tsn3_tick(t);
    }
}
