// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The GDDR5X SGRAM device (docs/design/gddr5x.md): state, the `eval` pin interface, clock / power-up handling and the pin-level
//! timing checks. Command execution is in `exec.rs`, the WCK-synchronous data engine (write capture, read drive, EDC, training
//! FIFO, address training) in `data.rs`.

use crate::command::{self, Half};
use crate::config::{CheckMode, Config};
use crate::memory::Memory;
use crate::mr::ModeRegisters;
use crate::pins::{Bits, PinsIn, PinsOut};
use crate::rules::{Rule, Violation};
use crate::timing::Timings;
use std::collections::VecDeque;

/// Power-up / reset phase.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Nothing seen yet.
    PowerOn,
    /// RESET_n is low.
    Reset,
    /// Running: RESET_n has been released.
    Run,
}

/// CKE-controlled state (clause 7.16 / 7.18).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Power {
    On,
    PowerDown { active: bool },
    SelfRefresh,
}

/// Public view of a bank.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BankState {
    Idle,
    Active(u32),
    /// An auto precharge is pending or in progress.
    Closing(u32),
}

#[derive(Clone, Debug, Default)]
pub struct Bank {
    pub row: Option<u32>,
    pub t_act: Option<u64>,
    pub t_pre: Option<u64>,
    pub t_rd: Option<u64>,
    pub t_wr_end: Option<u64>,
    /// Pending auto precharge: (time the internal PRECHARGE starts, it follows a WRITE).
    pub ap: Option<(u64, bool)>,
    pub t_refpb: Option<u64>,
    pub reported_ras_max: bool,
}

/// A command waiting for its second address half.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Pend {
    pub t: u64,
    pub cs_n: bool,
    pub ras_n: bool,
    pub cas_n: bool,
    pub we_n: bool,
    pub first: Half,
    pub first_raw: u16,
}

/// Data-mask cycles still to be received after a masked WRITE.
#[derive(Clone, Copy, Debug)]
pub(crate) struct DmWait {
    pub left: u8,
    pub total: u8,
    pub cycle: u8,
}

pub struct Device {
    pub(crate) cfg: Config,
    pub(crate) tim: Timings,
    pub(crate) pristine: Timings,
    pub mr: ModeRegisters,
    pub mem: Memory,
    pub(crate) t: u64,
    pub(crate) started: bool,
    pub(crate) pins: PinsIn,
    pub(crate) viol: Vec<Violation>,
    pub(crate) phase: Phase,
    pub(crate) power: Power,
    // ---- reset / power-up
    pub(crate) powered_up_once: bool,
    pub(crate) reset_fall_t: u64,
    pub(crate) reset_rise_t: u64,
    pub(crate) cke_chg_t: u64,
    pub(crate) strap_chg_t: u64,
    pub(crate) cke_at_reset: bool,
    pub(crate) strap_x32: bool,
    pub(crate) mf_latched: bool,
    pub(crate) first_cmd_done: bool,
    pub(crate) init_ready_t: u64,
    pub(crate) ath_checked: bool,
    pub(crate) cke_low_after_reset_t: Option<u64>,
    // ---- clocks
    pub(crate) ck: Option<bool>,
    pub(crate) t_rise: Option<u64>,
    pub(crate) t_fall: Option<u64>,
    pub(crate) t_crise: Option<u64>,
    pub(crate) cyc: u64,
    pub(crate) edges_since_gap: u64,
    pub(crate) sre_edges: u64,
    pub(crate) t_cmd_chg: u64,
    pub(crate) t_ad_chg: u64,
    pub(crate) t_dq_chg: u64,
    pub(crate) pend: Option<Pend>,
    pub(crate) dm: Option<DmWait>,
    pub(crate) cke_hi: bool,
    pub(crate) t_cke_edge: Option<u64>,
    pub(crate) t_pde: Option<u64>,
    pub(crate) t_pdx: Option<u64>,
    pub(crate) t_sre: Option<u64>,
    pub(crate) t_srx: Option<u64>,
    /// Hibernate self refresh (clause 7.12.1): 0 none, 1 entered (CKE_n held high), 2 CKE_n low pulse of the exit sequence, 3 regular self refresh before the exit.
    pub(crate) hib: u8,
    pub(crate) t_hib: Option<u64>,
    pub(crate) cpded_left: u8,
    // ---- banks and sequencing
    pub(crate) banks: Vec<Bank>,
    pub(crate) act_hist: VecDeque<u64>,
    pub(crate) t_last_act: Option<(u64, usize)>,
    pub(crate) t_last_pre: Option<u64>,
    pub(crate) last_rdlike: Option<(u64, Option<usize>)>,
    pub(crate) last_wrlike: Option<(u64, Option<usize>)>,
    pub(crate) last_wr_end: Option<(u64, usize)>,
    pub(crate) last_rd_cmd: Option<u64>,
    pub(crate) last_rdtr: Option<u64>,
    pub(crate) last_wr_cmd: Option<u64>,
    pub(crate) last_wrtr: Option<u64>,
    pub(crate) last_ldff: Option<u64>,
    /// Time of the last LDFF to the LAST burst position (LDFF15 in QDR mode, LDFF7 in DDR mode; the "LDFF15" of Table 20 note 2).
    pub(crate) last_ldff7: Option<u64>,
    /// Burst positions loaded since the last LDFF to the last burst position (bit i = position i).
    pub(crate) ldff_seen: u16,
    /// READ FIFO write / read command counts since reset or WCK2CK training exit (LDFF15 + WRTR, RDTR) and the kind of the last loader.
    pub(crate) fifo_loads: u64,
    pub(crate) fifo_reads: u64,
    pub(crate) last_loader_wrtr: bool,
    pub(crate) t_mrs: Option<u64>,
    pub(crate) t_ref: Option<u64>,
    pub(crate) t_refab: Option<u64>,
    pub(crate) t_abref: Option<u64>,
    pub(crate) t_refpb_any: Option<u64>,
    pub(crate) refpb_done: u16,
    pub(crate) ref_clock_start: Option<u64>,
    pub(crate) reported_refi: bool,
    pub(crate) reported_abref: bool,
    pub(crate) reported_pdmax: bool,
    pub(crate) train_since_ld: bool,
    // ---- WCK / data engine (data.rs)
    pub(crate) wck: crate::data::WckState,
    pub(crate) eng: crate::data::Engine,
    pub(crate) trained: bool,
    pub(crate) pll_reset_t: Option<u64>,
    pub(crate) t_train_mrs: Option<u64>,
    pub(crate) out: PinsOut,
    pub(crate) adt_ad: Option<(u16, u16)>,
    pub(crate) pending_adt: Option<(u16, u16)>,
}

impl Device {
    pub fn new(cfg: Config) -> Device {
        let tim = Timings::resolve(&cfg);
        let nb = cfg.density.banks();
        let mut d = Device {
            pristine: tim.clone(),
            tim,
            mr: ModeRegisters::default(),
            mem: Memory::default(),
            t: 0,
            started: false,
            pins: PinsIn::default(),
            viol: Vec::new(),
            phase: Phase::PowerOn,
            power: Power::On,
            powered_up_once: false,
            reset_fall_t: 0,
            reset_rise_t: 0,
            cke_chg_t: 0,
            strap_chg_t: 0,
            cke_at_reset: false,
            strap_x32: true,
            mf_latched: false,
            first_cmd_done: false,
            init_ready_t: 0,
            ath_checked: false,
            cke_low_after_reset_t: None,
            ck: None,
            t_rise: None,
            t_fall: None,
            t_crise: None,
            cyc: 0,
            edges_since_gap: 0,
            sre_edges: 0,
            t_cmd_chg: 0,
            t_ad_chg: 0,
            t_dq_chg: 0,
            pend: None,
            dm: None,
            cke_hi: false,
            t_cke_edge: None,
            t_pde: None,
            t_pdx: None,
            t_sre: None,
            t_srx: None,
            hib: 0,
            t_hib: None,
            cpded_left: 0,
            banks: vec![Bank::default(); nb],
            act_hist: VecDeque::new(),
            t_last_act: None,
            t_last_pre: None,
            last_rdlike: None,
            last_wrlike: None,
            last_wr_end: None,
            last_rd_cmd: None,
            last_rdtr: None,
            last_wr_cmd: None,
            last_wrtr: None,
            last_ldff: None,
            last_ldff7: None,
            ldff_seen: 0,
            fifo_loads: 0,
            fifo_reads: 0,
            last_loader_wrtr: false,
            t_mrs: None,
            t_ref: None,
            t_refab: None,
            t_abref: None,
            t_refpb_any: None,
            refpb_done: 0,
            ref_clock_start: None,
            reported_refi: false,
            reported_abref: false,
            reported_pdmax: false,
            train_since_ld: false,
            wck: crate::data::WckState::default(),
            eng: crate::data::Engine::new(&cfg),
            trained: false,
            pll_reset_t: None,
            t_train_mrs: None,
            out: PinsOut::default(),
            adt_ad: None,
            pending_adt: None,
            cfg,
        };
        d.out = PinsOut::default();
        d
    }

    // ---- public accessors
    pub fn config(&self) -> &Config {
        &self.cfg
    }
    /// The resolved timings (pristine, also when the mutation hook offsets a limit inside the checker).
    pub fn timings(&self) -> &Timings {
        &self.pristine
    }
    pub fn mode_registers(&self) -> &ModeRegisters {
        &self.mr
    }
    pub fn take_violations(&mut self) -> Vec<Violation> {
        std::mem::take(&mut self.viol)
    }
    pub fn violations(&self) -> &[Violation] {
        &self.viol
    }
    pub fn phase(&self) -> Phase {
        self.phase
    }
    pub fn power(&self) -> Power {
        self.power
    }
    pub fn bank_state(&self, b: usize) -> BankState {
        let bk = &self.banks[b];
        match (bk.row, bk.ap) {
            (None, _) => BankState::Idle,
            (Some(r), None) => BankState::Active(r),
            (Some(r), Some(_)) => BankState::Closing(r),
        }
    }
    /// x16 (clamshell) mode as latched at RESET_n rising.
    pub fn is_x16(&self) -> bool {
        !self.strap_x32
    }
    pub fn trained(&self) -> bool {
        self.trained
    }
    /// The time of the last evaluation in ps.
    pub fn time(&self) -> u64 {
        self.t
    }
    /// The WCK2CK phase of WCK pair `pair` (0 = WCK01, 1 = WCK23): signed offset in ps of the divided-by-2 WCK rising edge from the
    /// nearest CK_t rising edge, negative = early (None before any divided edge was seen).
    pub fn wck_phase_error(&self, pair: usize) -> Option<i64> {
        self.align_error(pair)
    }
    pub fn tck_ps(&self) -> i64 {
        self.cfg.tck_ps
    }

    // ---- rule machinery
    pub(crate) fn report(&mut self, rule: Rule, detail: String) {
        let v = Violation { rule, t_ps: self.t, detail };
        if self.cfg.opts.check == CheckMode::Strict {
            panic!("{v}");
        }
        self.viol.push(v);
    }

    /// Check `now - since >= limit` for `rule`; `since = None` passes.
    pub(crate) fn chk(&mut self, rule: Rule, since: Option<u64>, limit_ps: i64, what: &str) {
        let Some(s) = since else { return };
        #[allow(unused_mut)]
        let mut lim = limit_ps;
        #[cfg(feature = "mutation")]
        {
            lim += crate::mutation::rule_delta(rule.ident(), self.cfg.tck_ps);
        }
        let dt = self.t as i64 - s as i64;
        if dt < lim {
            self.report(rule, format!("{what}: {dt} ps since the previous event, the minimum is {lim} ps"));
        }
    }

    pub(crate) fn tp(&self, name: &str) -> i64 {
        self.tim.min_ps(name)
    }
    pub(crate) fn tck(&self) -> i64 {
        self.cfg.tck_ps
    }

    /// Settle auto precharges that have completed by `now`.
    pub(crate) fn settle(&mut self, now: u64) {
        let trp = self.tp("tRP");
        let (dr, dw) = (self.mut_ps(Rule::tRP), self.mut_ps(Rule::tDAL));
        for b in self.banks.iter_mut() {
            if let Some((pre_at, wr)) = b.ap
                && now as i64 >= pre_at as i64 + trp + if wr { dw } else { dr }
            {
                b.row = None;
                b.t_pre = Some(pre_at);
                b.ap = None;
            }
        }
    }

    /// Bank group (clause 4.3 Table 8): BA3:BA2 for 16 banks, BA2:BA1 for the 8 banks of 512 Mb.
    pub(crate) fn group(&self, bank: usize) -> usize {
        bank >> 2
    }

    // ---- the pin interface
    /// Evaluate the device at time `t_ps` with the input pins `p`; returns the output pins. Call it on every input change
    /// (idempotent: calling twice with the same inputs changes nothing).
    pub fn eval(&mut self, t_ps: u64, p: &PinsIn) -> PinsOut {
        if self.started && t_ps < self.t {
            panic!("gddr5x: time went backwards ({} -> {t_ps})", self.t);
        }
        self.t = t_ps;
        if !self.started {
            self.started = true;
            self.pins = *p;
            self.ck = clk(p.ck_t, p.ck_c);
            self.wck.init(p, self.cfg.opts.div_init);
            self.reset_fall_t = t_ps;
        }
        let prev = self.pins;
        // ---- asynchronous reset
        match p.reset_n.level() {
            Some(false) => {
                if self.phase != Phase::Reset {
                    self.enter_reset(t_ps);
                }
            }
            Some(true) if self.phase != Phase::Run => self.release_reset(t_ps, p),
            Some(true) => {}
            None => {}
        }
        // ---- pin change times and hold checks
        let cmd_mask = |q: &PinsIn| (q.ras_n, q.cas_n, q.we_n, q.cke_n);
        if cmd_mask(p) != cmd_mask(&prev) {
            self.t_cmd_chg = t_ps;
            if self.phase == Phase::Run {
                let h = self.tp("tCMDH");
                self.hold_check(Rule::tCMDH, self.t_rise, h, "command pins changed after CK_t rising");
            }
        }
        if p.ad != prev.ad || p.abi_n != prev.abi_n {
            self.t_ad_chg = t_ps;
            if self.phase == Phase::Run {
                let h = self.tp("tAH");
                self.hold_check(Rule::tAH, self.t_rise, h, "address pins changed after CK_t rising");
                self.hold_check(Rule::tAH, self.t_crise, h, "address pins changed after CK_c rising");
            }
        }
        if p.dq != prev.dq || p.dbi_n != prev.dbi_n {
            self.t_dq_chg = t_ps;
            self.data_hold_check();
        }
        if p.edc_strap != prev.edc_strap {
            self.strap_chg_t = t_ps;
        }
        if p.cke_n != prev.cke_n && self.phase == Phase::Reset {
            self.cke_chg_t = t_ps;
        }
        self.pins = *p;
        // ---- clocks
        let old = self.ck;
        let new = clk(p.ck_t, p.ck_c);
        if new.is_some() {
            self.ck = new;
        }
        if self.phase == Phase::Run {
            match (old, self.ck) {
                (Some(false), Some(true)) => self.ck_rise(p),
                (Some(true), Some(false)) => self.ck_fall_crossing(p),
                _ => {}
            }
        }
        // ---- WCK crossings and the data engine
        self.wck_eval(p, &prev);
        self.out_pins()
    }

    fn hold_check(&mut self, rule: Rule, edge: Option<u64>, limit: i64, what: &str) {
        let Some(e) = edge else { return };
        let lim = limit + {
            #[cfg(feature = "mutation")]
            {
                crate::mutation::rule_delta(rule.ident(), self.cfg.tck_ps)
            }
            #[cfg(not(feature = "mutation"))]
            {
                0
            }
        };
        let dt = self.t as i64 - e as i64;
        if dt >= 0 && dt < lim {
            self.report(rule, format!("{what}: {dt} ps after the edge, the hold time is {lim} ps"));
        }
    }

    fn enter_reset(&mut self, t: u64) {
        self.phase = Phase::Reset;
        self.reset_fall_t = t;
        self.power = Power::On;
        self.mr.reset();
        for b in self.banks.iter_mut() {
            *b = Bank::default();
        }
        self.act_hist.clear();
        self.hib = 0;
        self.t_hib = None;
        self.pend = None;
        self.dm = None;
        self.trained = false;
        self.pll_reset_t = None;
        self.eng.reset(&self.cfg);
        self.adt_ad = None;
        self.first_cmd_done = false;
        self.t_ref = None;
        self.t_refab = None;
        self.t_abref = None;
        self.t_refpb_any = None;
        self.refpb_done = 0;
        self.ref_clock_start = None;
        self.cke_hi = false;
        self.t_cke_edge = None;
        self.cpded_left = 0;
        for x in [&mut self.t_mrs, &mut self.t_pde, &mut self.t_pdx, &mut self.t_sre, &mut self.t_srx] {
            *x = None;
        }
        self.last_rdlike = None;
        self.last_wrlike = None;
        self.last_wr_end = None;
        self.last_rd_cmd = None;
        self.last_wr_cmd = None;
        self.last_rdtr = None;
        self.last_wrtr = None;
        self.last_ldff = None;
        self.last_ldff7 = None;
        self.ldff_seen = 0;
        self.fifo_loads = 0;
        self.fifo_reads = 0;
        self.t_last_act = None;
        self.t_last_pre = None;
        self.ck = clk(self.pins.ck_t, self.pins.ck_c);
    }

    fn release_reset(&mut self, t: u64, p: &PinsIn) {
        // ---- the low time
        let low = t.saturating_sub(self.reset_fall_t) as i64;
        let (rule, need, what) = if self.powered_up_once {
            (Rule::tRES, self.tp("tRES"), "RESET_n low time")
        } else {
            let n = match self.cfg.opts.fast_init_ps {
                Some(f) => f as i64,
                None => self.tp("tINIT1"),
            };
            (Rule::tINIT1, n, "RESET_n low time at power-up")
        };
        let need = need + self.mut_ps(rule);
        if low < need {
            self.report(rule, format!("{what}: {low} ps, the minimum is {need} ps"));
        }
        self.powered_up_once = true;
        self.phase = Phase::Run;
        self.reset_rise_t = t;
        // ---- latch CKE_n (ADD/CMD termination), the x32 / x16 strap and MF with RESET_n rising (clause 3.1 step 8, 9.5)
        self.cke_at_reset = p.cke_n.level() == Some(true);
        self.strap_x32 = p.edc_strap.level() != Some(false);
        self.mf_latched = p.mf.level() == Some(true);
        let want_x16 = self.cfg.width == crate::config::Width::X16;
        if want_x16 == self.strap_x32 || self.mf_latched != self.cfg.mf {
            self.report(
                Rule::cfg_strap,
                format!(
                    "the straps at RESET_n rising ({} / MF = {}) do not match the configuration ({:?}, MF = {})",
                    if self.strap_x32 { "x32" } else { "x16" },
                    self.mf_latched as u8,
                    self.cfg.width,
                    self.cfg.mf as u8
                ),
            );
        }
        let ats = self.tp("tATS");
        let ats = ats + self.mut_ps(Rule::tATS);
        let since_cke = t.saturating_sub(self.cke_chg_t) as i64;
        let since_strap = t.saturating_sub(self.strap_chg_t) as i64;
        if since_cke < ats || since_strap < ats {
            self.report(Rule::tATS, format!("CKE_n / EDC strap stable {} / {} ps before RESET_n rising, tATS = {ats} ps", since_cke, since_strap));
        }
        self.ath_checked = false;
        self.init_ready_t = t.saturating_sub(self.tp("tATS") as u64)
            + match self.cfg.opts.fast_init_ps {
                Some(f) if !self.powered_up_once_tinit_full() => f,
                _ => self.tp("tINIT2") as u64,
            };
        self.cke_low_after_reset_t = None;
        self.pin_hold_clock_reset();
    }

    fn powered_up_once_tinit_full(&self) -> bool {
        self.cfg.opts.fast_init_ps.is_none()
    }

    fn pin_hold_clock_reset(&mut self) {
        self.cke_hi = self.pins.cke_n.level() == Some(true);
        self.t_cmd_chg = self.t;
    }

    /// The mutation offset of a rule in whole clocks (counts compared against a number of clocks).
    pub(crate) fn lit_ck(&self, rule: Rule) -> i64 {
        self.mut_ps(rule) / self.cfg.tck_ps
    }

    pub(crate) fn mut_ps(&self, rule: Rule) -> i64 {
        #[cfg(feature = "mutation")]
        {
            crate::mutation::rule_delta(rule.ident(), self.cfg.tck_ps)
        }
        #[cfg(not(feature = "mutation"))]
        {
            let _ = rule;
            0
        }
    }

    // ---- CK edges
    fn ck_rise(&mut self, p: &PinsIn) {
        let t = self.t;
        // clock period / pulse widths
        if let Some(prev) = self.t_rise {
            let per = t as i64 - prev as i64;
            let gap = per > 3 * self.tck();
            if gap {
                self.edges_since_gap = 0;
                if self.power == Power::SelfRefresh && (self.sre_edges as i64) < self.tp("tCKSRE") / self.tck() + self.lit_ck(Rule::tCKSRE) {
                    let need = self.tp("tCKSRE") / self.tck();
                    self.report(Rule::tCKSRE, format!("CK stopped after {} clocks of self refresh, tCKSRE = {need} clocks", self.sre_edges));
                }
            } else {
                let min = self.pristine.min_ps("tCK") + self.mut_ps(Rule::tCK);
                if per < min {
                    self.report(Rule::tCK, format!("CK period {per} ps below tCK(min) = {min} ps"));
                }
            }
            if let Some(f) = self.t_fall.filter(|f| *f > prev) {
                let tch = f as i64 - prev as i64;
                let tcl = t as i64 - f as i64;
                if !gap {
                    let lo_h = self.tim.min_ps("tCH") * self.cfg.tck_ps / self.cfg.tck_ps + self.mut_ps(Rule::tCH);
                    let lo_l = self.tim.min_ps("tCL") + self.mut_ps(Rule::tCL);
                    if tch < lo_h {
                        self.report(Rule::tCH, format!("CK high time {tch} ps below {lo_h} ps"));
                    }
                    if tcl < lo_l {
                        self.report(Rule::tCL, format!("CK low time {tcl} ps below {lo_l} ps"));
                    }
                }
            }
        }
        self.edges_since_gap += 1;
        self.sre_edges += 1;
        self.t_rise = Some(t);
        self.cyc += 1;
        // setup of the command and first-half address pins
        let tcmds = self.tp("tCMDS");
        let tas = self.tp("tAS");
        self.setup_check(Rule::tCMDS, self.t_cmd_chg, tcmds, "command pins");
        self.setup_check(Rule::tAS, self.t_ad_chg, tas, "address pins (first half)");
        self.cke_and_cmd(p);
        self.refresh_watch();
        self.wck_ck_rise();
    }

    fn setup_check(&mut self, rule: Rule, chg: u64, limit: i64, what: &str) {
        let lim = limit + self.mut_ps(rule);
        let dt = self.t as i64 - chg as i64;
        if dt < lim && self.cyc > 1 {
            self.report(rule, format!("{what} changed {dt} ps before the edge, setup is {lim} ps"));
        }
    }

    fn ck_fall_crossing(&mut self, p: &PinsIn) {
        // CK_t falls = CK_c rises: the second address half.
        let t = self.t;
        self.t_fall = Some(t);
        self.t_crise = Some(t);
        let tas = self.tp("tAS");
        self.setup_check(Rule::tAS, self.t_ad_chg, tas, "address pins (second half)");
        if let Some(pd) = self.pend.take() {
            let abi_on = self.mr.abi();
            let abi_low = p.abi_n.level() == Some(false);
            if p.abi_n.level().is_none() {
                self.report(Rule::x_pin, "ABI_n is X/Z at the CK_c rising edge".into());
            }
            if p.ad.unk & 0x3FF & !(self.ignored_pins(&pd).1 as u32) != 0 && !pd.cs_n && self.addr_matters(&pd) {
                self.report(Rule::x_pin, "address pin X/Z at the CK_c rising edge".into());
            }
            let second = command::abi((p.ad.val & 0x3FF) as u16, abi_on, abi_low);
            self.dispatch(pd, second, (p.ad.val & 0x3FF) as u16);
        } else if self.dm.is_some() {
            // second half of a mask cycle handled with the first (see cke_and_cmd)
        }
    }

    fn addr_matters(&self, pd: &Pend) -> bool {
        !(pd.ras_n && pd.cas_n && pd.we_n)
    }

    /// Address pins (first half, second half) a READ / WRITE command does not evaluate, which may therefore float: A[15:12, 9, 7] in address
    /// compatibility mode (clause 3.4.1) and A6 in QDR mode (Figure 61: "CA, DDR mode only").
    fn ignored_pins_of(&self, ras_n: bool, cas_n: bool, we_n: bool) -> (u16, u16) {
        let column_cmd = ras_n && ((!cas_n && we_n) || (!cas_n && !we_n) || (cas_n && !we_n));
        let (mut f, mut s) = (0u16, 0u16);
        if column_cmd {
            if self.mr.addr_compat() {
                f |= 1 << command::P_A9 | 1 << command::P_A12 | 1 << command::P_A14;
                s |= 1 << command::P_A13 | 1 << command::P_A15 | 1 << command::P_A7;
            }
            if self.mr.qdr() {
                s |= 1 << 6;
            }
        }
        (f, s)
    }
    fn ignored_pins(&self, pd: &Pend) -> (u16, u16) {
        self.ignored_pins_of(pd.ras_n, pd.cas_n, pd.we_n)
    }

    fn cke_and_cmd(&mut self, p: &PinsIn) {
        let t = self.t;
        // X / Z on the command pins
        if p.cke_n.level().is_none() {
            self.report(Rule::x_pin, "CKE_n is X/Z at the CK_t rising edge".into());
            return;
        }
        let cs_n = false;
        if [p.ras_n, p.cas_n, p.we_n].iter().any(|b| b.level().is_none()) {
            self.report(Rule::x_pin, "RAS_n / CAS_n / WE_n is X/Z at the CK_t rising edge".into());
            return;
        }
        let ras_n = p.ras_n.level() != Some(false);
        let cas_n = p.cas_n.level() != Some(false);
        let we_n = p.we_n.level() != Some(false);
        let cke_hi = p.cke_n.level() == Some(true);
        let is_nop = cs_n || (ras_n && cas_n && we_n);
        let is_ref = !cs_n && !ras_n && !cas_n && we_n;
        // ---- CKE_n pulse width (tCKE)
        if cke_hi != self.cke_hi {
            let lim = self.tp("tCKE");
            self.chk(Rule::tCKE, self.t_cke_edge, lim, if cke_hi { "CKE_n low pulse width" } else { "CKE_n high pulse width" });
            self.t_cke_edge = Some(t);
        }
        let prev_hi = self.cke_hi;
        self.cke_hi = cke_hi;
        // initialization: CKE_n low after tATH
        if !cke_hi && self.cke_low_after_reset_t.is_none() {
            self.cke_low_after_reset_t = Some(t);
            let ath = self.tp("tATH") + self.mut_ps(Rule::tATH);
            let dt = t as i64 - self.reset_rise_t as i64;
            if dt < ath {
                self.report(Rule::tATH, format!("CKE_n low {dt} ps after RESET_n rising, tATH = {ath} ps"));
            }
        }
        match self.power {
            Power::On => {
                if cke_hi && !prev_hi {
                    // power-down or self refresh entry
                    if is_ref {
                        self.enter_sr(t);
                    } else if is_nop {
                        self.enter_pd(t);
                    } else {
                        self.report(Rule::cke_cmd, "CKE_n rising with a command other than NOP / DES (PDE) or REFRESH (SRE)".into());
                    }
                    return;
                }
                if cke_hi {
                    return;
                }
            }
            Power::PowerDown { .. } | Power::SelfRefresh => {
                if self.power == Power::SelfRefresh && self.hib != 0 {
                    match (self.hib, cke_hi) {
                        (1, false) => {
                            self.hib = 2;
                            self.t_hib = Some(t);
                            return;
                        }
                        (2, true) => {
                            let x = self.tp("tXHP");
                            self.chk(Rule::tXHP, self.t_hib, x, "CKE_n low pulse width to exit hibernate self refresh");
                            self.hib = 3;
                            self.t_hib = Some(t);
                            return;
                        }
                        (3, false) => {
                            let x = self.tp("tXSH");
                            self.chk(Rule::tXSH, self.t_hib, x, "hibernate self refresh exit to self refresh exit");
                            self.hib = 0;
                        }
                        (1, true) => {}
                        _ => return,
                    }
                }
                if cke_hi {
                    if self.cpded_left > 0 {
                        self.cpded_left -= 1;
                        if !is_nop {
                            self.report(Rule::tCPDED, "a command other than NOP / DES within tCPDED after power-down / self refresh entry".into());
                        }
                    }
                    return;
                }
                if !is_nop {
                    self.report(Rule::cke_cmd, "CKE_n falling with a command other than NOP / DES (exit)".into());
                }
                self.exit_power(t);
                return;
            }
        }
        // ---- latch the first half
        let abi_on = self.mr.abi();
        let abi_low = p.abi_n.level() == Some(false);
        if p.abi_n.level().is_none() {
            self.report(Rule::x_pin, "ABI_n is X/Z at the CK_t rising edge".into());
        }
        let raw = (p.ad.val & 0x3FF) as u16;
        let first = command::abi(raw, abi_on, abi_low);
        if self.dm.is_some() {
            // a data mask cycle: the address pins carry mask bits, the command pins must be NOP / DES
            if !is_nop {
                self.report(Rule::dm_cycle, "a command during the data mask cycles of a WDM / WSM".into());
            }
            if p.ad.unk & 0x3FF != 0 {
                self.report(Rule::x_pin, "address pin X/Z in a data mask cycle".into());
            }
            self.pend = Some(Pend { t, cs_n: true, ras_n: true, cas_n: true, we_n: true, first, first_raw: raw });
            return;
        }
        if !is_nop && p.ad.unk & 0x3FF & !(self.ignored_pins_of(ras_n, cas_n, we_n).0 as u32) != 0 {
            self.report(Rule::x_pin, "address pin X/Z at the CK_t rising edge".into());
        }
        self.pend = Some(Pend { t, cs_n, ras_n, cas_n, we_n, first, first_raw: raw });
    }

    /// tPD(max): the power-down duration (one evaluator, used on every CK edge in power-down and at the exit).
    pub(crate) fn pd_max_check(&mut self, t: u64) {
        let max = self.tim.max_ps("tPDmax") + self.mut_ps(Rule::tPD_max);
        if let Some(e) = self.t_pde
            && (t as i64 - e as i64) > max
            && !self.reported_pdmax
        {
            self.reported_pdmax = true;
            self.report(Rule::tPD_max, format!("{} ps in power-down, tPD(max) = {max} ps", t as i64 - e as i64));
        }
    }

    /// Refresh requirements checked on every CK edge.
    fn refresh_watch(&mut self) {
        let t = self.t;
        if self.power == Power::SelfRefresh {
            return;
        }
        if let Some(start) = self.ref_clock_start {
            let max = self.tim.max_ps("tREFI") * 9;
            let last = self.t_refab.unwrap_or(start).max(start);
            let in_pd = matches!(self.power, Power::PowerDown { .. });
            if !in_pd && (t as i64 - last as i64) > max + self.mut_ps(Rule::tREFI_postpone) && !self.reported_refi && self.phase == Phase::Run {
                self.reported_refi = true;
                self.report(Rule::tREFI_postpone, format!("{} ps without a REFRESH, the maximum interval is 9 x tREFI = {max} ps", t as i64 - last as i64));
            }
            let ab = self.tim.max_ps("tABREF");
            let lab = self.t_abref.unwrap_or(start).max(start);
            if (t as i64 - lab as i64) > ab + self.mut_ps(Rule::tABREF) && !self.reported_abref {
                self.reported_abref = true;
                self.report(Rule::tABREF, format!("{} ps without a REFRESH (all banks), tABREF = {ab} ps", t as i64 - lab as i64));
            }
        }
        // tRAS(max) of open banks
        let max = self.tim.max_ps("tRASmax") + self.mut_ps(Rule::tRAS_max);
        let now = t;
        let mut late = Vec::new();
        for (i, b) in self.banks.iter_mut().enumerate() {
            if let (Some(_), Some(a)) = (b.row, b.t_act)
                && !b.reported_ras_max
                && (now as i64 - a as i64) > max
            {
                b.reported_ras_max = true;
                late.push((i, now - a));
            }
        }
        for (i, d) in late {
            let lim = max;
            self.report(Rule::tRAS_max, format!("bank {i} open for {d} ps, tRAS(max) = {lim} ps"));
        }
        if let Power::PowerDown { .. } = self.power {
            self.pd_max_check(t);
        }
    }
}

/// CK level: `ck_t > ck_c` is true when the pair is differential and known.
pub(crate) fn clk(t: Bits, c: Bits) -> Option<bool> {
    match (t.level(), c.level()) {
        (Some(a), Some(b)) if a != b => Some(a),
        _ => None,
    }
}

impl Device {
    /// Execute the command of `pd` once its second half is known.
    pub(crate) fn dispatch(&mut self, pd: Pend, second: Half, second_raw: u16) {
        if let Some(dm) = self.dm {
            // A mask cycle: first half + second half carry DM bits.
            self.dm_cycle(dm.cycle as usize, pd.first, second);
            let left = dm.left - 1;
            if left == 0 {
                self.dm = None;
                self.dm_done();
            } else {
                self.dm = Some(DmWait { left, total: dm.total, cycle: dm.cycle + 1 });
            }
            return;
        }
        let adt = self.mr.adt() && self.phase == Phase::Run;
        if adt {
            self.pending_adt = Some((pd.first_raw, second_raw));
        }
        if adt && !pd.cs_n {
            let pins = (pd.ras_n, pd.cas_n, pd.we_n);
            if !matches!(pins, (true, true, true) | (true, false, true) | (false, false, false)) {
                self.t = pd.t;
                self.report(Rule::adt_cmd, "a command other than the special READ, MRS and NOP during address training mode".into());
                self.t = self.t.max(pd.t);
                return;
            }
        }
        let cmd = command::decode([pd.cs_n, pd.ras_n, pd.cas_n, pd.we_n], pd.first, second, adt);
        self.settle(pd.t);
        self.exec(pd.t, cmd, pd.first, second, pd.first_raw);
    }
}
