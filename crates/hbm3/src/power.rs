// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Clock handling, input tracking (setup/hold/pulse), initialization, power-down and self refresh (JESD238B.01 §4, §6.3.4).

use crate::device::{Channel, Mode};
use crate::pins::PinsIn;
use crate::rules::Rule;

#[derive(Clone, Debug)]
pub struct Power {
    pub reset_low_since: Option<u64>,
    pub ck_static_since: Option<u64>,
    /// The first initialization after power-up uses tINIT1; later resets with stable power use tPW_RESET.
    pub power_up: bool,
    pub reset_high_t: Option<u64>,
    pub pde_pat_since: Option<u64>,
    pub first_toggle_t: Option<u64>,
    pub init_rises: u64,
    pub ready_t: Option<u64>,
    pub entry_hc: u64,
    pub entry_t: u64,
    pub entry_is_sr: bool,
    pub entry_tck: u64,
    pub stopped_since_entry: bool,
    pub stop_hc: Option<u64>,
    pub xp_until_hc: Option<u64>,
    pub xs_until_hc: Option<u64>,
    pub xsmrs_until_hc: Option<u64>,
    pub xsmrs_is_f: bool,
    pub meas_tck: Option<u64>,
    pub exit_t: Option<u64>,
    pub last_sr_exit_hc: Option<u64>,
}

impl Power {
    pub fn new() -> Power {
        Power {
            reset_low_since: None,
            ck_static_since: None,
            power_up: true,
            reset_high_t: None,
            pde_pat_since: None,
            first_toggle_t: None,
            init_rises: 0,
            ready_t: None,
            entry_hc: 0,
            entry_t: 0,
            entry_is_sr: false,
            entry_tck: 0,
            stopped_since_entry: false,
            stop_hc: None,
            xp_until_hc: None,
            xs_until_hc: None,
            xsmrs_until_hc: None,
            xsmrs_is_f: false,
            meas_tck: None,
            exit_t: None,
            last_sr_exit_hc: None,
        }
    }
}

impl Default for Power {
    fn default() -> Self {
        Power::new()
    }
}

fn ck_level(p: &PinsIn) -> Result<Option<bool>, ()> {
    match (p.ck_t.level(), p.ck_c.level()) {
        (Some(t), Some(c)) => Ok(if t != c { Some(t) } else { None }),
        _ => Err(()),
    }
}

impl Channel {
    pub(crate) fn track_clock_in_reset(&mut self, t: u64, p: &PinsIn) {
        if let Ok(lv) = ck_level(p) {
            let static_low = lv == Some(false);
            if static_low {
                if (self.pow.ck_static_since.is_none() || self.ck_level != Some(false))
                    && self.ck_level != Some(false) {
                        self.pow.ck_static_since = Some(t);
                    }
            } else if lv.is_some() {
                self.pow.ck_static_since = None;
            }
            if lv.is_some() {
                self.ck_level = lv;
            }
        }
    }

    /// RESET_n went high: tINIT1 / tPW_RESET, tINIT2.
    pub(crate) fn reset_released(&mut self, t: u64, p: &PinsIn) {
        let low_for = t.saturating_sub(self.pow.reset_low_since.unwrap_or(t));
        let (need, rule, what) = if self.pow.power_up {
            let ps = self.cfg.opts.fast_init.map_or(200_000_000, |f| f.0);
            (ps, Rule::tINIT1, "RESET_n low at power-up")
        } else {
            let ps = self.cfg.opts.fast_init.map_or(1_000_000, |f| f.0.min(1_000_000));
            (ps, Rule::tPW_RESET, "RESET_n low with stable power")
        };
        let need = self.lit("tinit1_ps", need);
        if low_for < need {
            self.report(rule, None, None, format!("{what} for {low_for} ps, minimum {need} ps"));
        }
        // tINIT2: CK static LOW/HIGH at least 10 ns before RESET_n rises
        let ck_ok = matches!(ck_level(p), Ok(Some(false)));
        let static_for = self.pow.ck_static_since.map_or(0, |s| t.saturating_sub(s));
        let need2 = self.lit("tinit2_ps", 10_000);
        if !ck_ok || static_for < need2 {
            self.report(Rule::tINIT2, None, None, format!("CK static LOW/HIGH for {static_for} ps (clock level ok: {ck_ok}), minimum {need2} ps"));
        }
        self.pow.power_up = false;
        self.pow.reset_high_t = Some(t);
        self.pow.pde_pat_since = None;
        self.pow.first_toggle_t = None;
        self.pow.init_rises = 0;
        self.pow.ready_t = None;
        self.mode = Mode::PdInit;
        let now = p.r.level();
        let _ = now;
        self.hc = 0;
        self.last_edge_t = None;
        self.last_rise_t = None;
        self.last_fall_t = None;
        self.rise_edges = 0;
        self.rises_since_start = 0;
        self.ck_level = ck_level(p).ok().flatten();
    }

    /// Setup / hold / pulse width tracking of the command and address pins and the data pins.
    pub(crate) fn track_inputs(&mut self, t: u64, p: &PinsIn, prev: Option<&PinsIn>) {
        let Some(q) = prev else {
            return;
        };
        let (tis, tih) = (self.cfg.rate.tis_ps as u64, self.cfg.rate.tih_ps as u64);
        let tcipw = self.lit("tcipw_ps", self.cfg.rate.tcipw_ps as u64);
        let _ = tis;
        // R[9:0] at index 0..10, C[7:0] at 10..18, APAR 18, ARFU 19
        let mut changed: Vec<usize> = Vec::new();
        for i in 0..10 {
            if p.r.diff(&q.r, 1 << i) != 0 {
                changed.push(i);
            }
        }
        for i in 0..8 {
            if p.c.diff(&q.c, 1 << i) != 0 {
                changed.push(10 + i);
            }
        }
        if p.apar != q.apar {
            changed.push(18);
        }
        if p.arfu != q.arfu {
            changed.push(19);
        }
        // only the pins sampled in the current mode matter: all of them in Normal, R0 in power-down/self refresh/init
        let sampled = |i: usize, mode: Mode| mode == Mode::Normal || i == 0;
        let tih = self.lit("tih_ps", tih);
        for i in changed {
            if !sampled(i, self.mode) {
                self.ca_changed[i] = Some(t);
                continue;
            }
            if let Some(te) = self.last_sample_t
                && t >= te
                && t - te < tih
            {
                self.report(Rule::tIH, None, None, format!("CA pin {i} changed {} ps after the CK edge, tIH {tih} ps", t - te));
            }
            if let Some(tc) = self.ca_changed[i]
                && t - tc < tcipw
                && t > tc
            {
                self.report(Rule::tCIPW, None, None, format!("CA pin {i} pulse {} ps, tCIPW {tcipw} ps", t - tc));
            }
            self.ca_changed[i] = Some(t);
        }
        self.track_data_inputs(t, p, q);
        // initialization: R[3:0] = PDE and C[2:0] = CNOP held (tINIT7)
        if self.mode == Mode::PdInit && self.pow.first_toggle_t.is_none() {
            let pat = p.r.is_known(0xf) && p.r.val & 0xf == 0b1010 && p.c.is_known(7) && p.c.val & 7 == 7;
            if pat {
                if self.pow.pde_pat_since.is_none() {
                    self.pow.pde_pat_since = Some(t);
                }
            } else {
                self.pow.pde_pat_since = None;
            }
        }
    }

    pub(crate) fn handle_clock(&mut self, t: u64, p: &PinsIn, prev: Option<&PinsIn>) {
        let lv = match ck_level(p) {
            Ok(l) => l,
            Err(()) => {
                if prev.map(|q| (q.ck_t, q.ck_c)) != Some((p.ck_t, p.ck_c)) && self.mode != Mode::SelfRefresh {
                    self.report(Rule::x_clock, None, None, "CK_t/CK_c is X/Z".into());
                }
                return;
            }
        };
        let Some(lv) = lv else {
            return; // both equal: a transient between the two pins' updates
        };
        match self.ck_level {
            None => {
                self.ck_level = Some(lv);
            }
            Some(old) if old != lv => {
                self.ck_level = Some(lv);
                self.on_edge(t, lv, p);
            }
            _ => {}
        }
    }

    fn on_edge(&mut self, t: u64, rising: bool, p: &PinsIn) {
        let c = self.cfg.tck_ps as u64;
        let prev_hc = self.hc;
        self.hc += 1;
        if self.pow.first_toggle_t.is_none() {
            self.pow.first_toggle_t = Some(t);
            if self.mode == Mode::PdInit {
                // tINIT7: R[3:0] = PDE and C[2:0] = CNOP for 2 nCK before CK toggles
                let held = self.pow.pde_pat_since.map_or(0, |s| t.saturating_sub(s));
                let need = self.lit("tinit7_ps", 2 * c);
                if self.pow.pde_pat_since.is_none() || held < need {
                    self.report(Rule::tINIT7, None, None, format!("R[3:0]=PDE and C[2:0]=CNOP held {held} ps before CK toggles, minimum {need} ps (2 nCK)"));
                }
            }
        }
        // clock stop detection (a gap longer than one clock between edges)
        if let Some(le) = self.last_edge_t
            && t - le > c
        {
            let normal_stop = matches!(self.mode, Mode::PowerDown | Mode::SelfRefresh);
            if rising {
                self.pow.stop_hc = Some(prev_hc);
                self.rises_since_start = 0;
                self.pow.stopped_since_entry = true;
            }
            if !normal_stop && self.mode == Mode::Normal && t - le > self.lit("tck_max_ps", 20_000) {
                self.report(Rule::tCK_max, None, None, format!("CK edge {} ps after the previous one with the device active (tCK max 20 ns)", t - le));
            }
            if normal_stop {
                // the clock must run tCKPDE / tCKSRE clocks after the entry command (Table 93)
                let rule = if self.mode == Mode::SelfRefresh { Rule::tCKSRE } else { Rule::tCKPDE };
                let need = self.lim(rule);
                if prev_hc < self.pow.entry_hc + need && !self.pow.stopped_before_need(prev_hc, self.pow.entry_hc, need) {
                    self.report(rule, None, None, format!("CK stopped {} half cycles after the entry command, minimum {need}", prev_hc - self.pow.entry_hc));
                }
            }
        }
        if rising {
            self.rises_since_start += 1;
            self.rise_edges += 1;
            if let Some(lr) = self.last_rise_t {
                let period = t - lr;
                if period <= 2 * c {
                    self.pow.meas_tck = Some(period);
                    let minp = self.lit("tck_min_ps", self.cfg.rate.tck_min_ps as u64);
                    if period < minp && period * 5 < minp * 5 {
                        self.report(Rule::tCK_min, None, None, format!("CK period {period} ps below tCK(min) {minp} ps"));
                    }
                }
            }
            if let Some(lf) = self.last_fall_t {
                let w = t - lf;
                if w <= c * 2 {
                    let lo = (self.lit("tcl_lo_pct", 45) * c).div_ceil(100);
                    if w < lo {
                        self.report(Rule::tCL_abs, None, None, format!("CK low pulse {w} ps, minimum {lo} ps (0.45 tCK)"));
                    }
                }
            }
            self.last_rise_t = Some(t);
            if self.mode == Mode::PdInit {
                self.pow.init_rises += 1;
            }
        } else {
            if let Some(lr) = self.last_rise_t {
                let w = t - lr;
                if w <= c * 2 {
                    let lo = (self.lit("tch_lo_pct", 45) * c).div_ceil(100);
                    let hi = self.lit("tch_hi_pct", 55) * c / 100;
                    if w < lo || w > hi {
                        self.report(Rule::tCH_abs, None, None, format!("CK high pulse {w} ps outside [{lo}, {hi}] ps (0.45..0.55 tCK)"));
                    }
                }
            }
            self.last_fall_t = Some(t);
        }
        // the low pulse is checked at the rising edge against the same limits
        if rising
            && let Some(lf) = self.last_fall_t
            && self.last_rise_t.is_some_and(|lr| lr == t)
        {
            let w = t - lf;
            let hi = self.lit("tcl_hi_pct", 55) * c / 100;
            if w <= c * 2 && w > hi {
                self.report(Rule::tCL_abs, None, None, format!("CK low pulse {w} ps, maximum {hi} ps (0.55 tCK)"));
            }
        }
        self.last_edge_t = Some(t);
        self.settle();
        match self.mode {
            Mode::Normal => self.sample_beat(t, rising, p),
            // the AWORD MISR modes turn the command decode off (§6.8.2 d); the DWORD loopback reads the column bus in these states (§6.8.2 c)
            Mode::PowerDown | Mode::SelfRefresh | Mode::PdInit if self.lb.aw_en => self.lb_aword_edge(t, rising, p),
            Mode::PowerDown | Mode::SelfRefresh | Mode::PdInit => {
                self.power_beat(t, rising, p);
                if self.lb_dword() && self.mode != Mode::Normal {
                    self.lb_col_beat(t, rising, p);
                }
            }
            Mode::Reset => {}
        }
        self.derr_training(rising);
        if rising && self.mode == Mode::Normal {
            self.check_refresh_due(t);
        }
        self.last_sample_t = Some(t);
    }

    /// Power-down / self refresh / init beat: R0 (exit), the PDE/CNOP hold pattern.
    fn power_beat(&mut self, t: u64, rising: bool, p: &PinsIn) {
        let r0 = p.r.level();
        if r0.is_none() {
            self.report(Rule::x_cmd, None, None, "R0 is X in power-down / self refresh / init".into());
            return;
        }
        let r0 = r0 == Some(true);
        let hold = match self.mode {
            Mode::PdInit => true,
            _ => self.hc.saturating_sub(self.pow.entry_hc) < self.lim(Rule::tCPDED),
        };
        if !r0 && hold {
            // PDE (or, in self refresh, SRE) beats on R[3:0] and CNOP on C[2:0] are required
            let rv = p.r.val & 0xf;
            let rk = p.r.is_known(0xf);
            let pde = rv == 0b1010;
            let sre = rv == 0b0010;
            let ok_r = rk && (pde || (self.mode == Mode::SelfRefresh && sre));
            let ok_c = !rising || (p.c.is_known(7) && p.c.val & 7 == 7);
            if !ok_r && self.mode != Mode::PdInit {
                self.report(Rule::tCPDED, None, None, format!("R[3:0] = {rv:04b} before tCPDED elapsed after the entry command"));
            } else if !ok_r || !ok_c {
                self.report(Rule::pd_command, None, None, format!("R[3:0] = {:04b}, C[2:0] = {:03b} during the PDE/CNOP hold (tCPDED / init)", rv, p.c.val & 7));
            }
        }
        if r0 && rising {
            self.exit_power(t);
        }
    }

    fn exit_power(&mut self, t: u64) {
        let hc = self.hc;
        match self.mode {
            Mode::PdInit => {
                let need3 = self.lit("tinit3_ps", self.cfg.opts.fast_init.map_or(4_000_000_000, |f| f.1));
                let since = t.saturating_sub(self.pow.reset_high_t.unwrap_or(t));
                if since < need3 {
                    self.report(Rule::tINIT3, None, None, format!("R[3:0] HIGH {since} ps after RESET_n, minimum {need3} ps"));
                }
                let need4 = self.lit("tinit4_edges", 10);
                if self.pow.init_rises.saturating_sub(1) < need4 {
                    self.report(Rule::tINIT4, None, None, format!("{} stable CK cycles before R[3:0] HIGH, minimum {need4}", self.pow.init_rises.saturating_sub(1)));
                }
                self.pow.ready_t = Some(t + self.lit("tinit5_ps", 200_000));
                self.mode = Mode::Normal;
                self.fresh_refresh_epoch(t);
                self.dbi_reset();
                self.pow.xp_until_hc = None;
            }
            Mode::PowerDown | Mode::SelfRefresh => {
                let sr = self.mode == Mode::SelfRefresh;
                let (rule_min, rule_clk) = if sr { (Rule::tCKSR, Rule::tCKSRX) } else { (Rule::tPD, Rule::tCKPDX) };
                let c = self.cfg.tck_ps as u64;
                let el = 2 * t.saturating_sub(self.pow.entry_t) / c;
                let need = self.lim(rule_min);
                if el < need {
                    self.report(rule_min, None, None, format!("in {} for {el} half cycles, minimum {need}", if sr { "self refresh" } else { "power-down" }));
                }
                if self.pow.stopped_since_entry {
                    let need = self.lim(rule_clk) / 2;
                    let have = self.rises_since_start.saturating_sub(1);
                    if have < need {
                        self.report(rule_clk, None, None, format!("{have} valid CK clocks before exit, minimum {need}"));
                    }
                }
                if !sr {
                    let max = self.lit("tpd_max_ps", 9 * self.cfg.trefi_ps() * self.rate_q / 4);
                    if t.saturating_sub(self.pow.entry_t) > max {
                        self.report(Rule::tPD_max, None, None, format!("{} ps in power-down, maximum {max} ps", t - self.pow.entry_t));
                    }
                }
                self.mode = Mode::Normal;
                self.pow.exit_t = Some(t);
                if sr {
                    // time in self refresh does not count toward the refresh debt (§6.3.2.5)
                    let shift = t.saturating_sub(self.pow.entry_t);
                    self.shift_refresh_epoch(shift);
                    self.dbi_reset();
                    self.pow.xs_until_hc = Some(hc + self.lim(Rule::tXS));
                    let changed = self.pow.meas_tck.is_some_and(|m| m.abs_diff(self.pow.entry_tck) * 100 > self.pow.entry_tck);
                    self.pow.xsmrs_is_f = changed;
                    self.pow.xsmrs_until_hc = Some(hc + self.lim(if changed { Rule::tXSMRSF } else { Rule::tXSMRS }));
                    self.pow.last_sr_exit_hc = Some(hc);
                    for pc in 0..2 {
                        self.pcs[pc].refpb_done.iter_mut().for_each(|m| *m = 0);
                    }
                } else {
                    self.pow.xp_until_hc = Some(hc + self.lim(Rule::tXP));
                }
            }
            _ => {}
        }
        self.pow.stopped_since_entry = false;
        self.pow.stop_hc = None;
        for d in self.dp.iter_mut() {
            d.wdqs_div = false;
        }
    }

    pub(crate) fn enter_power(&mut self, t: u64, sr: bool, first_hc: u64, first_t: u64) {
        self.mode = if sr { Mode::SelfRefresh } else { Mode::PowerDown };
        self.pow.entry_hc = first_hc;
        self.pow.entry_t = first_t;
        self.pow.entry_is_sr = sr;
        self.pow.entry_tck = self.pow.meas_tck.unwrap_or(self.cfg.tck_ps as u64);
        self.pow.stopped_since_entry = false;
        let _ = t;
        if sr {
            for pc in 0..2 {
                self.pcs[pc].refpb_done.iter_mut().for_each(|m| *m = 0);
                self.pcs[pc].refpb_complete_hc.iter_mut().for_each(|m| *m = None);
            }
            // auto ECS during self refresh (MR9 OP5)
            if self.mr.ecssrf() {
                self.ecs_step_all();
            }
        }
    }
}

impl Power {
    /// True when the clock stop that is being reported started at or after the required clocks (the stop was legal).
    pub(crate) fn stopped_before_need(&self, stop_hc: u64, entry_hc: u64, need: u64) -> bool {
        stop_hc >= entry_hc + need
    }
}
