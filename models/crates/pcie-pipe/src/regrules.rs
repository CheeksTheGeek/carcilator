// SPDX-License-Identifier: GPL-3.0-or-later
//! Register-level rules of the PIPE message bus (Rev 7.1 chapters 7, 8.29, 9.7 .. 9.10): what the transactions of `rules.rs` (framing, write_ack,
//! read completion) mean for the equalization and margining registers. One [`RegChecker`] watches one lane's bus pair (every lane has its own);
//! the rules are named `PIPE-REG-nn` and each has a negative test in this file that raises exactly its own id.
//!
//! Limits cited to the specification are the specification's; a limit marked "defined here" is a model choice. The rules for the registers of a PHY
//! that "requires dynamic preset coefficient updates" (7.1.16) apply only when [`RegCfg::dynamic_presets`] is set.

use crate::mbreg::{self, mac, phy};
use crate::mbus::{Dec, Decoder, Msg};
use crate::pipe::{MacSigs, PhySigs};
use pcievhost::specphy::train::coef_legal;
use std::collections::HashMap;

pub struct RegRule {
    pub id: &'static str,
    pub cite: &'static str,
    pub text: &'static str,
}

pub const REG_RULES: &[RegRule] = &[
    RegRule { id: "PIPE-REG-01", cite: "9.8 Figure 9-10 (1) p.181, 8.29.1 p.158", text: "PhyStatus deasserts after reset only after the write_ack of the PHY's LocalFS / LocalLF writes" },
    RegRule { id: "PIPE-REG-02", cite: "8.29.2 p.159, 9.8 Figure 9-10 (2)", text: "the PhyStatus pulse of a rate change to 16.0 GT/s and above comes after the write_ack of that rate's LocalFS / LF writes" },
    RegRule { id: "PIPE-REG-03", cite: "9.8 p.181 Figure 9-11, 7.2.19 p.106", text: "LocalFS / LocalLF of a rate are written before or with the coefficients returned for a preset of that rate" },
    RegRule { id: "PIPE-REG-04", cite: "8.29.1 p.158 Table 8-8", text: "one outstanding posted-to-posted write (Rx Margin Control, GetLocalPresetCoefficients, RxEqEval) until the PHY's write in response" },
    RegRule { id: "PIPE-REG-05", cite: "8.29.1 p.159 Table 8-9", text: "a register group (PHY Tx Control 2/3/4, MAC Tx Status 0/1/2, MAC Rx Status 4/5) is written as one uncommitted-then-committed sequence" },
    RegRule { id: "PIPE-REG-06", cite: "7.1.16 Table 7-17 p.90, 9.9 Figure 9-12 p.181", text: "the PHY answers GetLocalPresetCoefficients within 128 ns" },
    RegRule { id: "PIPE-REG-07", cite: "7.1.16 Table 7-17 p.90", text: "LocalPresetIndex is one of the defined encodings (the others are reserved)" },
    RegRule { id: "PIPE-REG-08", cite: "7.1.13 Table 7-14 p.88, Base 4.2.4.1 rules a to d", text: "TxDeemph carries a legal coefficient set for the PHY's LocalFS / LF" },
    RegRule { id: "PIPE-REG-09", cite: "7.1.7 Table 7-8 p.85", text: "RxEqEval is set at the same time as RxEqInProgress" },
    RegRule { id: "PIPE-REG-10", cite: "9.10 Figure 9-13 p.182, 7.2.9 p.100", text: "Link Evaluation Feedback is written only in answer to RxEqEval (or an aborted one)" },
    RegRule { id: "PIPE-REG-11", cite: "7.1.7 Table 7-8 p.85", text: "RxEqInProgress is cleared at the end of the equalization (before the next rate change)" },
    RegRule { id: "PIPE-REG-12", cite: "Table 6-10 p.67 write_ack, defined here (the bound)", text: "the MAC acknowledges a write_committed of the PHY within the bound" },
    RegRule { id: "PIPE-REG-13", cite: "7.1.1 Table 7-2 p.81, 7.1.2 Table 7-3 p.81", text: "Margin Voltage or Timing and Margin Direction change only while margining is stopped" },
    RegRule { id: "PIPE-REG-14", cite: "7.2.1 Table 7-26 p.97, 8.30 Table 8-10 p.160", text: "Margin Status / Margin Nak only in answer to a write to the margin controls" },
    RegRule { id: "PIPE-REG-15", cite: "7.2.1 Table 7-26 p.97", text: "Margin Nak and Margin Status are not set together" },
    RegRule { id: "PIPE-REG-16", cite: "7.1.7 Table 7-8 p.85", text: "after InvalidRequest the MAC asks for an evaluation of the last valid setting a second time (RxEqEval) before RxEqInProgress ends" },
];

pub fn reg_rule_index(id: &str) -> usize {
    REG_RULES.iter().position(|r| r.id == id).unwrap_or_else(|| panic!("unknown register rule {id}"))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegViolation {
    pub rule: &'static str,
    pub cycle: u64,
    pub lane: usize,
    pub msg: String,
}

impl std::fmt::Display for RegViolation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let r = &REG_RULES[reg_rule_index(self.rule)];
        write!(f, "PIPE VIOLATION {} lane {} cycle {}: {} [{}; {}]", self.rule, self.lane, self.cycle, self.msg, r.text, r.cite)
    }
}

#[derive(Clone, Debug)]
pub struct RegCfg {
    pub pclk_mhz: u32,
    pub lane: usize,
    /// The PHY requires dynamic preset coefficient updates (it writes LocalFS / LF and answers GetLocalPresetCoefficients).
    pub dynamic_presets: bool,
    /// PIPE-REG-12: PCLKs the MAC may take to acknowledge a PHY write_committed (defined here).
    pub ack_bound: u64,
}

impl RegCfg {
    pub fn new(pclk_mhz: u32, lane: usize, dynamic_presets: bool) -> Self {
        RegCfg { pclk_mhz, lane, dynamic_presets, ack_bound: 256 }
    }

    /// 128 ns in PCLK (7.1.16).
    pub fn get_bound(&self) -> u64 {
        (u64::from(self.pclk_mhz) * 128).div_ceil(1000)
    }
}

#[derive(Default, Clone)]
struct Dir {
    dec: Decoder,
    buf: Vec<(u16, u8)>,
}

impl Dir {
    /// A committed group completed on this byte: (writes, wrote_committed). `None` while nothing completed.
    fn push(&mut self, b: u8) -> (Option<Vec<(u16, u8)>>, bool) {
        match self.dec.push(b) {
            Dec::Msg(Msg::WriteU { addr, data }) => {
                self.buf.push((addr, data));
                (None, false)
            }
            Dec::Msg(Msg::WriteC { addr, data }) => {
                self.buf.push((addr, data));
                (Some(std::mem::take(&mut self.buf)), false)
            }
            Dec::Msg(Msg::WriteAck) => (None, true),
            _ => (None, false),
        }
    }
}

pub struct RegChecker {
    cfg: RegCfg,
    pub violations: Vec<RegViolation>,
    cycle: u64,
    m2p: Dir,
    p2m: Dir,
    prev_reset_n: bool,
    prev_ps: bool,
    prev_rate: u8,
    /// After reset: until PhyStatus falls; whether the FS / LF group was acknowledged.
    boot: bool,
    /// PHY committed groups not yet acknowledged by the MAC (cycle committed), oldest first.
    phy_unacked: Vec<u64>,
    /// MAC committed groups not yet acknowledged (to pair acks with the sender): a write_ack on m2p acknowledges the PHY's oldest.
    fs_seen: [bool; 6],
    lf_seen: [bool; 6],
    fs: [u8; 6],
    lf: [u8; 6],
    /// FS / LF group of the new rate: (rate, cycle written, acknowledged).
    fslf_open: Option<(u8, bool)>,
    rate_pend: Option<u8>,
    /// GetLocalPresetCoefficients request: (cycle, rate of the index).
    get_open: Option<(u64, u8)>,
    p2p_open: Vec<(u64, &'static str)>,
    margin_ctl: (u8, u8),
    margin_pending: u32,
    eval_open: bool,
    eval_grace: u32,
    inprogress: bool,
    invalid_pending: bool,
    /// InvalidRequest (Rx Control3 bit 2) asserted by the MAC this often, and RxEqEval asserted again after it (7.1.7: "must subsequently ask the PHY to perform an RxEQ evaluation using the last valid setting a second time").
    pub n_invalid: u32,
    pub n_second_eval: u32,
    regs: HashMap<u16, u8>,
    pub groups_mac: u64,
    pub groups_phy: u64,
}

impl RegChecker {
    pub fn new(cfg: RegCfg) -> Self {
        RegChecker {
            cfg,
            violations: Vec::new(),
            cycle: 0,
            m2p: Dir::default(),
            p2m: Dir::default(),
            prev_reset_n: false,
            prev_ps: true,
            prev_rate: 0,
            boot: false,
            phy_unacked: Vec::new(),
            fs_seen: [false; 6],
            lf_seen: [false; 6],
            fs: [0; 6],
            lf: [0; 6],
            fslf_open: None,
            rate_pend: None,
            get_open: None,
            p2p_open: Vec::new(),
            margin_ctl: (0, 0),
            margin_pending: 0,
            eval_open: false,
            eval_grace: 0,
            inprogress: false,
            invalid_pending: false,
            n_invalid: 0,
            n_second_eval: 0,
            regs: HashMap::new(),
            groups_mac: 0,
            groups_phy: 0,
        }
    }

    fn event(&mut self, rule: &'static str, msg: String) {
        self.violations.push(RegViolation { rule, cycle: self.cycle, lane: self.cfg.lane, msg });
    }

    pub fn ids(&self) -> Vec<&'static str> {
        let mut v: Vec<_> = self.violations.iter().map(|x| x.rule).collect();
        v.sort_unstable();
        v.dedup();
        v
    }

    /// One PCLK: the MAC's signals this cycle and the PHY's signals visible in the same cycle.
    pub fn step(&mut self, m: &MacSigs, p: &PhySigs) {
        self.cycle += 1;
        if !m.reset_n {
            // everything starts over
            let (cfg, viol, cyc) = (self.cfg.clone(), std::mem::take(&mut self.violations), self.cycle);
            let (gm, gp) = (self.groups_mac, self.groups_phy);
            *self = RegChecker::new(cfg);
            self.violations = viol;
            self.cycle = cyc;
            self.groups_mac = gm;
            self.groups_phy = gp;
            self.prev_reset_n = false;
            self.prev_ps = p.phy_status;
            return;
        }
        if !self.prev_reset_n {
            self.boot = self.cfg.dynamic_presets;
        }
        self.prev_reset_n = true;
        let rate_changed = m.rate != self.prev_rate;
        if rate_changed {
            self.rate_pend = Some(m.rate);
            // RxEqInProgress must have ended with the equalization (7.1.7)
            if self.inprogress {
                self.event("PIPE-REG-11", "the rate changes while RxEqInProgress is still set".into());
                self.inprogress = false;
            }
            self.fslf_open = None;
        }
        self.prev_rate = m.rate;
        // ---- the PHY's groups (P2M) and the MAC's acks of them (M2P)
        if let (Some(w), _) = self.p2m.push(p.p2m) {
            self.groups_phy += 1;
            self.phy_commit(&w);
        }
        let (grp, ack) = self.m2p.push(m.m2p);
        if let Some(w) = grp {
            self.groups_mac += 1;
            self.mac_commit(&w, m);
        }
        // a write_ack in M2P acknowledges the PHY's oldest unacknowledged group
        if ack && !self.phy_unacked.is_empty() {
            self.phy_unacked.remove(0);
            self.on_ack();
        }
        // PIPE-REG-12
        let bound = self.cfg.ack_bound;
        let cyc = self.cycle;
        if self.phy_unacked.first().is_some_and(|&t| cyc - t > bound) {
            self.event("PIPE-REG-12", format!("a PHY write_committed is not acknowledged within {bound} PCLK"));
            self.phy_unacked.remove(0);
        }
        // PIPE-REG-06
        let gb = self.cfg.get_bound();
        if let Some((t, _)) = self.get_open {
            if cyc - t > gb {
                self.event("PIPE-REG-06", format!("no answer to GetLocalPresetCoefficients within {gb} PCLK (128 ns)"));
                self.get_open = None;
            }
        }
        // PIPE-REG-01: PhyStatus falls after reset
        if self.boot && self.prev_ps && !p.phy_status {
            let acked = self.fs_seen[2] && self.lf_seen[2] && self.phy_unacked.is_empty();
            if !acked {
                self.event("PIPE-REG-01", "PhyStatus deasserts after reset before the write_ack of LocalFS / LocalLF".into());
            }
            self.boot = false;
        }
        // PIPE-REG-02: the pulse of the rate change
        if p.phy_status && !self.prev_ps {
            if let Some(r) = self.rate_pend.take() {
                if self.cfg.dynamic_presets && r >= 3 && mbreg::fs_lf_addr(r).is_some() {
                    let done = matches!(self.fslf_open, Some((rr, true)) if rr == r);
                    if !done {
                        self.event("PIPE-REG-02", format!("the PhyStatus pulse of the rate change to {r} comes before the write_ack of its LocalFS / LF"));
                    }
                }
            }
        }
        self.prev_ps = p.phy_status;
        if self.eval_grace > 0 {
            self.eval_grace -= 1;
        }
    }

    fn on_ack(&mut self) {
        if let Some((r, false)) = self.fslf_open {
            self.fslf_open = Some((r, true));
        }
    }

    /// A committed group of the PHY (P2M): `w` in order.
    fn phy_commit(&mut self, w: &[(u16, u8)]) {
        let touched = |a: u16| w.iter().any(|&(x, _)| x == a);
        let cyc = self.cycle;
        self.phy_unacked.push(cyc);
        // FS / LF per rate
        for r in 2..=5u8 {
            let (fa, la) = mbreg::fs_lf_addr(r).unwrap();
            for &(a, d) in w {
                if a == fa {
                    self.fs_seen[r as usize] = true;
                    self.fs[r as usize] = d & 0x3f;
                }
                if a == la {
                    self.lf_seen[r as usize] = true;
                    self.lf[r as usize] = d & 0x3f;
                }
            }
            if (touched(fa) || touched(la)) && Some(r) == self.rate_pend {
                self.fslf_open = Some((r, false));
            }
        }
        // register groups (Table 8-9): MAC Tx Status 0/1/2, MAC Rx Status 4/5
        let g_tx = [mac::TX_ST0, mac::TX_ST1, mac::TX_ST2];
        if g_tx.iter().any(|&a| touched(a)) && !g_tx.iter().all(|&a| touched(a)) {
            self.event("PIPE-REG-05", "MAC Tx Status 0/1/2 not written as one group".into());
        }
        if touched(mac::G5_FS) != touched(mac::G5_LF) {
            self.event("PIPE-REG-05", "MAC Rx Status 4/5 (LocalG5FS / LF) not written as one group".into());
        }
        // coefficient response: the end of GetLocalPresetCoefficients
        if touched(mac::TX_ST2) {
            if let Some((_, r)) = self.get_open.take() {
                if !(self.fs_seen[r as usize] && self.lf_seen[r as usize]) {
                    self.event("PIPE-REG-03", format!("coefficients returned for a rate {r} preset before LocalFS / LF of that rate were written"));
                }
            }
            self.p2p_close();
        }
        // Link Evaluation Feedback
        if touched(mac::LINK_EVAL0) || touched(mac::LINK_EVAL1) || touched(mac::LINK_EVAL3) {
            if self.eval_open || self.eval_grace > 0 {
                self.eval_open = false;
                self.p2p_close();
            } else {
                self.event("PIPE-REG-10", "Link Evaluation Feedback without an RxEqEval request".into());
            }
        }
        // Margin status
        if touched(mac::RX_MARGIN_ST0) {
            let v = w.iter().rev().find(|x| x.0 == mac::RX_MARGIN_ST0).unwrap().1;
            if v & 3 == 3 {
                self.event("PIPE-REG-15", "Margin Nak and Margin Status set together".into());
            }
            if self.margin_pending == 0 {
                self.event("PIPE-REG-14", "Margin Status / Nak without a write to the margin controls".into());
            } else {
                self.margin_pending -= 1;
            }
            self.p2p_close();
        } else if touched(mac::RX_MARGIN_ST2) {
            // a Clear Error answer ends in Rx Margin Status2 (Table 8-10, "Clear Error")
            self.p2p_close();
        }
    }

    fn p2p_close(&mut self) {
        if !self.p2p_open.is_empty() {
            self.p2p_open.remove(0);
        }
    }

    fn p2p_open(&mut self, what: &'static str) {
        if !self.p2p_open.is_empty() {
            self.event("PIPE-REG-04", format!("{what} written while an earlier posted-to-posted write ({}) has not been answered", self.p2p_open[0].1));
        }
        self.p2p_open.push((self.cycle, what));
    }

    /// A committed group of the MAC (M2P).
    fn mac_commit(&mut self, w: &[(u16, u8)], m: &MacSigs) {
        let touched = |a: u16| w.iter().any(|&(x, _)| x == a);
        let old = self.regs.clone();
        for &(a, d) in w {
            self.regs.insert(a, d);
        }
        let get = |regs: &HashMap<u16, u8>, a: u16| regs.get(&a).copied().unwrap_or(0);
        // register group: PHY Tx Control 2/3/4
        let g = [phy::TX_CTL2, phy::TX_CTL3, phy::TX_CTL4];
        if g.iter().any(|&a| touched(a)) && !g.iter().all(|&a| touched(a)) {
            self.event("PIPE-REG-05", "PHY Tx Control 2/3/4 not written as one group".into());
        }
        // TxDeemph legality
        if g.iter().all(|&a| touched(a)) {
            let r = m.rate;
            if (2..=5).contains(&r) && self.fs_seen[r as usize] && self.lf_seen[r as usize] {
                let c = mbreg::deemph_of(|a| get(&self.regs, a), r);
                let (fs, lf) = (self.fs[r as usize], self.lf[r as usize]);
                if !coef_legal(c, fs, lf) {
                    self.event("PIPE-REG-08", format!("TxDeemph {c:?} breaks rules a to d of 4.2.4.1 for FS {fs} LF {lf}"));
                }
            }
        }
        // GetLocalPresetCoefficients
        if touched(phy::TX_CTL5) && get(&self.regs, phy::TX_CTL5) & phy::GET_LOCAL_PRESET != 0 {
            let idx = get(&self.regs, phy::TX_CTL5) & 0x3f;
            match mbreg::index_preset(idx) {
                Some((r, _)) => {
                    self.p2p_open("GetLocalPresetCoefficients");
                    self.get_open = Some((self.cycle, r));
                }
                None => self.event("PIPE-REG-07", format!("LocalPresetIndex {idx:#04x} is not a defined encoding")),
            }
        }
        // RxEqEval / RxEqInProgress / InvalidRequest
        if touched(phy::RX_CTL3) {
            let (o, n) = (get(&old, phy::RX_CTL3), get(&self.regs, phy::RX_CTL3));
            if o & phy::RXEQ_EVAL == 0 && n & phy::RXEQ_EVAL != 0 {
                if n & phy::RXEQ_INPROGRESS == 0 {
                    self.event("PIPE-REG-09", "RxEqEval set without RxEqInProgress".into());
                }
                self.p2p_open("RxEqEval");
                self.eval_open = true;
                if self.invalid_pending {
                    self.n_second_eval += 1;
                }
                self.invalid_pending = false;
            }
            if o & phy::RXEQ_EVAL != 0 && n & phy::RXEQ_EVAL == 0 && self.eval_open {
                // the MAC aborts a request: an answer may still be on its way (Figures 9-15 / 9-16)
                self.eval_open = false;
                self.eval_grace = 600;
                self.p2p_close();
            }
            if n & phy::RXEQ_INPROGRESS != 0 {
                self.inprogress = true;
            }
            if o & phy::INVALID_REQUEST == 0 && n & phy::INVALID_REQUEST != 0 {
                self.invalid_pending = true;
                self.n_invalid += 1;
            }
            if o & phy::RXEQ_INPROGRESS != 0 && n & phy::RXEQ_INPROGRESS == 0 {
                if self.invalid_pending {
                    self.event("PIPE-REG-16", "RxEqInProgress ends after InvalidRequest without a second RxEqEval".into());
                    self.invalid_pending = false;
                }
                self.inprogress = false;
            }
        }
        // Rx margining controls
        if touched(phy::RX_MARGIN_CTL0) || touched(phy::RX_MARGIN_CTL1) {
            let o = self.margin_ctl;
            let n = (get(&self.regs, phy::RX_MARGIN_CTL0), get(&self.regs, phy::RX_MARGIN_CTL1));
            let (was_on, now_on) = (o.0 & 1 != 0, n.0 & 1 != 0);
            if was_on && now_on {
                if (o.0 ^ n.0) & 2 != 0 {
                    self.event("PIPE-REG-13", "Margin Voltage or Timing changed while margining".into());
                }
                if (o.1 ^ n.1) & 0x80 != 0 {
                    self.event("PIPE-REG-13", "Margin Direction changed while margining".into());
                }
            }
            if touched(phy::RX_MARGIN_CTL0) && was_on != now_on || (was_on && now_on && touched(phy::RX_MARGIN_CTL1) && (o.1 != n.1)) {
                self.p2p_open(if now_on { "Rx Margin Control (start / offset)" } else { "Rx Margin Control (stop)" });
                self.margin_pending += 1;
            } else if was_on && now_on && touched(phy::RX_MARGIN_CTL0) && n.0 & 0x0c != 0 {
                // Clear Error: answered with Rx Margin Status2 only
                self.p2p_open("Rx Margin Control (clear error)");
            }
            self.margin_ctl = n;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mbus::Sender;

    /// A synthetic bus pair: queue transactions on each direction and clock the checker.
    struct Tb {
        c: RegChecker,
        m: MacSigs,
        p: PhySigs,
        tm: Sender,
        tp: Sender,
    }

    fn grp(w: &[(u16, u8)]) -> Vec<Msg> {
        w.iter().enumerate().map(|(i, &(addr, data))| if i + 1 == w.len() { Msg::WriteC { addr, data } } else { Msg::WriteU { addr, data } }).collect()
    }

    impl Tb {
        fn new(pclk: u32) -> Self {
            let mut t = Tb { c: RegChecker::new(RegCfg::new(pclk, 0, true)), m: MacSigs::default(), p: PhySigs { phy_status: true, ..Default::default() }, tm: Sender::default(), tp: Sender::default() };
            t.m.reset_n = true;
            t.tick();
            t
        }
        fn tick(&mut self) {
            self.m.m2p = self.tm.next();
            self.p.p2m = self.tp.next();
            self.c.step(&self.m, &self.p);
        }
        fn run(&mut self, n: usize) {
            for _ in 0..n {
                self.tick();
            }
        }
        fn mac(&mut self, w: &[(u16, u8)]) {
            for m in grp(w) {
                self.tm.send(m);
            }
        }
        fn phy(&mut self, w: &[(u16, u8)]) {
            for m in grp(w) {
                self.tp.send(m);
            }
        }
        fn ack_phy(&mut self) {
            self.tm.send(Msg::WriteAck);
        }
        /// Out of reset: the PHY writes FS / LF at 8 GT/s and the MAC acks, PhyStatus falls.
        fn boot(&mut self) {
            self.m.reset_n = false;
            self.p.phy_status = true;
            self.run(2);
            self.m.reset_n = true;
            self.run(2);
            self.phy(&[(mac::LOCAL_FS, 24), (mac::LOCAL_LF, 8)]);
            self.run(8);
            self.ack_phy();
            self.run(4);
            self.p.phy_status = false;
            self.run(2);
        }
        fn rules(&self) -> Vec<&'static str> {
            self.c.ids()
        }
        /// Both FS / LF known for every rate (a PHY that wrote them out of reset and after rate changes).
        fn fs_all(&mut self) {
            for r in 3..=5u8 {
                let (fa, la) = mbreg::fs_lf_addr(r).unwrap();
                self.phy(&[(fa, 24), (la, 8)]);
                self.run(8);
                self.ack_phy();
                self.run(4);
            }
        }
    }

    fn expect(rule: &str, f: impl FnOnce(&mut Tb)) {
        let mut t = Tb::new(500);
        f(&mut t);
        assert_eq!(t.rules(), vec![REG_RULES[reg_rule_index(rule)].id], "rule {rule}: {:?}", t.c.violations);
    }

    pub const CASES: &[&str] = &[
        "PIPE-REG-01", "PIPE-REG-02", "PIPE-REG-03", "PIPE-REG-04", "PIPE-REG-05", "PIPE-REG-06", "PIPE-REG-07", "PIPE-REG-08", "PIPE-REG-09",
        "PIPE-REG-10", "PIPE-REG-11", "PIPE-REG-12", "PIPE-REG-13", "PIPE-REG-14", "PIPE-REG-15", "PIPE-REG-16",
    ];

    #[test]
    fn every_rule_has_a_named_negative_test() {
        let src = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/src/regrules.rs")).unwrap();
        for r in REG_RULES {
            assert!(!r.cite.is_empty());
            let f = format!("fn negative_{}()", r.id.trim_start_matches("PIPE-").to_lowercase().replace('-', "_"));
            assert!(src.contains(&f), "{}: no test function {f}", r.id);
        }
    }

    #[test]
    fn every_rule_has_a_case() {
        let mut ids: Vec<&str> = REG_RULES.iter().map(|r| r.id).collect();
        ids.sort_unstable();
        let mut cases = CASES.to_vec();
        cases.sort_unstable();
        assert_eq!(ids, cases);
    }

    /// A correct session: FS / LF out of reset, a preset fetch with FS / LF, a TxDeemph write, an evaluation, a margining run.
    #[test]
    fn a_clean_session_raises_nothing() {
        let mut t = Tb::new(500);
        t.boot();
        // GetLocalPresetCoefficients for 8 GT/s P4
        t.mac(&[(phy::TX_CTL5, 0x80 | 4)]);
        t.run(8);
        t.phy(&[(mac::LOCAL_FS, 24), (mac::LOCAL_LF, 8), (mac::TX_ST0, 0), (mac::TX_ST1, 24), (mac::TX_ST2, 0)]);
        t.run(8);
        t.ack_phy();
        t.run(30);
        // TxDeemph at 8 GT/s (m.rate = 2)
        t.m.rate = 2;
        t.run(2);
        t.p.phy_status = true;
        t.tick();
        t.p.phy_status = false;
        t.run(2);
        t.mac(&[(phy::TX_CTL2, 0), (phy::TX_CTL3, 24), (phy::TX_CTL4, 0)]);
        t.run(40);
        // RxEqEval
        t.mac(&[(phy::RX_CTL3, phy::RXEQ_EVAL | phy::RXEQ_INPROGRESS)]);
        t.run(40);
        t.phy(&[(mac::LINK_EVAL0, 0xA0), (mac::LINK_EVAL1, 0)]);
        t.run(30);
        t.ack_phy();
        t.run(6);
        t.mac(&[(phy::RX_CTL3, phy::RXEQ_INPROGRESS)]);
        t.run(20);
        t.mac(&[(phy::RX_CTL3, 0)]);
        t.run(20);
        // margining: start, status, stop, status
        t.mac(&[(phy::RX_MARGIN_CTL1, 5), (phy::RX_MARGIN_CTL0, 0x0d)]);
        t.run(30);
        t.phy(&[(mac::RX_MARGIN_ST1, 0), (mac::RX_MARGIN_ST2, 0), (mac::RX_MARGIN_ST0, 1)]);
        t.run(30);
        t.ack_phy();
        t.run(10);
        t.mac(&[(phy::RX_MARGIN_CTL1, 5), (phy::RX_MARGIN_CTL0, 0)]);
        t.run(30);
        t.phy(&[(mac::RX_MARGIN_ST1, 9), (mac::RX_MARGIN_ST2, 1), (mac::RX_MARGIN_ST0, 1)]);
        t.run(30);
        t.ack_phy();
        t.run(10);
        assert!(t.rules().is_empty(), "{:?}", t.c.violations);
    }

    #[test]
    fn negative_reg_01() {
        expect("PIPE-REG-01", |t| {
            t.m.reset_n = false;
            t.run(2);
            t.m.reset_n = true;
            t.run(3);
            t.p.phy_status = false; // PhyStatus deasserts although LocalFS / LF were never acknowledged
            t.run(3);
        });
    }
    #[test]
    fn negative_reg_02() {
        expect("PIPE-REG-02", |t| {
            t.boot();
            t.m.rate = 3;
            t.run(4);
            t.p.phy_status = true; // the pulse comes before LocalG4FS / LF are written and acknowledged
            t.tick();
            t.p.phy_status = false;
            t.run(3);
        });
    }
    #[test]
    fn negative_reg_03() {
        expect("PIPE-REG-03", |t| {
            t.boot();
            t.mac(&[(phy::TX_CTL5, 0x80 | 11)]); // 16 GT/s P0, LocalG4FS / LF never written
            t.run(8);
            t.phy(&[(mac::TX_ST0, 0), (mac::TX_ST1, 18), (mac::TX_ST2, 6)]);
            t.run(8);
            t.ack_phy();
            t.run(4);
        });
    }
    #[test]
    fn negative_reg_04() {
        expect("PIPE-REG-04", |t| {
            t.boot();
            t.mac(&[(phy::TX_CTL5, 0x80 | 4)]);
            t.run(8);
            t.mac(&[(phy::TX_CTL5, 0x80 | 5)]); // a second GetLocalPresetCoefficients before the response
            t.run(8);
        });
    }
    #[test]
    fn negative_reg_05() {
        expect("PIPE-REG-05", |t| {
            t.boot();
            t.mac(&[(phy::TX_CTL3, 24)]); // one register of PHY Tx Control 2/3/4 on its own
            t.run(8);
        });
    }
    #[test]
    fn negative_reg_06() {
        expect("PIPE-REG-06", |t| {
            t.boot();
            t.mac(&[(phy::TX_CTL5, 0x80 | 4)]);
            t.run(120); // 64 PCLK at 500 MHz are 128 ns; nothing comes back
        });
    }
    #[test]
    fn negative_reg_07() {
        expect("PIPE-REG-07", |t| {
            t.boot();
            t.mac(&[(phy::TX_CTL5, 0x80 | 0b10_0010)]); // 100010b is not an encoding of Table 7-17
            t.run(8);
        });
    }
    #[test]
    fn negative_reg_08() {
        expect("PIPE-REG-08", |t| {
            t.boot();
            t.m.rate = 2;
            t.run(2);
            t.mac(&[(phy::TX_CTL2, 0), (phy::TX_CTL3, 22), (phy::TX_CTL4, 0)]); // the sum is not FS
            t.run(12);
        });
    }
    #[test]
    fn negative_reg_09() {
        expect("PIPE-REG-09", |t| {
            t.boot();
            t.mac(&[(phy::RX_CTL3, phy::RXEQ_EVAL)]);
            t.run(8);
        });
    }
    #[test]
    fn negative_reg_10() {
        expect("PIPE-REG-10", |t| {
            t.boot();
            t.phy(&[(mac::LINK_EVAL0, 0x80), (mac::LINK_EVAL1, 0)]);
            t.run(8);
        });
    }
    #[test]
    fn negative_reg_11() {
        expect("PIPE-REG-11", |t| {
            t.boot();
            t.mac(&[(phy::RX_CTL3, phy::RXEQ_INPROGRESS)]);
            t.run(8);
            t.m.rate = 2; // the rate changes while RxEqInProgress is still set
            t.run(3);
        });
    }
    #[test]
    fn negative_reg_12() {
        expect("PIPE-REG-12", |t| {
            t.boot();
            t.phy(&[(mac::LOCAL_FS, 24), (mac::LOCAL_LF, 8)]);
            t.run(300); // never acknowledged
        });
    }
    #[test]
    fn negative_reg_13() {
        expect("PIPE-REG-13", |t| {
            t.boot();
            t.mac(&[(phy::RX_MARGIN_CTL1, 5), (phy::RX_MARGIN_CTL0, 0x01)]);
            t.run(20);
            t.phy(&[(mac::RX_MARGIN_ST1, 0), (mac::RX_MARGIN_ST2, 0), (mac::RX_MARGIN_ST0, 1)]);
            t.run(20);
            t.ack_phy();
            t.run(6);
            t.mac(&[(phy::RX_MARGIN_CTL0, 0x03)]); // voltage to timing while running
            t.run(8);
        });
    }
    #[test]
    fn negative_reg_14() {
        expect("PIPE-REG-14", |t| {
            t.boot();
            t.phy(&[(mac::RX_MARGIN_ST0, 1)]);
            t.run(8);
            t.ack_phy();
            t.run(4);
        });
    }
    #[test]
    fn negative_reg_15() {
        expect("PIPE-REG-15", |t| {
            t.boot();
            t.mac(&[(phy::RX_MARGIN_CTL1, 5), (phy::RX_MARGIN_CTL0, 0x01)]);
            t.run(20);
            t.phy(&[(mac::RX_MARGIN_ST0, 3)]);
            t.run(8);
            t.ack_phy();
            t.run(4);
        });
    }
    #[test]
    fn negative_reg_16() {
        expect("PIPE-REG-16", |t| {
            t.boot();
            t.mac(&[(phy::RX_CTL3, phy::RXEQ_INPROGRESS | phy::INVALID_REQUEST)]);
            t.run(8);
            t.mac(&[(phy::RX_CTL3, 0)]); // the equalization ends with no second evaluation
            t.run(8);
        });
    }

    #[test]
    fn the_128_ns_bound_follows_the_pclk() {
        assert_eq!(RegCfg::new(500, 0, true).get_bound(), 64);
        assert_eq!(RegCfg::new(1000, 0, true).get_bound(), 128);
        let _ = Tb::fs_all;
    }
}
