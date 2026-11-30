// SPDX-License-Identifier: GPL-3.0-or-later
//! The PHY side of the PIPE message bus flows of Rev 7.1 9.7 .. 9.10 for one lane: LocalFS / LF updates (out of reset and after a rate change),
//! GetLocalPresetCoefficients, TxDeemph, RxEqEval with Link Evaluation Feedback, and Rx margining. A PHY with [`MbEqCfg`] set "requires dynamic
//! preset coefficient updates" (7.1.16): it is an initiator on the bus, and a MAC must acknowledge its writes.

use crate::mbreg::{self, mac, phy};
use crate::mbus::Msg;
use pcievhost::specphy::train::{preset_coef, score, Coef};
use std::collections::{HashMap, VecDeque};

/// The datasheet of a PHY with dynamic preset coefficients and Rx margining over the message bus.
#[derive(Clone, Debug)]
pub struct MbEqCfg {
    /// Coefficients of presets P0..P10 per PIPE `Rate` (index 2..=5 used).
    pub presets: [[Coef; 11]; 6],
    pub fs: [u8; 6],
    pub lf: [u8; 6],
    /// PCLKs from the write_ack of GetLocalPresetCoefficients to the first response write (7.1.16: the response comes within 128 ns).
    pub get_latency: u32,
    /// PCLKs from RxEqEval to the Link Evaluation Feedback.
    pub eval_latency: u32,
    /// PCLKs from a margining request to the status writes.
    pub margin_latency: u32,
    /// Largest voltage margin offset the PHY supports; a larger one in the 7-bit range gets Margin Nak (7.2.1; defined here).
    pub volt_max: u8,
    /// Timing margin offsets from here on produce bit errors (defined here), one every `err_period` PCLK while margining.
    pub err_from: u8,
    pub err_period: u32,
}

impl Default for MbEqCfg {
    fn default() -> Self {
        let mut presets = [[Coef::default(); 11]; 6];
        for r in presets.iter_mut() {
            for (p, c) in r.iter_mut().enumerate() {
                *c = preset_coef(p as u8).unwrap();
            }
        }
        MbEqCfg { presets, fs: [24; 6], lf: [8; 6], get_latency: 16, eval_latency: 48, margin_latency: 12, volt_max: 0x28, err_from: 0x20, err_period: 64 }
    }
}

impl MbEqCfg {
    /// A PHY whose transmitter is not the model's: FS 20, LF 6 and presets whose rows sum to 20 (every row but P10 satisfies the rules a to d of
    /// 4.2.4.1 for FS 20 / LF 6; P10 breaks rule c, and no requester asks for it). A MAC that used the tables of `train.rs` would not get through
    /// the equalization against it, or would transmit coefficients that sum to 24.
    pub fn alt() -> MbEqCfg {
        let alt: [(u8, u8, u8); 11] = [(0, 14, 6), (0, 16, 4), (0, 15, 5), (0, 18, 2), (0, 20, 0), (2, 18, 0), (2, 16, 2), (2, 14, 4), (1, 17, 2), (1, 19, 0), (0, 12, 8)];
        let mut c = MbEqCfg::default();
        for r in 2..6 {
            c.fs[r] = 20;
            c.lf[r] = 6;
            for (p, &(pre, cur, post)) in alt.iter().enumerate() {
                c.presets[r][p] = Coef { pre, pre2: 0, cur, post };
            }
        }
        c
    }
}

/// Faults of a PHY's use of the message bus (each is one rule's violation).
#[derive(Clone, Debug, Default)]
pub struct EqFaults {
    /// Return the coefficients of GetLocalPresetCoefficients without ever writing LocalFS / LF (`PIPE-REG-06`).
    pub no_fs_lf: bool,
    /// Answer GetLocalPresetCoefficients after this many PCLK (`PIPE-REG-07`: the bound is 128 ns).
    pub get_late: Option<u32>,
    /// Deassert PhyStatus (after reset) without waiting for the write_ack of LocalFS / LF (`PIPE-REG-01`).
    pub phystatus_before_ack: bool,
    /// Complete a rate change (PhyStatus pulse) before the write_ack of the new rate's LocalFS / LF (`PIPE-REG-02`).
    pub pulse_before_ack: bool,
    /// Send the Link Evaluation Feedback without RxEqEval (`PIPE-REG-09`).
    pub unsolicited_eval: bool,
    /// Margin Status without a margining request (`PIPE-REG-13`).
    pub unsolicited_margin: bool,
    /// Write the status group of GetLocalPresetCoefficients broken up into separate committed writes (`PIPE-REG-05`).
    pub split_status: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    Get(u8),
    Eval,
    Margin(Mk),
    Unsolicited,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mk {
    Start,
    Stop,
    Offset,
    ClearErr,
    Nak,
}

#[derive(Clone, Debug, Default)]
struct Margin {
    on: bool,
    timing: bool,
    dir: bool,
    off: u8,
    ticks: u32,
    errors: u8,
    sc_sent: u8,
    ec_sent: u8,
}

/// The state of the message bus engine of one lane.
#[derive(Clone, Debug, Default)]
pub struct LaneEq {
    out: VecDeque<Vec<Msg>>,
    inflight: bool,
    timers: Vec<(u32, Act)>,
    /// PhyStatus is held after reset until the write_ack of LocalFS / LF (9.8).
    pub hold_ps: bool,
    /// The PhyStatus pulse of a rate change waits for the write_ack of the new rate's LocalFS / LF (8.29.2).
    pub defer_pulse: bool,
    clear_next: bool,
    margin: Margin,
    /// TxDeemph the PHY applied (cycle, rate, coefficients).
    pub applied: Vec<(u64, u8, Coef)>,
    pub n_get: u32,
    pub n_eval: u32,
    pub n_margin_status: u32,
    pub n_acked: u32,
    /// Voltage / timing margin offset currently applied (when margining).
    pub margin_on: bool,
    pub partner: Option<Coef>,
}

fn group(w: &[(u16, u8)]) -> Vec<Msg> {
    w.iter()
        .enumerate()
        .map(|(i, &(addr, data))| if i + 1 == w.len() { Msg::WriteC { addr, data } } else { Msg::WriteU { addr, data } })
        .collect()
}

impl LaneEq {
    /// Reset# deasserted: LocalFS and LocalLF (8 GT/s) are written before PhyStatus deasserts (9.8, Figure 9-10 (1)).
    pub fn on_reset_release(&mut self, cfg: &MbEqCfg, f: &EqFaults) {
        if f.no_fs_lf {
            return;
        }
        self.out.push_back(group(&[(mac::LOCAL_FS, cfg.fs[2]), (mac::LOCAL_LF, cfg.lf[2])]));
        self.hold_ps = !f.phystatus_before_ack;
    }

    /// A rate change to `rate` completes: the new rate's FS / LF are written before PhyStatus (8.29.2, Figure 9-10 (2)); 8.0 GT/s was written out of reset.
    /// Returns whether the PhyStatus pulse must wait for the write_ack.
    pub fn on_rate_change(&mut self, cfg: &MbEqCfg, f: &EqFaults, rate: u8) -> bool {
        let Some((fa, la)) = mbreg::fs_lf_addr(rate) else { return false };
        if rate < 3 || f.no_fs_lf {
            return false;
        }
        self.out.push_back(group(&[(fa, cfg.fs[rate as usize]), (la, cfg.lf[rate as usize])]));
        if f.pulse_before_ack {
            return false;
        }
        self.defer_pulse = true;
        true
    }

    /// The deferred pulse may go: nothing queued, nothing unacknowledged.
    pub fn quiet(&self) -> bool {
        self.out.is_empty() && !self.inflight
    }

    pub fn on_ack(&mut self) {
        if self.inflight {
            self.n_acked += 1;
        }
        self.inflight = false;
        if self.hold_ps && self.out.is_empty() {
            self.hold_ps = false;
        }
    }

    /// The MAC committed `w` (all writes of one group, in order) into the PHY register file `regs`.
    pub fn on_commit(&mut self, cfg: &MbEqCfg, f: &EqFaults, cycle: u64, rate: u8, w: &[(u16, u8)], regs: &mut HashMap<u16, u8>, partner: Option<Coef>) {
        self.partner = partner;
        let prev = |regs: &HashMap<u16, u8>, a: u16| regs.get(&a).copied().unwrap_or(0);
        let before: HashMap<u16, u8> = w.iter().map(|&(a, _)| (a, prev(regs, a))).collect();
        for &(a, d) in w {
            regs.insert(a, d);
        }
        let touched = |a: u16| w.iter().any(|&(x, _)| x == a);
        let get = |a: u16| regs.get(&a).copied().unwrap_or(0);
        self.clear_next = true;
        // TxDeemph (Tx Control2 / 3 / 4, and 9 at 64 GT/s)
        if touched(phy::TX_CTL2) || touched(phy::TX_CTL3) || touched(phy::TX_CTL4) || touched(phy::TX_CTL9) {
            self.applied.push((cycle, rate, mbreg::deemph_of(get, rate)));
        }
        // GetLocalPresetCoefficients
        if touched(phy::TX_CTL5) && get(phy::TX_CTL5) & phy::GET_LOCAL_PRESET != 0 {
            let lat = f.get_late.unwrap_or(cfg.get_latency);
            self.timers.push((lat, Act::Get(get(phy::TX_CTL5) & 0x3f)));
        }
        // RxEqEval
        if touched(phy::RX_CTL3) {
            let (o, n) = (before[&phy::RX_CTL3] & phy::RXEQ_EVAL != 0, get(phy::RX_CTL3) & phy::RXEQ_EVAL != 0);
            if !o && n {
                self.timers.push((cfg.eval_latency, Act::Eval));
            }
            if o && !n {
                // aborted by the MAC (Figures 9-15 / 9-16): no feedback is written for a request that is withdrawn
                self.timers.retain(|t| t.1 != Act::Eval);
            }
        }
        // Rx margining (Table 8-10)
        if touched(phy::RX_MARGIN_CTL0) || touched(phy::RX_MARGIN_CTL1) {
            let c0 = get(phy::RX_MARGIN_CTL0);
            let c1 = get(phy::RX_MARGIN_CTL1);
            let start = c0 & 1 != 0;
            // Start Margin as the MAC had it before this write
            let was = before.get(&phy::RX_MARGIN_CTL0).copied().unwrap_or(c0) & 1 != 0;
            let m = &mut self.margin;
            m.timing = c0 & 2 != 0;
            m.dir = c1 & 0x80 != 0;
            m.off = c1 & 0x7f;
            let bad = !m.timing && m.off > cfg.volt_max;
            let clear = c0 & 0x0c != 0;
            let kind = if start && !was {
                if bad { Mk::Nak } else { Mk::Start }
            } else if !start && was {
                Mk::Stop
            } else if start && touched(phy::RX_MARGIN_CTL1) {
                if bad { Mk::Nak } else { Mk::Offset }
            } else if start && clear {
                Mk::ClearErr
            } else {
                return;
            };
            if clear || matches!(kind, Mk::Start) {
                m.errors = 0;
                m.ticks = 0;
                m.sc_sent = 0;
                m.ec_sent = 0;
            }
            if matches!(kind, Mk::Start | Mk::Offset) {
                m.on = true;
            }
            if matches!(kind, Mk::Nak) {
                m.on = false;
            }
            self.timers.push((cfg.margin_latency, Act::Margin(kind)));
        }
        self.margin_on = self.margin.on;
    }

    fn sample_count(m: &Margin) -> u8 {
        // 3 x log2(number of bits margined): the model margins one bit per 16 PCLK (defined here), saturating at 7Fh
        let n = (m.ticks / 16).max(1);
        (3 * (31 - n.leading_zeros())).min(0x7f) as u8
    }

    /// One PCLK of the engine. `send` receives the groups to put on the bus when it may (the caller checks the bus is free).
    pub fn tick(&mut self, cfg: &MbEqCfg, f: &EqFaults, rate: u8, regs: &mut HashMap<u16, u8>, partner: Option<Coef>, bus_free: bool) -> Option<Vec<Msg>> {
        if self.clear_next {
            // 1-cycle fields (7.1.1, 7.1.16) read back as zero from the next cycle
            self.clear_next = false;
            if let Some(v) = regs.get_mut(&phy::TX_CTL5) {
                *v &= !phy::GET_LOCAL_PRESET;
            }
            if let Some(v) = regs.get_mut(&phy::RX_MARGIN_CTL0) {
                *v &= !0x0c;
            }
        }
        // margining runs: the error / sample counters update, collapsed into one write when they change
        if self.margin.on {
            self.margin.ticks += 1;
            if self.margin.timing && self.margin.off >= cfg.err_from && self.margin.ticks % cfg.err_period == 0 && self.margin.errors < 0x3f {
                self.margin.errors += 1;
            }
            let sc = Self::sample_count(&self.margin);
            let ec = self.margin.errors;
            if (sc != self.margin.sc_sent || ec != self.margin.ec_sent) && !self.timers.iter().any(|t| matches!(t.1, Act::Margin(_))) && self.out.len() < 2 {
                self.margin.sc_sent = sc;
                self.margin.ec_sent = ec;
                self.out.push_back(group(&[(mac::RX_MARGIN_ST1, sc), (mac::RX_MARGIN_ST2, ec)]));
            }
        }
        let mut due = Vec::new();
        for t in self.timers.iter_mut() {
            t.0 = t.0.saturating_sub(1);
        }
        self.timers.retain(|t| {
            if t.0 == 0 {
                due.push(t.1);
                false
            } else {
                true
            }
        });
        for a in due {
            match a {
                Act::Get(idx) => {
                    self.n_get += 1;
                    // (a Rate 6 / 128 GT/s preset is a defined encoding that this PHY has no table for: no answer)
                    if let Some((r, p)) = mbreg::index_preset(idx).filter(|&(r, _)| r <= 5) {
                        let c = cfg.presets[r as usize][p as usize];
                        let st = mbreg::status_writes(r, c);
                        let (fa, la) = mbreg::fs_lf_addr(r).unwrap();
                        let fl = [(fa, cfg.fs[r as usize]), (la, cfg.lf[r as usize])];
                        let _ = rate;
                        if f.split_status {
                            for s in &st {
                                self.out.push_back(vec![Msg::WriteC { addr: s.0, data: s.1 }]);
                            }
                        } else if st.len() + 2 <= 5 {
                            // Figure 9-11: LocalFS, LocalLF and the coefficients in one burst
                            let mut v = if f.no_fs_lf { vec![] } else { fl.to_vec() };
                            v.extend(st);
                            self.out.push_back(group(&v));
                        } else {
                            // 64 GT/s: Tx Status7 makes six writes, more than the minimum write buffer: FS / LF first, then the coefficients
                            if !f.no_fs_lf {
                                self.out.push_back(group(&fl));
                            }
                            self.out.push_back(group(&st));
                        }
                    }
                }
                Act::Eval => {
                    self.n_eval += 1;
                    let c = partner.unwrap_or_default();
                    let fom = mbreg::fom_of(score(c));
                    if rate >= 5 {
                        let (d2, d3) = mbreg::direction_change64(c);
                        self.out.push_back(group(&[(mac::LINK_EVAL0, fom), (mac::LINK_EVAL2, d2), (mac::LINK_EVAL3, d3)]));
                    } else {
                        self.out.push_back(group(&[(mac::LINK_EVAL0, fom), (mac::LINK_EVAL1, mbreg::direction_change(c))]));
                    }
                }
                Act::Unsolicited => {
                    self.out.push_back(group(&[(mac::LINK_EVAL0, 0x80), (mac::LINK_EVAL1, 0)]));
                }
                Act::Margin(k) => {
                    self.n_margin_status += 1;
                    let m = &self.margin;
                    let (sc, ec) = (Self::sample_count(m), m.errors);
                    let g = match k {
                        Mk::Start | Mk::Offset => group(&[(mac::RX_MARGIN_ST1, if m.ticks == 0 { 0 } else { sc }), (mac::RX_MARGIN_ST2, ec), (mac::RX_MARGIN_ST0, 1)]),
                        Mk::Nak => group(&[(mac::RX_MARGIN_ST1, 0), (mac::RX_MARGIN_ST2, 0), (mac::RX_MARGIN_ST0, 2)]),
                        Mk::Stop => {
                            self.margin.on = false;
                            group(&[(mac::RX_MARGIN_ST1, sc), (mac::RX_MARGIN_ST2, ec), (mac::RX_MARGIN_ST0, 1)])
                        }
                        Mk::ClearErr => group(&[(mac::RX_MARGIN_ST1, sc), (mac::RX_MARGIN_ST2, 0)]),
                    };
                    self.margin_on = self.margin.on;
                    self.out.push_back(g);
                }
            }
        }
        if bus_free && !self.inflight {
            if let Some(g) = self.out.pop_front() {
                self.inflight = true;
                return Some(g);
            }
        }
        None
    }

    /// Fault hook: inject an unsolicited write of Link Evaluation Feedback / Margin Status (`PIPE-REG-09` / `-13`).
    pub fn inject(&mut self, f: &EqFaults, cycle: u64) {
        if f.unsolicited_eval && cycle == 40_000 {
            self.timers.push((1, Act::Unsolicited));
        }
        if f.unsolicited_margin && cycle == 40_000 {
            self.timers.push((1, Act::Margin(Mk::Nak)));
        }
    }
}
