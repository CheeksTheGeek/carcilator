// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The PIPE 7.1 mode checker: one lane, one call per PCLK ([`Checker::cycle`]) with the MAC's and the PHY's pins at a timestamp in picoseconds. It judges the MAC under test
//! ([`Side::Mac`] rules) and the PHY ([`Side::Phy`] rules) against the rules of [`crate::rules`]. Every time limit is compared on the supplied timestamps, so a test (or a model)
//! is exact to the picosecond; cycle limits count the calls.
//!
//! Timing convention (the same as `docs/design/pcie-pipe.md`): all signals are registered at PCLK; at the call for edge k the MAC's pins are what it registered at k and the PHY's
//! what it registered at k; a MAC that reacts to a PhyStatus pulse in the cycle after it was visible is legal.

use crate::mbus::{Decoder, Txn};
use crate::mode::{Arch, Mode};
use crate::pins::{reg, Env, MacPins, PhyPins};
use crate::rules::Rule;
use crate::tables::{self, RateEnc};
use crate::time::Ps;
use periph::Violation;
use std::collections::HashMap;

/// Configuration of the PHY under check: what the specification leaves to the datasheet ("defined here") and the static choices the MAC makes.
#[derive(Clone, Debug)]
pub struct Cfg {
    pub mode: Mode,
    pub arch: Arch,
    /// Highest PCIe generation the MAC is capable of (1..=7); decides whether original PIPE is allowed (not at 6.0 and above) and whether PCLK as PHY output is (not at 5.0 and above).
    pub pcie_gen: u8,
    /// PCLK is a PHY input (the PclkChangeOk / PclkChangeAck handshake applies).
    pub pclk_input: bool,
    /// The MAC and the PHY implement the optional deep power management handshake (DeepPMReq#, DeepPMAck#); a lane without the pins has no DPM rules.
    pub deep_pm: bool,
    /// The PHY requires the handshake for every rate change (PHY datasheet parameter), not only for PCLK Rate changes (Table 8-3).
    pub handshake_always: bool,
    /// PowerDown values the PHY implements (PHY-specific states included).
    pub n_power_states: u8,
    /// PowerDown values without PCLK (bit n = PowerDown n): PCIe P2, USB P3, SATA states the PHY defines.
    pub pclk_off_states: u16,
    /// The PHY supports a rate change and a power change at the same edge.
    pub simul_rate_power: bool,
    /// MinTimeBeforeLFPS / MaxTimeBeforeLFPS / MinTimeEIAfterLFPS (PHY datasheet, section 8.10): defined here.
    pub min_before_lfps: Ps,
    pub max_before_lfps: Ps,
    pub min_ei_after_lfps: Ps,
    /// RxElecIdle reflect latency of LFPS (USB 120 ns, section 8.3.2 Figure 8-11; defined here for USB4).
    pub lfps_reflect_max: Ps,
    /// PhyStatus answer bound for any request (defined here; the specification leaves it to the datasheet).
    pub phy_wait_max: Ps,
    /// DeepPMAck# answer bound ("immediately", section 8.3.6.1: defined here).
    pub deep_pm_ack_max: Ps,
    /// NELB status response and lane-ready response bounds (defined here; section 8.34.1 gives 10 us for an equalization response).
    pub nelb_status_max: Ps,
    pub lane_ready_max: Ps,
    /// PowerDown values in which the NELB handshake may run (Tx and Rx off, PCLK on).
    pub nelb_power_states: u16,
    /// Maximum PCLK frequency (0: not checked) and longest PCLK stop outside a PCLK-less power state (0: not checked).
    pub max_pclk_hz: u64,
    pub pclk_stop_max: Ps,
    /// Tolerance of the OOB burst length on the line against the PIPE request (SATA, section 8.25).
    pub tx_oob_tolerance: Ps,
    /// Total latency budgets, entry plus exit, per PowerDown value (USB4 Table 8-1, DisplayPort Table 8-2); 0 = none.
    pub total_budget: [Ps; 16],
    /// SATA exit latency to POWER_STATE_0 per PowerDown value (Table 6-5 sheet 5; the mapping of the four classes to states is defined here); 0 = none.
    pub sata_exit: [Ps; 16],
}

impl Cfg {
    pub fn new(mode: Mode, arch: Arch) -> Self {
        use crate::time::{ms, ns, us};
        let mut total = [0; 16];
        let mut sata = [0; 16];
        let (n, off) = match mode {
            Mode::Pcie => (4, 1 << 3),
            Mode::Usb => (4, 1 << 3),
            Mode::Sata => {
                // defined here: 1 = PCLK on, common mode off; 2 = on / on; 3 = off / on; 4 = off / off
                sata[1] = us(300);
                sata[2] = us(10);
                sata[3] = us(10);
                sata[4] = ms(10);
                (5, (1 << 3) | (1 << 4))
            }
            Mode::Usb4 => {
                total[1] = us(10);
                total[2] = us(25);
                total[3] = ms(1);
                total[4] = us(100);
                total[5] = us(10);
                (6, 0)
            }
            Mode::Dp => {
                total[1] = us(10);
                total[2] = us(25);
                total[3] = ms(1);
                total[4] = us(150);
                (5, 0)
            }
        };
        Cfg {
            mode,
            arch,
            pcie_gen: 4,
            pclk_input: true,
            deep_pm: true,
            handshake_always: false,
            n_power_states: n,
            pclk_off_states: off,
            simul_rate_power: false,
            min_before_lfps: ns(200),
            max_before_lfps: us(2),
            min_ei_after_lfps: ns(200),
            lfps_reflect_max: ns(120),
            phy_wait_max: ms(20),
            deep_pm_ack_max: us(1),
            nelb_status_max: us(10),
            lane_ready_max: us(10),
            nelb_power_states: match mode {
                Mode::Pcie => 1 << 2,
                Mode::Usb | Mode::Usb4 => (1 << 1) | (1 << 2),
                Mode::Sata | Mode::Dp => 1 << 1,
            },
            max_pclk_hz: 0,
            pclk_stop_max: 0,
            tx_oob_tolerance: 0,
            total_budget: total,
            sata_exit: sata,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Power,
    Rate,
    Detect,
}

#[derive(Clone, Copy, Debug)]
struct Req {
    kind: Kind,
    t0: Ps,
    from_pd: u8,
    to_pd: u8,
    status_seen: bool,
    status_t: Ps,
    bad_start: bool,
    /// For a rate request: PCLK Rate changed, handshake observed.
    pclk_changed: bool,
    ok_seen: bool,
    ack_seen: bool,
}

/// Registers the MAC wrote into the PHY (committed) and the PHY wrote into the MAC.
#[derive(Default)]
struct Regs {
    m2p: HashMap<u16, u8>,
    p2m: HashMap<u16, u8>,
}

/// Violation records kept (the set of rules reported is kept without limit).
pub const MAX_VIOLATIONS: usize = 10_000;

pub struct Checker {
    pub cfg: Cfg,
    pub v: Vec<Violation<Rule>>,
    seen: Vec<Rule>,
    n: u64,
    pm: Option<MacPins>,
    pp: Option<PhyPins>,
    last_flag: Option<(Rule, u64)>,
    // reset
    in_reset: bool,
    reset_status_high: bool,
    reset_done: bool,
    // requests
    req: Option<Req>,
    pd: u8,
    status_run: u32,
    detect_done: bool,
    off_entry_status: Option<u64>,
    status_ctx: Option<(Kind, bool)>,
    /// PhyStatus pulses / PclkChangeOk assertions the PHY owes for requests the MAC made illegally (a flagged operation is still answered: not a second violation).
    owed_status: u32,
    owed_ok: u32,
    owed_reset_op: bool,
    reset_ref: (u8, bool, bool, u8),
    ack_after_ok_low: u32,
    rate_status_cycle: Option<u64>,
    entry_ps: [Ps; 16],
    // restore window
    restore_cycles: Option<u32>,
    restore_pm: Option<MacPins>,
    restore_pp: Option<PhyPins>,
    // LFPS (USB4, DP)
    lfps_t1: Option<Ps>,
    lfps_active: bool,
    lfps_t3: Option<Ps>,
    mac_lfps_changed: Option<Ps>,
    rx_lfps_start: Option<Ps>,
    rx_lfps_end: Option<Ps>,
    // SATA OOB
    idle_pin_rise: Option<Ps>,
    idle_line_rise: Option<Ps>,
    idle_pin_len: Option<Ps>,
    idle_line_len: Option<Ps>,
    oob_pipe_rise: Option<Ps>,
    oob_line_rise: Option<Ps>,
    oob_pipe_len: Option<Ps>,
    oob_line_len: Option<Ps>,
    // deep power management
    dpm_req_t: Option<Ps>,
    // MacCLK
    mclk_hz: u64,
    // message bus
    dec_m2p: Decoder,
    dec_p2m: Decoder,
    unc_m2p: Vec<(u16, u8)>,
    unc_p2m: Vec<(u16, u8)>,
    awaiting_ack_m2p: bool,
    awaiting_ack_p2m: bool,
    regs: Regs,
    // NELB, lanes
    nelb_on: bool,
    nelb_ctl_t: Option<Ps>,
    nelb_ctl_en: bool,
    nelb_pend_prev: bool,
    lane_en_t: [Option<Ps>; 2],
    rx_en: bool,
    tx_en: bool,
    rx_ready: bool,
    tx_ready: bool,
    // pclk
    pclk_stop_t: Option<Ps>,
    // dv
    dv_blk_tx: u32,
    dv_blk_rx: u32,
    dv_tx_wait_start: bool,
    // rx clk
    rxclk_flagged: bool,
    prev_t: Ps,
    last_line: (bool, bool),
}

fn used_eidle_bits(cfg_mode: Mode, width_bits: u16, rate_enc: u8) -> u8 {
    if cfg_mode != Mode::Pcie {
        return 1;
    }
    let symbols = (width_bits / 10).max(1) as u32;
    let per = if rate_enc >= 5 { 4 } else { 2 };
    (symbols.div_ceil(per)).clamp(1, 4) as u8
}

impl Checker {
    pub fn new(cfg: Cfg) -> Self {
        Checker {
            cfg,
            v: Vec::new(),
            seen: Vec::new(),
            n: 0,
            pm: None,
            pp: None,
            last_flag: None,
            in_reset: true,
            reset_status_high: false,
            reset_done: false,
            req: None,
            pd: 0,
            status_run: 0,
            detect_done: false,
            off_entry_status: None,
            status_ctx: None,
            owed_status: 0,
            owed_ok: 0,
            owed_reset_op: false,
            reset_ref: (0, true, false, 0),
            ack_after_ok_low: 0,
            rate_status_cycle: None,
            entry_ps: [0; 16],
            restore_cycles: None,
            restore_pm: None,
            restore_pp: None,
            lfps_t1: None,
            lfps_active: false,
            lfps_t3: None,
            mac_lfps_changed: None,
            rx_lfps_start: None,
            rx_lfps_end: None,
            idle_pin_rise: None,
            idle_line_rise: None,
            idle_pin_len: None,
            idle_line_len: None,
            oob_pipe_rise: None,
            oob_line_rise: None,
            oob_pipe_len: None,
            oob_line_len: None,
            dpm_req_t: None,
            mclk_hz: 0,
            dec_m2p: Decoder::new(),
            dec_p2m: Decoder::new(),
            unc_m2p: vec![],
            unc_p2m: vec![],
            awaiting_ack_m2p: false,
            awaiting_ack_p2m: false,
            regs: Regs::default(),
            nelb_on: false,
            nelb_ctl_t: None,
            nelb_ctl_en: false,
            nelb_pend_prev: false,
            lane_en_t: [None, None],
            rx_en: true,
            tx_en: true,
            rx_ready: true,
            tx_ready: true,
            pclk_stop_t: None,
            dv_blk_tx: 0,
            dv_blk_rx: 0,
            dv_tx_wait_start: false,
            rxclk_flagged: false,
            prev_t: 0,
            last_line: (true, false),
        }
    }

    /// The sorted, de-duplicated rule IDs reported so far.
    pub fn rule_set(&self) -> Vec<&'static str> {
        let mut s: Vec<&'static str> = self.seen.iter().map(|r| r.id()).collect();
        s.sort_unstable();
        s.dedup();
        s
    }

    fn flag(&mut self, r: Rule, t: Ps, msg: String) {
        if self.last_flag == Some((r, self.n.wrapping_sub(1))) {
            self.last_flag = Some((r, self.n));
            return;
        }
        self.last_flag = Some((r, self.n));
        if !self.seen.contains(&r) {
            self.seen.push(r);
        }
        // a long run with a persistent violation must not grow without bound: the first MAX_VIOLATIONS records are kept, `seen` keeps every rule
        if self.v.len() < MAX_VIOLATIONS {
            self.v.push(Violation { rule: r, t, msg });
        }
    }

    fn bypass(&self) -> bool {
        self.regs.m2p.get(&reg::PHY_COMMON_CONTROL0).map(|v| v & 1 != 0).unwrap_or(false)
    }

    fn ten_bit(&self, serdes_arch: bool) -> bool {
        serdes_arch || self.bypass()
    }

    fn pclk_off(&self, pd: u8) -> bool {
        pd < 16 && self.cfg.pclk_off_states & (1 << pd) != 0
    }

    // ------------------------------------------------------------------ configuration (CFG-*)
    fn check_static_cfg(&mut self, t: Ps, m: &MacPins, e: &Env) {
        let mode = self.cfg.mode;
        if (mode.serdes_only() || (mode == Mode::Pcie && self.cfg.pcie_gen >= 6)) && !m.serdes_arch {
            self.flag(Rule::CfgSerdesRequired, t, format!("SerDesArch = 0 in {mode:?} mode"));
        }
        if !self.cfg.pclk_input && (matches!(mode, Mode::Usb4 | Mode::Dp) || (mode == Mode::Pcie && self.cfg.pcie_gen >= 5)) {
            self.flag(Rule::CfgPclkOutput, t, format!("PCLK as PHY output in {mode:?} mode (PCIe generation {})", self.cfg.pcie_gen));
        }
        self.check_rate_width(t, m, e, true, true, true);
    }

    /// CFG-03..06 for the encodings in `m`; `rate`, `width`, `pclk` select which of the pins changed.
    /// CFG-03..06; returns whether Rate, Width and PCLK Rate are all defined encodings (a PHY ignores a reserved one and owes no PhyStatus).
    fn check_rate_width(&mut self, t: Ps, m: &MacPins, e: &Env, rate: bool, width: bool, pclk: bool) -> bool {
        let mode = self.cfg.mode;
        let mut ok = true;
        let rate_kbps = match tables::rate_enc(mode, m.rate) {
            RateEnc::Rate(r) => Some(r),
            RateEnc::Override => None,
            RateEnc::Reserved => {
                if rate {
                    self.flag(Rule::CfgRate, t, format!("Rate {} is not an encoding of {mode:?} mode", m.rate));
                }
                ok = false;
                None
            }
        };
        let ten = self.ten_bit(m.serdes_arch);
        let w = tables::width_bits(mode, ten, m.width);
        if w.is_none() {
            if width {
                self.flag(Rule::CfgWidth, t, format!("Width {} is not an encoding of {mode:?} mode ({} architecture)", m.width, if ten { "10-bit" } else { "original" }));
            }
            ok = false;
        }
        if m.serdes_arch && width {
            if tables::width_bits(mode, true, m.rx_width).is_none() {
                self.flag(Rule::CfgWidth, t, format!("RxWidth {} is not an encoding of {mode:?} mode", m.rx_width));
                ok = false;
            }
        }
        let pclk_hz = if mode == Mode::Usb4 {
            Some(e.pclk_hz)
        } else {
            let p = tables::pclk_hz(mode, m.pclk_rate);
            if p.is_none() {
                if pclk {
                    self.flag(Rule::CfgPclkRate, t, format!("PCLK Rate {} is not an encoding of {mode:?} mode", m.pclk_rate));
                }
                ok = false;
            }
            p
        };
        if ok {
            if let (Some(r), Some(w), Some(p)) = (rate_kbps, w, pclk_hz) {
                let arch = if ten && m.serdes_arch { Arch::SerDes } else { Arch::Original };
                let ten_orig = ten && !m.serdes_arch;
                let carries = if ten_orig {
                    // EncodeDecodeBypass in the original architecture: 10 / 20 / 40-bit words of line bits
                    tables::capacity_milli(mode, true, r, p, w) >= 1000
                } else {
                    tables::bandwidth_ok(mode, arch, r, p, w)
                };
                if !carries && (rate || width || pclk) {
                    self.flag(Rule::CfgBandwidth, t, format!("Rate {r} kbps, {w} bits at {p} Hz do not carry the serial bandwidth"));
                }
            }
        }
        ok
    }

    // ------------------------------------------------------------------ the call
    /// One PCLK. `t` is the time of the PCLK edge in picoseconds.
    pub fn cycle(&mut self, t: Ps, m: &MacPins, p: &PhyPins, e: &Env) {
        self.n += 1;
        let first = self.pm.is_none();
        let pm = self.pm.unwrap_or(*m);
        let pp = self.pp.unwrap_or(*p);
        // ---- message bus (both directions, also in reset: the bus is idle then)
        self.message_bus(t, m, p, &pm);
        // ---- PCLK / synchronous timing (always)
        self.pclk_rules(t, e, m);
        // ---- MacCLK lane (own reset)
        self.mac_clk(t, m, p, e, &pm, &pp);
        // ---- reset
        if !m.reset_n {
            self.reset_cycle(t, m, p, &pm);
            self.prev_t = t;
            self.pm = Some(*m);
            self.pp = Some(*p);
            return;
        }
        if first || !pm.reset_n {
            self.reset_release(t, m, p, e);
        } else if m.phy_mode != pm.phy_mode || m.serdes_arch != pm.serdes_arch || m.dp_tx_rx != pm.dp_tx_rx {
            self.flag(Rule::CfgModeStatic, t, "PHY mode / SerDesArch / DP_mode_Tx_Rx changed with Reset# deasserted".into());
        }
        if !self.reset_done {
            self.reset_wait(t, m, p, e, &pm);
            self.restore_window(t, m, p, &pm, &pp);
            self.prev_t = t;
            self.pm = Some(*m);
            self.pp = Some(*p);
            return;
        }
        self.restore_window(t, m, p, &pm, &pp);
        // ---- operational rules
        self.operations(t, m, p, e, &pm, &pp);
        self.status_pulse(t, m, p, e, &pm, &pp);
        self.lfps_oob(t, m, p, e, &pm, &pp);
        self.serdes_rules(t, m, p, e, &pm, &pp);
        self.deep_pm(t, m, p, &pm, &pp);
        self.nelb_and_lanes(t, m, p, &pm);
        self.data_valid(t, m, p, &pm);
        self.nelb_pend_prev = self.nelb_ctl_t.is_some();
        self.prev_t = t;
        self.pm = Some(*m);
        self.pp = Some(*p);
    }

    fn reset_cycle(&mut self, t: Ps, m: &MacPins, p: &PhyPins, pm: &MacPins) {
        let mode = self.cfg.mode;
        self.in_reset = true;
        self.reset_done = false;
        self.reset_status_high = p.phy_status;
        self.req = None;
        self.detect_done = false;
        self.nelb_on = false;
        self.nelb_ctl_t = None;
        self.lfps_active = false;
        self.lfps_t1 = None;
        self.dv_blk_tx = 0;
        self.dv_blk_rx = 0;
        self.regs = Regs::default();
        self.unc_m2p.clear();
        self.unc_p2m.clear();
        self.awaiting_ack_m2p = false;
        self.awaiting_ack_p2m = false;
        self.rx_en = true;
        self.tx_en = true;
        self.rx_ready = true;
        self.tx_ready = true;
        self.pd = m.power_down;
        // the PHY holds the reset power state whatever the pins say (PCIe P1, USB P2, section 8.2): a different PowerDown at the release is already a request
        let ref_pd = if matches!(mode, Mode::Pcie | Mode::Usb) { 2 } else { m.power_down };
        self.reset_ref = (ref_pd, m.tx_elec_idle & 1 != 0, m.tx_detect_rx, m.rate);
        self.owed_reset_op = false;
        self.owed_status = 0;
        self.owed_ok = 0;
        let idle = m.tx_elec_idle & 1 != 0;
        let pd_ok = match mode {
            Mode::Pcie => m.power_down == 2,
            Mode::Usb => m.power_down == 2,
            _ => true,
        };
        if !idle || m.tx_detect_rx || !pd_ok {
            self.flag(Rule::RstIdle, t, format!("in reset: TxElecIdle {:#x} TxDetectRx {} PowerDown {}", m.tx_elec_idle, m.tx_detect_rx, m.power_down));
        }
        let _ = pm;
    }

    fn reset_release(&mut self, t: Ps, m: &MacPins, p: &PhyPins, e: &Env) {
        self.in_reset = false;
        self.reset_done = false;
        self.reset_status_high = p.phy_status;
        self.pd = m.power_down;
        self.check_static_cfg(t, m, e);
        if self.cfg.deep_pm && m.deep_pm_req_n {
            self.flag(Rule::DpmRequest, t, "DeepPMReq# is 1 (exit) out of reset; its default must be 0".into());
        }
    }

    fn reset_wait(&mut self, t: Ps, m: &MacPins, p: &PhyPins, e: &Env, _pm: &MacPins) {
        if p.phy_status {
            self.reset_status_high = true;
        }
        // operation before the PhyStatus of the Reset# deassertion: anything that differs from what the MAC drove during reset (the PHY still answers a request)
        let now = (m.power_down, m.tx_elec_idle & 1 != 0, m.tx_detect_rx, m.rate);
        if now != self.reset_ref {
            self.flag(Rule::RstOperate, t, "operation before the PhyStatus of the Reset# deassertion".into());
            let request = m.power_down != self.reset_ref.0 || m.rate != self.reset_ref.3 || (m.tx_detect_rx && !self.reset_ref.2);
            if request && !self.owed_reset_op {
                self.owed_reset_op = true;
                self.owed_status += 1;
            }
        }
        if self.reset_status_high && !p.phy_status {
            if e.pclk_hz == 0 {
                self.flag(Rule::RstPclkStable, t, "PhyStatus deasserted after reset while PCLK is not running".into());
            }
            self.reset_done = true;
        }
    }

    fn restore_window(&mut self, t: Ps, m: &MacPins, p: &PhyPins, pm: &MacPins, pp: &PhyPins) {
        if !pm.restore_n || !m.restore_n {
            self.restore_cycles = None;
            if !m.restore_n {
                return;
            }
        }
        if m.restore_n && !pm.restore_n {
            self.restore_cycles = Some(0);
            self.restore_pm = Some(*m);
            self.restore_pp = Some(*p);
            return;
        }
        if let Some(c) = self.restore_cycles {
            if c < 31 {
                // PCLK-synchronous inputs / outputs must not toggle for 32 PCLK cycles after the window
                let (a, b) = (self.restore_pm.unwrap_or(*m), self.restore_pp.unwrap_or(*p));
                let mut mm = *m;
                let mut aa = a;
                mm.restore_n = true;
                aa.restore_n = true;
                if mm != aa {
                    self.flag(Rule::RstRestoreMac, t, format!("MAC input toggled {c} cycles after Restore# deasserted"));
                    self.restore_cycles = None;
                    return;
                }
                if *p != b {
                    self.flag(Rule::RstRestorePhy, t, format!("PHY output toggled {c} cycles after Restore# deasserted"));
                    self.restore_cycles = None;
                    return;
                }
                self.restore_cycles = Some(c + 1);
            } else {
                self.restore_cycles = None;
            }
        }
        let _ = pp;
    }

    // ------------------------------------------------------------------ PCLK
    fn pclk_rules(&mut self, t: Ps, e: &Env, m: &MacPins) {
        if self.cfg.max_pclk_hz != 0 && e.pclk_hz > self.cfg.max_pclk_hz {
            self.flag(Rule::ClkMax, t, format!("PCLK {} Hz above the PHY maximum {} Hz", e.pclk_hz, self.cfg.max_pclk_hz));
        }
        if e.pclk_hz == 0 {
            if self.pclk_stop_t.is_none() {
                self.pclk_stop_t = Some(t);
            }
        } else if let Some(s) = self.pclk_stop_t.take() {
            let off_state = self.pclk_off(self.pd) || self.pclk_off(m.power_down) || !self.reset_done;
            if self.cfg.pclk_stop_max != 0 && !off_state && t - s > self.cfg.pclk_stop_max {
                self.flag(Rule::ClkStop, t, format!("PCLK stopped for {} ps", t - s));
            }
        }
        if e.pclk_hz != 0 {
            // outputs valid within 25% of the cycle, inputs from 75% of the cycle: exact: out * 4 <= period, in * 4 <= 3 * period
            let hz = e.pclk_hz as u128;
            if (e.out_change_ps as u128) * 4 * hz > 1_000_000_000_000u128 {
                self.flag(Rule::SyncOut, t, format!("PHY output changed {} ps after the PCLK edge (more than 25% of the cycle)", e.out_change_ps));
            }
            if (e.in_change_ps as u128) * 4 * hz > 3 * 1_000_000_000_000u128 {
                self.flag(Rule::SyncIn, t, format!("MAC input changed {} ps after the PCLK edge (later than 75% of the cycle)", e.in_change_ps));
            }
        }
    }

    // ------------------------------------------------------------------ MacCLK lane
    fn mac_clk(&mut self, t: Ps, m: &MacPins, p: &PhyPins, e: &Env, pm: &MacPins, pp: &PhyPins) {
        if !m.mac_clk_reset_n {
            self.mclk_hz = 0;
            return;
        }
        if !pm.mac_clk_reset_n {
            if m.mac_clk_req {
                self.flag(Rule::ClkRateStable, t, "MacCLKReq is 1 at MacCLKReset# deassertion".into());
            }
            if !matches!(m.mac_clk_phy_mode, 0..=3 | 7) || m.mac_clk_rate > 31 {
                self.flag(Rule::ClkRateStable, t, format!("MacCLKPHYMode {} / MacCLKRate {} not valid at MacCLKReset# deassertion", m.mac_clk_phy_mode, m.mac_clk_rate));
            }
            if p.mac_clk_ack {
                self.flag(Rule::ClkHandshake, t, "MacCLKAck is 1 at MacCLKReset# deassertion".into());
            }
            return;
        }
        if m.mac_clk_phy_mode != pm.mac_clk_phy_mode {
            self.flag(Rule::ClkRateStable, t, "MacCLKPHYMode changed after MacCLKReset# deassertion".into());
        }
        if m.mac_clk_rate != pm.mac_clk_rate && (m.mac_clk_req || p.mac_clk_ack || pm.mac_clk_req || pp.mac_clk_ack) {
            self.flag(Rule::ClkRateChange, t, "MacCLKRate changed while MacCLKReq or MacCLKAck is asserted".into());
        }
        if p.mac_clk_ack && !pp.mac_clk_ack && !m.mac_clk_req && !pm.mac_clk_req {
            self.flag(Rule::ClkHandshake, t, "MacCLKAck asserted without MacCLKReq".into());
        }
        if !p.mac_clk_ack && pp.mac_clk_ack && m.mac_clk_req && pm.mac_clk_req {
            self.flag(Rule::ClkHandshake, t, "MacCLKAck deasserted while MacCLKReq is still asserted".into());
        }
        if p.mac_clk_ack && !pp.mac_clk_ack {
            // MacCLKAck says MacCLK is valid and running (Table 6-18)
            if e.mac_clk_hz == 0 {
                self.flag(Rule::ClkRunning, t, "MacCLKAck asserted while MacCLK is not running".into());
            }
            self.mclk_hz = e.mac_clk_hz;
        } else if p.mac_clk_ack && m.mac_clk_req && e.mac_clk_hz != self.mclk_hz {
            self.flag(Rule::ClkRunning, t, format!("MacCLK moved from {} Hz to {} Hz while MacCLKReq is asserted", self.mclk_hz, e.mac_clk_hz));
            self.mclk_hz = e.mac_clk_hz;
        }
        if !m.mac_clk_req {
            self.mclk_hz = 0;
        }
    }

    // ------------------------------------------------------------------ message bus
    fn message_bus(&mut self, t: Ps, m: &MacPins, p: &PhyPins, pm: &MacPins) {
        let _ = pm;
        // a write may start only after the write_ack of the previous write_committed has been seen (in an earlier cycle)
        let start_m = !self.dec_m2p.busy() && matches!(m.m2p >> 4, 1 | 2);
        let start_p = !self.dec_p2m.busy() && matches!(p.p2m >> 4, 1 | 2);
        if start_m && self.awaiting_ack_m2p {
            self.flag(Rule::MbFraming, t, "M2P write started before the write_ack of a write_committed".into());
        }
        if start_p && self.awaiting_ack_p2m {
            self.flag(Rule::MbFraming, t, "P2M write started before the write_ack of a write_committed".into());
        }
        let a = self.dec_m2p.push(m.m2p);
        let b = self.dec_p2m.push(p.p2m);
        if let Some(x) = a {
            self.mb_event(t, true, x, m);
        }
        if let Some(x) = b {
            self.mb_event(t, false, x, m);
        }
    }

    fn mb_event(&mut self, t: Ps, from_mac: bool, x: Txn, m: &MacPins) {
        match x {
            Txn::Reserved(c) => {
                self.flag(Rule::MbFraming, t, format!("reserved message bus command {c}"));
            }
            Txn::WriteUncommitted { addr, data } => {
                if from_mac {
                    self.unc_m2p.push((addr, data));
                } else {
                    self.unc_p2m.push((addr, data));
                }
            }
            Txn::WriteCommitted { addr, data } => {
                let mut list = if from_mac { std::mem::take(&mut self.unc_m2p) } else { std::mem::take(&mut self.unc_p2m) };
                list.push((addr, data));
                if from_mac {
                    self.awaiting_ack_m2p = true;
                } else {
                    self.awaiting_ack_p2m = true;
                }
                for (a, d) in list {
                    if from_mac {
                        self.m2p_write(t, a, d, m);
                    } else {
                        self.p2m_write(t, a, d);
                    }
                }
            }
            Txn::WriteAck => {
                // an ack from the PHY acknowledges the MAC's write and vice versa
                if from_mac {
                    self.awaiting_ack_p2m = false;
                } else {
                    self.awaiting_ack_m2p = false;
                }
            }
            _ => {}
        }
    }

    fn m2p_write(&mut self, t: Ps, addr: u16, data: u8, m: &MacPins) {
        let old = self.regs.m2p.get(&addr).copied();
        self.regs.m2p.insert(addr, data);
        let changed = |bit: u8| old.map(|o| (o ^ data) >> bit & 1 != 0).unwrap_or((data >> bit) & 1 != 0);
        match addr {
            reg::PHY_COMMON_CONTROL0 => {
                if changed(1) {
                    if self.lfps_active || self.lfps_t1.is_some() {
                        self.flag(Rule::LfpsSwitch, t, "MacTransmitLFPS changed while LFPS is being transmitted".into());
                    }
                    self.mac_lfps_changed = Some(t);
                }
            }
            reg::PHY_NELB_CONTROL => {
                let en = data & 0x80 != 0;
                let pos = data & 7;
                let old_pos = old.map(|o| o & 7);
                if self.nelb_on && en && old_pos.is_some() && old_pos != Some(pos) {
                    self.flag(Rule::NelbPosition, t, "NELB loopback position changed while NELB is on".into());
                }
                if en != self.nelb_on {
                    if self.cfg.nelb_power_states & (1 << (m.power_down & 15)) == 0 {
                        self.flag(Rule::NelbHandshake, t, format!("NELB control written in PowerDown {} (Tx and Rx off with PCLK on is required)", m.power_down));
                    }
                    self.nelb_ctl_t = Some(t);
                    self.nelb_ctl_en = en;
                }
            }
            reg::PHY_TX_CONTROL10 => {
                let new = data & 1 != 0;
                if new != self.tx_en {
                    if m.tx_elec_idle & 1 == 0 {
                        self.flag(Rule::PairEnable, t, "TxLaneEnable changed with TxElecIdle deasserted".into());
                    }
                    if new && !self.rx_en && self.rx_ready {
                        self.flag(Rule::PairOrder, t, "TxLaneEnable set before RxLaneReady reported the receiver off".into());
                    }
                    self.tx_en = new;
                    self.lane_en_t[1] = Some(t);
                }
            }
            reg::PHY_RX_CONTROL5 => {
                let new = data & 1 != 0;
                if new != self.rx_en {
                    if new && !self.tx_en && self.tx_ready {
                        self.flag(Rule::PairOrder, t, "RxLaneEnable set before TxLaneReady reported the transmitter off".into());
                    }
                    self.rx_en = new;
                    self.lane_en_t[0] = Some(t);
                }
            }
            _ => {}
        }
    }

    fn p2m_write(&mut self, t: Ps, addr: u16, data: u8) {
        self.regs.p2m.insert(addr, data);
        match addr {
            reg::MAC_NELB_STATUS => {
                let state = data & 1 != 0;
                let err = data & 2 != 0;
                match self.nelb_ctl_t {
                    None => self.flag(Rule::NelbStatus, t, "NELB Status written with no NELB Control write pending".into()),
                    Some(c0) => {
                        let want = self.nelb_ctl_en;
                        if (!err && state != want) || (err && state) {
                            self.flag(Rule::NelbStatus, t, format!("NELB Status state {state} error {err} after a NELB Control write with enable {want}"));
                        }
                        if t - c0 > self.cfg.nelb_status_max {
                            self.flag(Rule::NelbStatus, t, format!("NELB Status {} ps after the control write", t - c0));
                        }
                        self.nelb_on = state;
                        self.nelb_ctl_t = None;
                    }
                }
            }
            reg::MAC_RX_STATUS6 => {
                let v = data & 1 != 0;
                self.lane_ready_write(t, 0, v);
            }
            reg::MAC_TX_STATUS10 => {
                let v = data & 1 != 0;
                self.lane_ready_write(t, 1, v);
            }
            _ => {}
        }
    }

    fn lane_ready_write(&mut self, t: Ps, which: usize, v: bool) {
        let en = if which == 0 { self.rx_en } else { self.tx_en };
        match self.lane_en_t[which] {
            None => self.flag(Rule::PairReady, t, "lane Ready written with no Enable write pending".into()),
            Some(t0) => {
                if v != en {
                    self.flag(Rule::PairReady, t, format!("lane Ready {v} does not follow Enable {en}"));
                }
                if t - t0 > self.cfg.lane_ready_max {
                    self.flag(Rule::PairReady, t, format!("lane Ready {} ps after the Enable write", t - t0));
                }
                self.lane_en_t[which] = None;
            }
        }
        if which == 0 {
            self.rx_ready = v;
        } else {
            self.tx_ready = v;
        }
    }

    // ------------------------------------------------------------------ operations: power, rate, detect
    fn operations(&mut self, t: Ps, m: &MacPins, p: &PhyPins, e: &Env, pm: &MacPins, pp: &PhyPins) {
        let mode = self.cfg.mode;
        let pd_changed = m.power_down != pm.power_down;
        let rate_changed = m.rate != pm.rate || m.width != pm.width || m.rx_width != pm.rx_width || (mode != Mode::Usb4 && m.pclk_rate != pm.pclk_rate);
        let idle = m.tx_elec_idle & 1 != 0;
        let idle_exit = idle_dropped(pm, m);
        // a request is open until its PhyStatus has been seen (the MAC may react in the cycle after)
        let open = self.req.filter(|r| !r.status_seen).map(|r| r.kind);
        // ---- operations while a request is open
        if let Some(k) = open {
            let rule = match k {
                Kind::Power => Rule::PwrWait,
                Kind::Rate => Rule::RateWait,
                Kind::Detect => Rule::DetHandshake,
            };
            if pd_changed {
                self.flag(rule, t, "PowerDown changed before the PhyStatus of the previous request".into());
                self.owed_status += 1;
            }
            if rate_changed {
                self.flag(rule, t, "Rate / Width / PCLK Rate changed before the PhyStatus of the previous request".into());
                self.owed_status += 1;
                self.owed_ok += 1;
            }
            if idle_exit {
                self.flag(rule, t, "TxElecIdle deasserted before the PhyStatus of the previous request".into());
            }
            if k == Kind::Rate && !m.rx_standby && pm.rx_standby {
                self.flag(rule, t, "RxStandby deasserted before the PhyStatus of the rate change".into());
            }
            if pd_changed {
                self.check_pd_encoding(t, m, pm);
            }
        } else if pd_changed {
            // ---- PowerDown change (a rate change at the same edge shares its request)
            self.power_request(t, m, pm, rate_changed, e);
        } else if rate_changed {
            // ---- rate change
            let defined = self.rate_checks(t, m, e, pm);
            let r_ch = m.rate != pm.rate;
            let p_ch = mode != Mode::Usb4 && m.pclk_rate != pm.pclk_rate;
            self.status_ctx = Some((Kind::Rate, false));
            // a reserved encoding is ignored by the PHY: no request, no PhyStatus owed
            if defined {
                self.req = Some(Req { kind: Kind::Rate, t0: t, from_pd: m.power_down, to_pd: m.power_down, status_seen: false, status_t: 0, pclk_changed: p_ch || r_ch && false, ok_seen: false, ack_seen: false, bad_start: false });
            }
        }
        // ---- receiver detect
        self.detect(t, m, pm, open);
        // ---- PCLK handshake
        self.pclk_handshake(t, m, p, pm, pp);
        // ---- electrical idle required in low-power states
        let transitioning = matches!(self.req, Some(r) if !r.status_seen && r.kind != Kind::Detect);
        if !transitioning && !idle && self.reset_done {
            let pd = m.power_down;
            let bad = match mode {
                Mode::Pcie => pd == 1 || pd == 2,
                Mode::Usb => pd == 2 || pd == 3,
                Mode::Usb4 | Mode::Dp => pd != 0,
                Mode::Sata => false,
            };
            if bad && open.is_none() {
                self.flag(Rule::PwrIdle, t, format!("TxElecIdle deasserted in PowerDown {pd}"));
            }
        }
        // ---- receiver detect is not allowed in USB4 / DisplayPort P2, P3
        if matches!(mode, Mode::Usb4 | Mode::Dp) && (m.power_down == 2 || m.power_down == 3) && m.tx_detect_rx && !pm.tx_detect_rx && open.is_none() {
            self.flag(Rule::PwrNoDetectUsb4, t, format!("TxDetectRx in PowerDown {}", m.power_down));
        }
        // ---- completion
        if p.phy_status && !pp.phy_status {
            self.complete(t, m, p, e);
        }
        // ---- bounds
        if let Some(r) = self.req {
            if !r.status_seen && r.kind == Kind::Detect && r.bad_start && t.saturating_sub(r.t0) > self.cfg.phy_wait_max {
                // a detect started with TxElecIdle deasserted has undefined behaviour (Table 8-5): the PHY owes no answer
                self.req = None;
            } else if !r.status_seen && t.saturating_sub(r.t0) > self.cfg.phy_wait_max {
                let rule = match r.kind {
                    Kind::Rate => Rule::RateComplete,
                    Kind::Power => Rule::PwrStatusPulse,
                    Kind::Detect => Rule::DetResult,
                };
                self.flag(rule, t, format!("no PhyStatus {} ps after the request", t - r.t0));
                self.req = None;
            }
        }
    }

    fn check_pd_encoding(&mut self, t: Ps, m: &MacPins, pm: &MacPins) {
        if m.power_down >= self.cfg.n_power_states {
            self.flag(Rule::PwrEncoding, t, format!("PowerDown {} is not implemented ({} states)", m.power_down, self.cfg.n_power_states));
        }
        let (a, b) = (pm.power_down, m.power_down);
        let legal = match self.cfg.mode {
            Mode::Pcie => (a == 0 && (1..=3).contains(&b)) || (b == 0 && (1..=3).contains(&a)),
            Mode::Usb => matches!((a, b), (0, 1) | (0, 2) | (0, 3) | (1, 0) | (1, 2) | (2, 0) | (2, 3) | (3, 0) | (3, 2)),
            _ => true,
        };
        if !legal && a < self.cfg.n_power_states && b < self.cfg.n_power_states {
            self.flag(Rule::PwrMove, t, format!("PowerDown {a} -> {b}"));
        }
        if self.cfg.mode == Mode::Sata && self.pclk_off(a) && self.pclk_off(b) {
            self.flag(Rule::PwrNoOffToOff, t, format!("PowerDown {a} -> {b}: both states have no PCLK"));
        }
    }

    fn power_request(&mut self, t: Ps, m: &MacPins, pm: &MacPins, rate_changed: bool, e: &Env) {
        self.check_pd_encoding(t, m, pm);
        if self.cfg.deep_pm && self.last_dpm_ack_low() {
            self.flag(Rule::DpmPower, t, "PowerDown changed while DeepPMAck# shows the PHY in deep power management".into());
        }
        if idle_dropped(pm, m) {
            self.flag(Rule::PwrWait, t, "TxElecIdle deasserted at the edge of a PowerDown change".into());
        }
        if rate_changed {
            if !self.cfg.simul_rate_power {
                self.flag(Rule::RateBeforePower, t, "Rate and PowerDown changed at the same edge".into());
            } else {
                self.rate_checks(t, m, e, pm);
            }
        }
        let off = self.pclk_off(m.power_down) || self.pclk_off(pm.power_down);
        self.status_ctx = Some((Kind::Power, off));
        self.req = Some(Req { kind: Kind::Power, t0: t, from_pd: pm.power_down, to_pd: m.power_down, status_seen: false, status_t: 0, pclk_changed: false, ok_seen: false, ack_seen: false, bad_start: false });
    }

    fn last_dpm_ack_low(&self) -> bool {
        self.pp.map(|p| !p.deep_pm_ack_n).unwrap_or(false)
    }

    /// RATE-01, RATE-02 and CFG-03..06 for the changed pins.
    fn rate_checks(&mut self, t: Ps, m: &MacPins, e: &Env, pm: &MacPins) -> bool {
        let mode = self.cfg.mode;
        let r_ch = m.rate != pm.rate;
        let w_ch = m.width != pm.width || m.rx_width != pm.rx_width;
        let p_ch = mode != Mode::Usb4 && m.pclk_rate != pm.pclk_rate;
        let idle = m.tx_elec_idle & 1 != 0;
        let pd = m.power_down;
        let state_ok = match mode {
            Mode::Pcie => (pd == 0 && m.rx_standby) || pd == 2,
            Mode::Usb | Mode::Usb4 => (pd == 0 || pd == 2) && m.rx_standby,
            Mode::Sata => (pd == 0 && m.rx_standby) || (pd != 0 && !self.pclk_off(pd)),
            Mode::Dp => pd == 0 || pd == 2,
        };
        let sata_low = mode == Mode::Sata && pd != 0 && !self.pclk_off(pd);
        if !state_ok || (!idle && !sata_low) {
            self.flag(Rule::RateState, t, format!("rate / width / PCLK change in PowerDown {pd} with TxElecIdle {:#x} RxStandby {}", m.tx_elec_idle, m.rx_standby));
        }
        if mode == Mode::Usb && (r_ch as u8 + w_ch as u8 + p_ch as u8) == 1 {
            self.flag(Rule::RateTwoOfThree, t, format!("only one of Rate ({r_ch}), Width ({w_ch}), PCLK Rate ({p_ch}) changed"));
        }
        self.check_rate_width(t, m, e, r_ch, w_ch, p_ch)
    }

    fn detect(&mut self, t: Ps, m: &MacPins, pm: &MacPins, open: Option<Kind>) {
        let mode = self.cfg.mode;
        let rising = m.tx_detect_rx && !pm.tx_detect_rx;
        let detect_state = match mode {
            Mode::Pcie => m.power_down == 2 || m.power_down == 3,
            Mode::Usb => m.power_down == 2 || m.power_down == 3,
            _ => false,
        };
        if rising && detect_state {
            if open.is_some() {
                self.flag(Rule::DetHandshake, t, "detect requested while another request is open".into());
                self.owed_status += 1;
            } else {
                self.status_ctx = Some((Kind::Detect, m.power_down == 3));
                // a detect started with TxElecIdle deasserted is not defined behaviour (Table 8-5: illegal): its result is not judged
                self.req = Some(Req { kind: Kind::Detect, t0: t, from_pd: m.power_down, to_pd: m.power_down, status_seen: false, status_t: 0, pclk_changed: false, ok_seen: false, ack_seen: false, bad_start: m.tx_elec_idle & 1 == 0 });
                self.detect_done = false;
            }
        }
        if let Some(r) = self.req {
            if r.kind == Kind::Detect && !r.status_seen && !m.tx_detect_rx && pm.tx_detect_rx {
                self.flag(Rule::DetHandshake, t, "TxDetectRx dropped before PhyStatus".into());
            }
        }
        if self.detect_done && m.tx_detect_rx && (m.power_down != pm.power_down || m.rate != pm.rate) {
            self.flag(Rule::DetHandshake, t, "TxDetectRx still asserted at a power or rate change".into());
            self.detect_done = false;
        }
        if !m.tx_detect_rx {
            self.detect_done = false;
        }
    }

    fn pclk_handshake(&mut self, t: Ps, m: &MacPins, p: &PhyPins, pm: &MacPins, pp: &PhyPins) {
        if !self.cfg.pclk_input || matches!(self.cfg.mode, Mode::Usb4 | Mode::Dp) {
            return;
        }
        let open_rate = matches!(self.req, Some(Req { kind: Kind::Rate, status_seen: false, .. }));
        if p.pclk_change_ok && !pp.pclk_change_ok && !open_rate {
            if self.owed_ok > 0 {
                self.owed_ok -= 1;
            } else {
                self.flag(Rule::RatePhyHandshake, t, "PclkChangeOk asserted without a Rate / PCLK Rate / Width request".into());
            }
        }
        if m.pclk_change_ack && !pm.pclk_change_ack && !p.pclk_change_ok {
            self.flag(Rule::RateMacHandshake, t, "PclkChangeAck asserted while PclkChangeOk is low".into());
        }
        if let Some(r) = self.req.as_mut() {
            if r.kind == Kind::Rate && !r.status_seen {
                if p.pclk_change_ok {
                    r.ok_seen = true;
                }
                if m.pclk_change_ack {
                    r.ack_seen = true;
                }
            }
        }
        // the MAC deasserts Ack once Ok is sampled low: two cycles of reaction time (defined here)
        if m.pclk_change_ack && !p.pclk_change_ok && pm.pclk_change_ack {
            self.ack_after_ok_low += 1;
            if self.ack_after_ok_low >= 3 {
                self.flag(Rule::RateMacHandshake, t, "PclkChangeAck still asserted 3 cycles after PclkChangeOk was sampled low".into());
            }
        } else {
            self.ack_after_ok_low = 0;
        }
        // PclkChangeOk deasserts with the PhyStatus pulse (Table 6-7) or at its trailing edge (section 8.4.1): one cycle of slack
        if let Some(c) = self.rate_status_cycle {
            if self.n == c + 1 && p.pclk_change_ok {
                self.flag(Rule::RatePhyHandshake, t, "PclkChangeOk still high after the PhyStatus of the rate change".into());
            }
            if self.n > c + 1 {
                self.rate_status_cycle = None;
            }
        }
    }

    fn complete(&mut self, t: Ps, m: &MacPins, p: &PhyPins, e: &Env) {
        let Some(mut r) = self.req.filter(|r| !r.status_seen) else {
            if self.owed_status > 0 {
                self.owed_status -= 1;
            } else {
                self.flag(Rule::PwrStatusPulse, t, "PhyStatus without a request".into());
            }
            return;
        };
        r.status_seen = true;
        r.status_t = t;
        match r.kind {
            Kind::Power => {
                if self.pclk_off(r.to_pd) {
                    if e.pclk_hz == 0 {
                        self.flag(Rule::PwrPclkOff, t, format!("PhyStatus for PowerDown {} asserted after PCLK stopped", r.to_pd));
                    }
                    self.off_entry_status = Some(self.n);
                }
                if r.to_pd != 0 {
                    self.entry_ps[(r.to_pd & 15) as usize] = t.saturating_sub(r.t0);
                }
                self.pd = r.to_pd;
                if r.to_pd == 0 && r.from_pd != 0 && matches!(self.cfg.mode, Mode::Usb4 | Mode::Dp) {
                    let dt = t.saturating_sub(r.t0);
                    let b = self.cfg.total_budget[(r.from_pd & 15) as usize];
                    let entry = self.entry_ps[(r.from_pd & 15) as usize];
                    if b != 0 && entry + dt > b {
                        self.flag(Rule::PwrBudget, t, format!("PowerDown {}: entry {entry} ps + exit {dt} ps exceeds the total latency {b} ps", r.from_pd));
                    }
                }
            }
            Kind::Rate => {
                self.rate_status_cycle = Some(self.n);
                let need = r.pclk_changed || self.cfg.handshake_always;
                if self.cfg.pclk_input && !matches!(self.cfg.mode, Mode::Usb4 | Mode::Dp) && need && !(r.ok_seen && r.ack_seen) {
                    self.flag(Rule::RatePhyHandshake, t, "PCLK Rate change completed without the PclkChangeOk / PclkChangeAck handshake".into());
                }
            }
            Kind::Detect => {
                let nelb = self.nelb_on;
                let want_present = if nelb { m.rx_termination } else { e.far_end };
                let want = if want_present { 3 } else { 0 };
                if !r.bad_start && p.rx_status != want {
                    let rule = if nelb { Rule::NelbDetect } else { Rule::DetResult };
                    self.flag(rule, t, format!("detect result RxStatus {:03b}, expected {want:03b}", p.rx_status));
                }
                self.detect_done = true;
            }
        }
        self.req = Some(r);
    }

    /// PhyStatus pulse length and the end of a request.
    fn status_pulse(&mut self, t: Ps, m: &MacPins, p: &PhyPins, e: &Env, pm: &MacPins, pp: &PhyPins) {
        if p.phy_status {
            self.status_run += 1;
        } else {
            self.status_run = 0;
        }
        if self.status_run > 1 {
            if let Some((k, off)) = self.status_ctx {
                match k {
                    Kind::Rate => self.flag(Rule::RateComplete, t, "PhyStatus held for more than one PCLK cycle".into()),
                    Kind::Power if !off => self.flag(Rule::PwrStatusPulse, t, "PhyStatus held for more than one PCLK cycle".into()),
                    Kind::Detect if !off => self.flag(Rule::DetResult, t, "PhyStatus held for more than one PCLK cycle".into()),
                    _ => {}
                }
            }
        }
        if let Some(r) = self.req {
            if r.status_seen && !p.phy_status && pp.phy_status {
                if r.kind == Kind::Power && r.to_pd != r.from_pd {
                    self.close_power(t, r);
                }
                if r.kind == Kind::Detect && m.tx_detect_rx {
                    // the request stays on record until the MAC drops TxDetectRx
                } else {
                    self.req = None;
                }
            }
        }
        // a PCLK-off entry must leave PCLK on one cycle after PhyStatus
        if let Some(c) = self.off_entry_status {
            if self.n == c + 1 && e.pclk_hz == 0 {
                self.flag(Rule::PwrPclkOff, t, "PCLK stopped in the cycle after PhyStatus".into());
            }
            if self.n > c + 1 {
                self.off_entry_status = None;
            }
        }
        if let Some(r) = self.req {
            if r.kind == Kind::Detect && r.status_seen && !m.tx_detect_rx {
                self.req = None;
            }
        }
        let _ = pm;
    }

    /// SATA exit latency to POWER_STATE_0, measured to the PhyStatus deassertion (Table 6-5 sheet 5).
    fn close_power(&mut self, t: Ps, r: Req) {
        if self.cfg.mode == Mode::Sata && r.to_pd == 0 && r.from_pd != 0 {
            let dt = t.saturating_sub(r.t0);
            let lim = self.cfg.sata_exit[(r.from_pd & 15) as usize];
            if lim != 0 && dt >= lim {
                self.flag(Rule::PwrSataExit, t, format!("exit from PowerDown {} took {dt} ps (limit {lim} ps)", r.from_pd));
            }
        }
    }

    // ------------------------------------------------------------------ LFPS / OOB
    fn lfps_oob(&mut self, t: Ps, m: &MacPins, p: &PhyPins, e: &Env, pm: &MacPins, pp: &PhyPins) {
        let mode = self.cfg.mode;
        let idle = m.tx_elec_idle & 1 != 0;
        let pidle = pm.tx_elec_idle & 1 != 0;
        if matches!(mode, Mode::Usb4 | Mode::Dp) && m.power_down == 0 {
            let mac_lfps = self.regs.m2p.get(&reg::PHY_COMMON_CONTROL0).map(|v| v & 2 != 0).unwrap_or(false);
            if mac_lfps {
                if m.tx_detect_rx && !pm.tx_detect_rx && idle {
                    self.lfps_t1 = Some(t);
                }
                if !idle && pidle {
                    if let Some(t1) = self.lfps_t1.take() {
                        if m.tx_detect_rx {
                            let lead = t - t1;
                            if lead < self.cfg.min_before_lfps || lead > self.cfg.max_before_lfps {
                                self.flag(Rule::LfpsLead, t, format!("TxElecIdle deasserted {lead} ps after TxDetectRx (allowed {}..{})", self.cfg.min_before_lfps, self.cfg.max_before_lfps));
                            }
                            if let Some(c) = self.mac_lfps_changed {
                                if t.saturating_sub(c) < crate::time::us(10) {
                                    self.flag(Rule::LfpsSwitch, t, format!("LFPS {} ps after MacTransmitLFPS changed (10 us required)", t - c));
                                }
                            }
                            self.lfps_active = true;
                        }
                    } else if m.tx_detect_rx {
                        self.flag(Rule::LfpsLead, t, "LFPS started without the TxDetectRx announcement".into());
                        self.lfps_active = true;
                    } else if let Some(t3) = self.lfps_t3.take() {
                        if t - t3 < self.cfg.min_ei_after_lfps {
                            self.flag(Rule::LfpsTail, t, format!("TxElecIdle was asserted {} ps after LFPS (at least {} required)", t - t3, self.cfg.min_ei_after_lfps));
                        }
                    }
                }
                if idle && !pidle && self.lfps_active {
                    // t3: LFPS ends (TxDetectRx deasserted with it)
                    self.lfps_active = false;
                    self.lfps_t3 = Some(t);
                }
            } else {
                self.lfps_t1 = None;
                self.lfps_active = false;
            }
        }
        // USB4 receive side
        if mode == Mode::Usb4 && matches!(m.power_down, 0 | 1 | 2 | 4) {
            if m.rx_ei_detect_disable {
                if !p.rx_elec_idle && !pp.rx_elec_idle {
                    self.flag(Rule::LfpsReflect, t, "RxElecIdle low with RxEIDetectDisable asserted".into());
                }
            } else {
                if e.line_rx_lfps && self.rx_lfps_start.is_none() {
                    self.rx_lfps_start = Some(t);
                }
                if !e.line_rx_lfps && self.rx_lfps_start.is_some() && self.rx_lfps_end.is_none() {
                    self.rx_lfps_end = Some(t);
                }
                if let Some(s) = self.rx_lfps_start {
                    if e.line_rx_lfps && p.rx_elec_idle && t - s > self.cfg.lfps_reflect_max {
                        self.flag(Rule::LfpsReflect, t, format!("LFPS on the line for {} ps and RxElecIdle still high", t - s));
                    }
                    if let Some(en) = self.rx_lfps_end {
                        if !e.line_rx_lfps && !p.rx_elec_idle && t - en > self.cfg.lfps_reflect_max {
                            self.flag(Rule::LfpsReflect, t, format!("LFPS ended {} ps ago and RxElecIdle is still low", t - en));
                        }
                        if !e.line_rx_lfps && p.rx_elec_idle {
                            self.rx_lfps_start = None;
                            self.rx_lfps_end = None;
                        }
                    }
                }
            }
        }
        // SATA
        if mode == Mode::Sata {
            let oob_req = m.tx_detect_rx && idle;
            if oob_req && !(pm.tx_detect_rx && pidle) && m.power_down != 0 {
                self.flag(Rule::OobControl, t, format!("OOB requested in PowerDown {}", m.power_down));
            }
            if m.tx_detect_rx && !idle && !pm.tx_detect_rx && m.power_down == 0 && !m.serdes_arch && !self.bypass() {
                self.flag(Rule::OobLoopbackBypass, t, "loopback requested with EncodeDecodeBypass 0".into());
            }
            // RxElecIdle against the line idle time
            if p.rx_elec_idle && !pp.rx_elec_idle {
                self.idle_pin_rise = Some(t);
            }
            if !p.rx_elec_idle && pp.rx_elec_idle {
                if let Some(r) = self.idle_pin_rise.take() {
                    self.idle_pin_len = Some(t - r);
                }
            }
            if e.line_rx_idle && !self.prev_line_idle() {
                self.idle_line_rise = Some(t);
            }
            if !e.line_rx_idle && self.prev_line_idle() {
                if let Some(r) = self.idle_line_rise.take() {
                    self.idle_line_len = Some(t - r);
                }
            }
            if let (Some(pl), Some(ll)) = (self.idle_pin_len, self.idle_line_len) {
                if pl > ll || pl + 16_000 < ll {
                    self.flag(Rule::OobIdleMatch, t, format!("RxElecIdle was asserted {pl} ps for {ll} ps of idle on the line (allowed -16 ns / +0)"));
                }
                self.idle_pin_len = None;
                self.idle_line_len = None;
            }
            // OOB burst length on the line against the request
            if oob_req && !(pm.tx_detect_rx && pidle) {
                self.oob_pipe_rise = Some(t);
            }
            if !oob_req && (pm.tx_detect_rx && pidle) {
                if let Some(r) = self.oob_pipe_rise.take() {
                    self.oob_pipe_len = Some(t - r);
                }
            }
            if e.line_tx_oob && !self.prev_line_oob() {
                self.oob_line_rise = Some(t);
            }
            if !e.line_tx_oob && self.prev_line_oob() {
                if let Some(r) = self.oob_line_rise.take() {
                    self.oob_line_len = Some(t - r);
                }
            }
            if let (Some(a), Some(b)) = (self.oob_pipe_len, self.oob_line_len) {
                if a.abs_diff(b) > self.cfg.tx_oob_tolerance {
                    self.flag(Rule::OobTxLength, t, format!("OOB indicated for {a} ps, on the line for {b} ps"));
                }
                self.oob_pipe_len = None;
                self.oob_line_len = None;
            }
        }
        self.last_line = (e.line_rx_idle, e.line_tx_oob);
    }

    fn prev_line_idle(&self) -> bool {
        self.last_line.0
    }

    fn prev_line_oob(&self) -> bool {
        self.last_line.1
    }

    // ------------------------------------------------------------------ SerDes architecture
    fn serdes_rules(&mut self, t: Ps, m: &MacPins, p: &PhyPins, e: &Env, pm: &MacPins, pp: &PhyPins) {
        if !m.serdes_arch {
            return;
        }
        let mode = self.cfg.mode;
        let idle = m.tx_elec_idle & 1 != 0;
        // SDS-01 loopback request
        if matches!(mode, Mode::Pcie | Mode::Usb | Mode::Sata) && m.power_down == 0 && m.tx_detect_rx && !idle && !pm.tx_detect_rx {
            self.flag(Rule::SdsLoopback, t, "loopback requested on the SerDes architecture".into());
        }
        // SDS-02 RxStatus
        if p.rx_status != 0 && p.rx_status != 3 {
            self.flag(Rule::SdsRxStatus, t, format!("RxStatus {:03b} on the SerDes architecture", p.rx_status));
        } else if p.rx_status == 3 && !p.phy_status {
            self.flag(Rule::SdsRxStatus, t, "RxStatus 011b without the PhyStatus of a detect".into());
        }
        // SDS-03 RxCLK after RxValid falls
        if !p.rx_valid && pp.rx_valid {
            self.rxclk_flagged = false;
        }
        if e.rx_clk_stopped && e.rx_clk_edges_since_fall < 8 && !p.rx_valid && !self.rxclk_flagged {
            self.rxclk_flagged = true;
            self.flag(Rule::SdsRxClk, t, format!("RxCLK stopped {} clocks after RxValid deasserted", e.rx_clk_edges_since_fall));
        }
        // SDS-04 / 05 TxElecIdle[3:0]
        let width_bits = tables::width_bits(mode, true, m.width).unwrap_or(10);
        let n = used_eidle_bits(mode, width_bits, m.rate);
        let used: u8 = ((1u16 << n) - 1) as u8;
        if m.tx_elec_idle & !used & 0xf != 0 {
            self.flag(Rule::SdsElecIdleBits, t, format!("TxElecIdle {:#06b} has bits set above the {n} the interface uses", m.tx_elec_idle));
        }
        if mode == Mode::Pcie {
            let v = m.tx_elec_idle & used;
            let top_k = |k: u8| -> u8 { (used >> (n - k)) << (n - k) & used };
            let valid = v == 0 || (1..=n).any(|k| v == top_k(k));
            let low_power = m.power_down >= 2 && self.req.is_none();
            if low_power {
                if v != 0 && v != used {
                    self.flag(Rule::SdsElecIdleSeq, t, format!("TxElecIdle {v:#06b} differs between bits in PowerDown {}", m.power_down));
                }
            } else if m.power_down <= 1 {
                if !valid {
                    self.flag(Rule::SdsElecIdleSeq, t, format!("TxElecIdle {v:#06b} is not an entry pattern (MSB to LSB)"));
                } else {
                    let pv = pm.tx_elec_idle & used;
                    // leaving electrical idle: all bits at once; entering: monotone
                    if pv != v {
                        // leaving electrical idle is one step from every bit set to none; entering only adds bits
                        let bad = if v == 0 { pv != used } else { (v & pv) != pv };
                        if bad {
                            self.flag(Rule::SdsElecIdleSeq, t, format!("TxElecIdle {pv:#06b} -> {v:#06b}: not an MSB-first entry or a simultaneous exit"));
                        }
                    }
                }
            }
        }
        let _ = pp;
    }

    // ------------------------------------------------------------------ deep power management
    fn deep_pm(&mut self, t: Ps, m: &MacPins, p: &PhyPins, pm: &MacPins, pp: &PhyPins) {
        if !self.cfg.deep_pm {
            return;
        }
        if !m.deep_pm_req_n && m.power_down == 0 && self.req.is_none() {
            self.flag(Rule::DpmRequest, t, "DeepPMReq# asserted in P0".into());
        }
        if !m.deep_pm_req_n && pm.deep_pm_req_n {
            self.dpm_req_t = Some(t);
        }
        if !p.deep_pm_ack_n && pp.deep_pm_ack_n && m.deep_pm_req_n && pm.deep_pm_req_n {
            self.flag(Rule::DpmAck, t, "DeepPMAck# asserted without DeepPMReq#".into());
        }
        if p.deep_pm_ack_n && !pp.deep_pm_ack_n && !m.deep_pm_req_n {
            self.flag(Rule::DpmAck, t, "DeepPMAck# deasserted while DeepPMReq# is still asserted".into());
        }
        if let Some(r) = self.dpm_req_t {
            if !p.deep_pm_ack_n || m.deep_pm_req_n {
                self.dpm_req_t = None;
            } else if t - r > self.cfg.deep_pm_ack_max {
                self.flag(Rule::DpmAck, t, format!("no DeepPMAck# {} ps after DeepPMReq#", t - r));
                self.dpm_req_t = None;
            }
        }
    }

    // ------------------------------------------------------------------ NELB and lane enables
    fn nelb_and_lanes(&mut self, t: Ps, m: &MacPins, p: &PhyPins, pm: &MacPins) {
        if self.nelb_pend_prev {
            let ops = (m.tx_detect_rx && !pm.tx_detect_rx) || m.power_down != pm.power_down || (m.tx_elec_idle & 1 == 0 && pm.tx_elec_idle & 1 != 0);
            if ops {
                self.flag(Rule::NelbHandshake, t, "operation between the NELB Control write and the NELB Status write".into());
            }
        }
        if self.nelb_on {
            if m.rx_ei_detect_disable || m.tx_common_mode_disable || m.async_power_change_ack || (m.tx_detect_rx && m.tx_elec_idle & 1 == 0) {
                self.flag(Rule::NelbForbidden, t, "forbidden control in NELB".into());
            }
            if self.cfg.mode == Mode::Usb && !p.power_present {
                self.flag(Rule::NelbDetect, t, "PowerPresent low in NELB".into());
            }
        }
        // unsolicited / late lane Ready
        for w in 0..2 {
            if let Some(t0) = self.lane_en_t[w] {
                if t - t0 > self.cfg.lane_ready_max {
                    self.flag(Rule::PairReady, t, "no lane Ready after the Enable write".into());
                    self.lane_en_t[w] = None;
                }
            }
        }
        if let Some(c) = self.nelb_ctl_t {
            if t - c > self.cfg.nelb_status_max {
                self.flag(Rule::NelbStatus, t, "no NELB Status after the NELB Control write".into());
                self.nelb_ctl_t = None;
            }
        }
    }

    // ------------------------------------------------------------------ USB 10 GT/s block cadence
    fn data_valid(&mut self, t: Ps, m: &MacPins, p: &PhyPins, pm: &MacPins) {
        if !(self.cfg.mode == Mode::Usb && !m.serdes_arch && m.rate == 1) {
            return;
        }
        let nblk = match m.width {
            0 => 2,
            1 => 4,
            _ => 8,
        };
        // transmit side
        if m.tx_elec_idle & 1 != 0 {
            self.dv_blk_tx = 0;
            self.dv_tx_wait_start = false;
        } else {
            if pm.tx_elec_idle & 1 != 0 {
                self.dv_blk_tx = 0;
            }
            if !m.tx_data_valid {
                if self.dv_blk_tx != nblk {
                    self.flag(Rule::DvBlock, t, format!("TxDataValid low after {} blocks (N = {nblk})", self.dv_blk_tx));
                }
                self.dv_blk_tx = 0;
            } else if m.tx_start_block {
                if self.dv_blk_tx == nblk {
                    self.flag(Rule::DvBlock, t, format!("block {} started without the TxDataValid gap after {nblk} blocks", nblk + 1));
                }
                self.dv_blk_tx += 1;
            }
        }
        // receive side
        if p.rx_valid || p.rx_start_block {
            if !p.rx_data_valid {
                if self.dv_blk_rx != nblk {
                    self.flag(Rule::DvBlockRx, t, format!("RxDataValid low after {} blocks (N = {nblk})", self.dv_blk_rx));
                }
                self.dv_blk_rx = 0;
            } else if p.rx_start_block {
                if self.dv_blk_rx == nblk {
                    self.flag(Rule::DvBlockRx, t, format!("block {} received without the RxDataValid gap after {nblk} blocks", nblk + 1));
                }
                self.dv_blk_rx += 1;
            }
        } else {
            self.dv_blk_rx = 0;
        }
    }
}

fn idle_dropped(pm: &MacPins, m: &MacPins) -> bool {
    pm.tx_elec_idle & 1 != 0 && m.tx_elec_idle & 1 == 0
}
