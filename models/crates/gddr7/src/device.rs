// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! One GDDR7 channel at the pins (docs/design/gddr7.md). The model is event driven: `eval(t_ps, pins)` sees every input change with its
//! time, detects WCK_t / WCK_c crossings itself, samples CA[4:0] at rising WCK edges (SDR, 4 per CK4 frame) and DQ[9:0] / DQE at every WCK
//! edge (two symbols per WCK cycle: a 16-symbol PAM3 burst is 8 WCK cycles = 2 nCK4), and drives DQ / ERR / RCK at the same edges.
//!
//! Timeline conventions (defined here; the specification gives them as figures): rising WCK edge number `ridx` (0 at the first edge), the
//! frame phase `off` (set by CSP, §6.4) so that CK4 cycle `c = (ridx + off) div 4`; a command completes at the last rising edge of its last
//! CK4 cycle and every nCK4 rule counts from that cycle (Table 150 note 6); read data starts RL cycles and write data WL cycles after it, the
//! first symbol on the rising WCK edge that opens that cycle; the DQE symbols follow DQERL cycles later on reads.

#[path = "device_mgmt.rs"]
mod device_mgmt;
use crate::ca::*;
use crate::gap::*;
use crate::generated::RATES;
use crate::level::Level;
use crate::memory::{Cell, Memory};
use crate::mr::*;
use crate::pam3::*;
use crate::profile::*;
use crate::rules::*;
use std::collections::VecDeque;

const NEG: i64 = i64::MIN / 4;
const NK: usize = K::ALL.len();

/// Input pins of one channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PinsIn {
    /// RESET_n (None = unknown).
    pub reset_n: Option<bool>,
    pub wck_t: Option<bool>,
    pub wck_c: Option<bool>,
    pub ca: [Level; 5],
    /// DQ0..DQ9 = 0..=9, DQE = 10.
    pub dq: [Level; 11],
}

impl Default for PinsIn {
    fn default() -> Self {
        PinsIn { reset_n: None, wck_t: None, wck_c: None, ca: [Level::X; 5], dq: [Level::X; 11] }
    }
}

/// Output pins of one channel (`*_oe` = driven, otherwise high impedance).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PinsOut {
    pub dq: [Level; 11],
    pub dq_oe: u16,
    pub err: Level,
    pub err_oe: bool,
    pub rck_t: Level,
    pub rck_c: Level,
    pub rck_oe: bool,
    /// RCK_c driven (High-Z in single-ended mode, MR12 OP10 = 0B).
    pub rck_c_oe: bool,
}

impl Default for PinsOut {
    fn default() -> Self {
        PinsOut { dq: [Level::X; 11], dq_oe: 0, err: Level::X, err_oe: false, rck_t: Level::X, rck_c: Level::X, rck_oe: false, rck_c_oe: false }
    }
}

/// Channel state (§2.12 Figure 11, reduced to what the pins show).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum St {
    /// RESET_n low.
    Reset,
    /// RESET_n high, waiting for WCK (tINIT2) and its stable period (tINIT3).
    Init,
    /// CA training (§5.2): CA is echoed on DQ, CATX leaves it.
    CaTrain,
    /// After CATX / sleep exit: only NOP2 until CSP.
    AwaitCsp,
    Normal,
    /// Power-down (§6.16).
    Pd,
    /// Self refresh (§6.14).
    Sr,
    /// Sleep (§6.15) and self refresh sleep.
    Sleep,
    SrSleep,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Await {
    Catx,
    Slx,
}

#[derive(Clone, Copy, Debug)]
struct Bank {
    row: Option<u32>,
    absent: bool,
    act_c: i64,
    /// Cycle at which an auto precharge closes the bank.
    ap_at: Option<i64>,
    tras_flagged: bool,
}

impl Bank {
    const IDLE: Bank = Bank { row: None, absent: false, act_c: NEG, ap_at: None, tras_flagged: false };
}

#[derive(Clone, Debug)]
struct OutBurst {
    h0: i64,
    ui: Vec<[Level; 11]>,
    dqe_delay: i64,
    /// DQE_HZ (MR5 OP10): the DQE pin stays High-Z during this burst.
    dqe_hz: bool,
}

#[derive(Clone, Debug)]
struct WrWin {
    /// LFSR mode WRTR: the expected burst word of every lane.
    exp: Option<[u32; 11]>,
    h0: i64,
    ui: Vec<[Level; 11]>,
    bank: u8,
    row: u32,
    col: u8,
    cmd_c: i64,
    kind: WrKind,
    bad: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WrKind {
    Wr,
    Wrtr,
}

/// What `take_events` reports besides violations (errors the device is meant to detect and the scoreboard counts).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// Write CRC mismatch (ERR = 0 after WRCRC2ERR).
    WriteCrc,
    /// CA parity error (ERR = -1 after CAPAR2ERR).
    CaParity,
    /// A read returned a corrected burst.
    EccCorrected,
    /// A read returned an uncorrectable burst.
    EccUncorrectable,
    /// Write DPP parity error (reported like a write CRC error: Table 132).
    DppParity,
}

/// A device model of one channel.
pub struct Device {
    cfg: Config,
    tm: Timings,
    tm_pub: Timings,
    mr: ModeRegs,
    lf: crate::lfsr::Training,
    /// RCK: started (a Read in mode 01B or RCKSTRT in mode 10B, until RCKSTOP), the RCKSTRT cycle waiting for its first Read, and the settle windows.
    rck_run: bool,
    rckstrt_c: Option<i64>,
    mod15_until: i64,
    modrck_until: i64,
    last_ira: Option<u8>,
    ird_same: bool,
    /// Info Read: the junction temperature of the sensor (degrees C) and the maximum temperature log (IRA 17, sensor code).
    temp_c: i32,
    max_temp_code: u8,
    mem: Memory,
    viols: Vec<Violation>,
    fatal: Option<Violation>,
    events: Vec<Event>,
    /// Last time seen (ps).
    t: u64,
    st: St,
    // reset / init
    first_reset: bool,
    reset_low_since: Option<u64>,
    reset_rise: u64,
    ca_prev: [Level; 5],
    ca_changed: u64,
    strap_ok: bool,
    pub ch4: bool,
    init_wck_cnt: i64,
    first_wck_seen: bool,
    init_wck_flag: bool,
    // clocking
    wck_lvl: Option<bool>,
    ridx: i64,
    off: i64,
    last_rise_t: Option<u64>,
    fb: Frame,
    dec: CaDecoder,
    last_col_cnop: bool,
    ca_cnt: i64,
    dqe_at0: bool,
    /// CA training: the DQE level seen at the last CA sample and the time it last changed; the time from which the CA samples are echoed (tCATE / tSLX_CAT after the entry).
    dqe_prev: Option<bool>,
    dqe_change_t: u64,
    cat_ready_t: u64,
    dcc_start_c: i64,
    ca_hist: [[bool; 5]; 4],
    low_run: i64,
    awaiting: Await,
    catx_ridx: i64,
    catx_t: u64,
    csp_prog: u8,
    csp_start_ridx: i64,
    csp_phase_flag: bool,
    slx_low_since: Option<u64>,
    slx_exit_t: u64,
    sleep_enter_t: u64,
    sleep_enter_srse: bool,
    csp_cyc: i64,
    csp_seen: bool,
    // normal operation
    banks: [Bank; 16],
    last_k: [[Option<(i64, bool)>; 16]; NK],
    quiet_until: i64,
    quiet_rule: Rule,
    nop_until: i64,
    pd_enter_c: i64,
    sr_enter_c: i64,
    refpb_done: u16,
    last_ref_c: i64,
    ref_flagged: bool,
    blocked: bool,
    blocked_c: i64,
    wr_q: Vec<WrWin>,
    rd_q: VecDeque<OutBurst>,
    err_q: Vec<(i64, Level)>,
    ca_ret: Vec<(i64, [Level; 10])>,
    ca_ret_cur: Option<[Level; 10]>,
    fifo: Vec<[u16; 32]>,
    fifo_cur: [u16; 32],
    fifo_w: usize,
    fifo_r: usize,
    scr: [u8; 4],
    rck: crate::rck::RckEngine,
    rise_t: [u64; 4],
    out: PinsOut,
    /// Auto ECS (§7.2.6): the engine, the time of the last ECS credit (REFab TR = L, self refresh exit), the deadline report flag, the start of a
    /// self refresh with TR = L, the start of the last sleep exit (first WCK edge of the CA0 low pulse), and the end of the CSP -> IRD guard.
    ecs: crate::mgmt::Ecs,
    hppr: crate::mgmt::Hppr,
    wck_period_ps: u64,
    /// Refresh management (§6.13): the per-bank RAA count the host is held to, the DRFM sampled row of every bank, the end of a running DRFMpb (CK4 cycle), the DRFMpb history per
    /// (bank, row), the start of a self refresh (RAA reset after tRAASRF), the time of the last REFab (tABREF).
    /// SEV2ERR / ERR: the last read burst reported an uncorrectable error; ERR is driven only while a feature uses it (Table 14), `err_until_h` = the end of the tMOD hold after
    /// the last feature was disabled; CSP feedback: ERR = 0 from `csp_fb_from` until `csp_fb_until` (ps); the CSP that was not acknowledged (parity error) for the retry rule.
    last_sev: bool,
    /// IRA 15 DQ7: a write DPP parity error is logged.
    dpp_flag: bool,
    /// Hibernate: 0 = none, 1 = in Hibernate Self Refresh Sleep, 2 = after the hibernate exit pulse (the end time in `hib_t`); the WCK frequency code and the VDD / VDDQ range at the
    /// sleep entry; a pending retune to the WCK period measured after a frequency change.
    hib: u8,
    hib_t: u64,
    vrange_ref: u16,
    freq_changed: bool,
    /// tSLXFC added to the CA training entry delay after a frequency change (ps).
    cat_ready_ext: u64,
    retune_pending: bool,
    /// CAOSC: the start time while running, the stop time and the count of the last run.
    caosc_start: Option<u64>,
    caosc_stop: Option<(u64, u32)>,
    /// ECC engine test mode: the error vector of the last WR (bank, column, the 8 x 32 bits as written) waiting for its RD.
    ecc_pend: Option<(u8, u8, [u32; 8])>,
    err_prev_feat: bool,
    err_until_h: i64,
    csp_fb_from: Option<u64>,
    csp_fb_until: Option<u64>,
    csp_fail_t: Option<u64>,
    capar_await_t: Option<u64>,
    csp_start_t: u64,
    raa: [u32; 16],
    drfm_row: [Option<u32>; 16],
    drfm_until_c: i64,
    drfm_hist: std::collections::HashMap<(u8, u32), std::collections::VecDeque<u64>>,
    sr_raa_t: Option<u64>,
    last_refab_t: u64,
    abref_flagged: bool,
    ecs_credit_t: u64,
    ecs_flagged: bool,
    sr_ecs_t: Option<u64>,
    slx_start_t: u64,
    cat_after_srsleep: bool,
    /// Self Refresh (§6.14): the TR bit of the SRE (training commands, MRS and IRD only with TR = H), the CK4 cycle of the SRE, and whether a CSP returns the channel to Self Refresh
    /// (after CATE or SLE issued in Self Refresh, and after a Self Refresh Sleep exit: §6.15 p.211) instead of to bank idle.
    sr_tr: bool,
    resume_sr: bool,
    /// Time of the SRE / SRSE (ps): tSR counts real time, the WCK stops in a Self Refresh Sleep.
    sr_enter_t: u64,
    /// Frequency dependent mode registers (MR10 - MR15, §4 p.39-40): the last code written while FD_FLAG = 0B, applied at the next sleep exit.
    fd_pend: [Option<u16>; 6],
    /// The MR12 OP[8:4] code of the WCK range the channel last ran in (0 = the power-up rate, at most fWCKNRZ), and the previous measured WCK period (ps, 0 = none).
    run_code: u8,
    fc_prev: u64,
    ecs_ird_guard_until: u64,
    pending_inject: Vec<(u8, u32, u8, u8)>,
    pub cmd_log: Vec<(i64, &'static str)>,
    pub log_cmds: bool,
}

fn rck_lim(t: &Timings) -> crate::rck::RckLim {
    crate::rck::RckLim {
        tck4: t.tck4_ps as i64,
        lz: t.rck_lz_ps,
        hz: t.rck_hz_ps,
        cate2rck: t.cate2rck_ps,
        slxcat2rck: t.slxcat2rck_ps,
        aon_catx: t.aon_catx_ps,
        aon_slx: t.aon_slx_ps,
        catx_stop: t.catx_stop_ps,
        hs_min: t.rck_hs_min,
    }
}

pub(crate) fn rck_lim_pub(t: &Timings) -> crate::rck::RckLim {
    rck_lim(t)
}

fn lvl_bits(p: &[Level; 5]) -> Option<[bool; 5]> {
    let mut b = [false; 5];
    for i in 0..5 {
        b[i] = p[i].bit()?;
    }
    Some(b)
}

impl Device {
    pub fn new(cfg: Config) -> Device {
        let tm_pub = Timings::resolve(&cfg);
        let mut tm = tm_pub.clone();
        crate::mutation::timings(&mut tm);
        let mem = Memory::new(cfg.options.uninit);
        let temp_c = cfg.options.temp_c;
        let cfg_defect = cfg.options.rck_defect;
        let ecs = crate::mgmt::Ecs::new(cfg.density, &cfg.options.feat);
        let hppr = crate::mgmt::Hppr::new(&cfg.options.feat);
        let inject = cfg.options.feat.inject.clone();
        let rck = crate::rck::RckEngine::new(rck_lim(&tm_pub), rck_lim(&tm), cfg_defect);
        Device {
            cfg,
            tm,
            tm_pub,
            mr: ModeRegs::reset(),
            lf: crate::lfsr::Training::default(),
            rck_run: false,
            rckstrt_c: None,
            mod15_until: i64::MIN,
            modrck_until: i64::MIN,
            last_ira: None,
            ird_same: false,
            temp_c,
            max_temp_code: 0,
            mem,
            viols: Vec::new(),
            fatal: None,
            events: Vec::new(),
            t: 0,
            st: St::Reset,
            first_reset: true,
            reset_low_since: None,
            reset_rise: 0,
            ca_prev: [Level::X; 5],
            ca_changed: 0,
            strap_ok: false,
            ch4: true,
            init_wck_cnt: 0,
            first_wck_seen: false,
            init_wck_flag: false,
            wck_lvl: None,
            ridx: -1,
            off: 0,
            last_rise_t: None,
            fb: [[Level::X; 5]; 4],
            dec: CaDecoder::new(),
            last_col_cnop: true,
            ca_cnt: 0,
            dqe_at0: true,
            dqe_prev: None,
            dqe_change_t: 0,
            cat_ready_t: 0,
            dcc_start_c: NEG,
            ca_hist: [[false; 5]; 4],
            low_run: 0,
            awaiting: Await::Catx,
            catx_ridx: 0,
            catx_t: 0,
            csp_prog: 0,
            csp_start_ridx: 0,
            csp_phase_flag: false,
            slx_low_since: None,
            slx_exit_t: 0,
            sleep_enter_t: 0,
            sleep_enter_srse: false,
            csp_cyc: NEG,
            csp_seen: false,
            banks: [Bank::IDLE; 16],
            last_k: [[None; 16]; NK],
            quiet_until: NEG,
            quiet_rule: Rule::tXP,
            nop_until: NEG,
            pd_enter_c: NEG,
            sr_enter_c: NEG,
            refpb_done: 0,
            last_ref_c: NEG,
            ref_flagged: false,
            blocked: false,
            blocked_c: NEG,
            wr_q: Vec::new(),
            rd_q: VecDeque::new(),
            err_q: Vec::new(),
            ca_ret: Vec::new(),
            ca_ret_cur: None,
            fifo: Vec::new(),
            fifo_cur: [0; 32],
            fifo_w: 0,
            fifo_r: 0,
            scr: [0; 4],
            rck,
            rise_t: [0; 4],
            out: PinsOut::default(),
            ecs,
            hppr,
            wck_period_ps: 0,
            last_sev: false,
            dpp_flag: false,
            hib: 0,
            hib_t: 0,
            vrange_ref: 0,
            freq_changed: false,
            cat_ready_ext: 0,
            retune_pending: false,
            caosc_start: None,
            caosc_stop: None,
            ecc_pend: None,
            err_prev_feat: false,
            err_until_h: -1,
            csp_fb_from: None,
            csp_fb_until: None,
            csp_fail_t: None,
            capar_await_t: None,
            csp_start_t: 0,
            raa: [0; 16],
            drfm_row: [None; 16],
            drfm_until_c: NEG,
            drfm_hist: std::collections::HashMap::new(),
            sr_raa_t: None,
            last_refab_t: 0,
            abref_flagged: false,
            ecs_credit_t: 0,
            ecs_flagged: false,
            sr_ecs_t: None,
            slx_start_t: 0,
            cat_after_srsleep: false,
            sr_tr: false,
            resume_sr: false,
            sr_enter_t: 0,
            fd_pend: [None; 6],
            run_code: 0,
            fc_prev: 0,
            ecs_ird_guard_until: 0,
            pending_inject: inject,
            cmd_log: Vec::new(),
            log_cmds: false,
        }
    }

    // ------------------------------------------------------------------------------------------------------------------ accessors

    pub fn config(&self) -> &Config {
        &self.cfg
    }
    pub fn timings(&self) -> &Timings {
        &self.tm_pub
    }
    pub fn mode_regs(&self) -> &ModeRegs {
        &self.mr
    }
    pub fn memory(&self) -> &Memory {
        &self.mem
    }
    pub fn memory_mut(&mut self) -> &mut Memory {
        &mut self.mem
    }
    pub fn state(&self) -> St {
        self.st
    }
    /// CK4 cycle of the last rising WCK edge (frame numbering after the last CSP).
    pub fn cycle(&self) -> i64 {
        self.cyc()
    }
    pub fn take_violations(&mut self) -> Vec<Violation> {
        std::mem::take(&mut self.viols)
    }
    pub fn take_events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.events)
    }
    /// The first violation, in `CheckMode::Strict`.
    pub fn fatal(&self) -> Option<&Violation> {
        self.fatal.as_ref()
    }
    /// Time (ps) of the last sleep entry (SLE / SRSE completion), for the sleep-exit tests.
    /// The Auto ECS engine (backdoor: `ecs_mut().set_addr(..)` positions the scrub counter).
    pub fn ecs(&self) -> &crate::mgmt::Ecs {
        &self.ecs
    }
    pub fn ecs_mut(&mut self) -> &mut crate::mgmt::Ecs {
        &mut self.ecs
    }
    pub fn sleep_entered_at(&self) -> u64 {
        self.sleep_enter_t
    }
    /// Depth of the read FIFO of the data training (IRA 1), defined here.
    pub const FIFO_DEPTH: usize = 8;

    fn cyc(&self) -> i64 {
        (self.ridx + self.off).div_euclid(4)
    }
    fn h_start(&self, c: i64) -> i64 {
        8 * c - 2 * self.off
    }
    fn tck4(&self) -> u64 {
        self.tm.tck4_ps
    }

    fn viol(&mut self, rule: Rule, cmd: Option<&'static str>, bank: Option<u8>, detail: String) {
        let v = Violation { rule, t_ps: self.t, cycle: if self.csp_seen { Some(self.cyc()) } else { None }, command: cmd, bank, detail, src: rule.src() };
        if self.fatal.is_none() && self.cfg.options.check == CheckMode::Strict {
            self.fatal = Some(v.clone());
        }
        self.viols.push(v);
    }

    // ------------------------------------------------------------------------------------------------------------------ eval

    /// Evaluate the pins at time `t_ps` (non-decreasing); returns the driven outputs.
    pub fn eval(&mut self, t_ps: u64, pins: &PinsIn) -> PinsOut {
        self.t = t_ps;
        // CA input history for the reset straps (tATS / tATH)
        if pins.ca != self.ca_prev {
            if self.st == St::Init && t_ps < self.reset_rise + self.ns_ps(self.hold_ns()) && self.reset_rise != 0 {
                self.viol(Rule::tATH, None, None, format!("CA changed {} ps after RESET_n rose (tATH = {} ns)", t_ps - self.reset_rise, self.hold_ns()));
            }
            self.ca_prev = pins.ca;
            self.ca_changed = t_ps;
        }
        // RESET_n
        match pins.reset_n {
            Some(false) => {
                if self.st != St::Reset {
                    self.enter_reset();
                }
                if self.reset_low_since.is_none() {
                    self.reset_low_since = Some(if self.first_reset { 0 } else { t_ps });
                }
            }
            Some(true) if self.st == St::Reset => self.leave_reset(t_ps, pins),
            _ => {}
        }
        if self.st == St::Reset {
            self.out = PinsOut::default();
            return self.out;
        }
        // asynchronous sleep exit (CA0)
        if matches!(self.st, St::Sleep | St::SrSleep) {
            self.sleep_exit(t_ps, pins);
        }
        // WCK crossing
        let lvl = match (pins.wck_t, pins.wck_c) {
            (Some(true), Some(false)) => Some(true),
            (Some(false), Some(true)) => Some(false),
            _ => None,
        };
        if let Some(l) = lvl {
            if self.wck_lvl != Some(l) {
                let had = self.wck_lvl.is_some();
                self.wck_lvl = Some(l);
                if had || l {
                    self.edge(t_ps, l, pins);
                }
            }
        }
        self.rck_service(t_ps);
        self.out
    }

    fn hold_ns(&self) -> u64 {
        crate::mutation::lit("tath_ns", 10) as u64
    }
    fn ns_ps(&self, ns: u64) -> u64 {
        ns * 1000
    }

    fn enter_reset(&mut self) {
        let keep = (self.cfg.clone(), self.mem.uninit);
        let viols = std::mem::take(&mut self.viols);
        let fatal = self.fatal.take();
        let events = std::mem::take(&mut self.events);
        let (log, log_cmds) = (std::mem::take(&mut self.cmd_log), self.log_cmds);
        let mut mem = Memory::new(keep.1);
        std::mem::swap(&mut mem, &mut self.mem);
        let ch4 = self.ch4;
        let (t, first, since) = (self.t, self.first_reset, self.reset_low_since);
        let mut fuses = std::mem::replace(&mut self.hppr, crate::mgmt::Hppr::new(&keep.0.options.feat));
        fuses.phase = crate::mgmt::HpprPhase::Idle;
        let (ca_prev, ca_changed) = (self.ca_prev, self.ca_changed);
        *self = Device::new(keep.0);
        self.hppr = fuses;
        // the pin history is not part of the device state: a reset in the middle of a run keeps the CA level and the time it last changed (tATS)
        self.ca_prev = ca_prev;
        self.ca_changed = ca_changed;
        self.viols = viols;
        self.fatal = fatal;
        self.events = events;
        self.cmd_log = log;
        self.log_cmds = log_cmds;
        self.ch4 = ch4;
        self.t = t;
        self.first_reset = first;
        self.reset_low_since = since;
        // the array contents are undefined after a reset: start from a new uninitialised array
    }

    fn leave_reset(&mut self, t: u64, pins: &PinsIn) {
        let since = self.reset_low_since.unwrap_or(0);
        let low = t.saturating_sub(since);
        if self.first_reset {
            let lim = if self.cfg.options.init.tinit1_ps != 0 { self.cfg.options.init.tinit1_ps } else { 200_000_000 };
            if low < lim {
                self.viol(Rule::tINIT1, None, None, format!("RESET_n low for {low} ps after power-up, min {lim} ps"));
            }
        } else if low < crate::mutation::lit("tres_ps", 100_000) as u64 {
            self.viol(Rule::tRES, None, None, format!("RESET_n low for {low} ps, min 100000 ps"));
        }
        self.first_reset = false;
        // straps (§3.1 step 4, Tables 17-19)
        let ca = pins.ca;
        let setup = t.saturating_sub(self.ca_changed);
        if setup < crate::mutation::lit("tats_ps", 10_000) as u64 {
            self.viol(Rule::tATS, None, None, format!("CA straps changed {setup} ps before RESET_n rose (tATS = 10 ns)"));
        }
        self.strap_ok = true;
        match (ca[0].bit(), ca[3].bit(), ca[4].bit()) {
            (Some(m), Some(true), Some(true)) => self.ch4 = m,
            _ => {
                self.strap_ok = false;
                self.viol(Rule::state, None, None, format!("RESET_n rose with CA0 / CA3 / CA4 = {:?} / {:?} / {:?}: the straps must be driven, CA[4:3] high", ca[0], ca[3], ca[4]));
            }
        }
        if ca[1].bit().is_none() || ca[2].bit().is_none() {
            self.strap_ok = false;
            self.viol(Rule::x_ca, None, None, "CA1 / CA2 (CA and WCK termination straps) unknown at the RESET_n rising edge".into());
        }
        if self.wck_lvl_is_high_at_reset(pins) {
            self.viol(Rule::state, None, None, "WCK_t must be low and WCK_c high while RESET_n rises (§3.1 step 4)".into());
        }
        self.reset_rise = t.max(1);
        self.st = St::Init;
        self.reset_low_since = None;
        self.mr = ModeRegs::reset();
        self.lf = crate::lfsr::Training::default();
        self.max_temp_code = 0;
    }

    fn wck_lvl_is_high_at_reset(&self, pins: &PinsIn) -> bool {
        pins.wck_t == Some(true) || pins.wck_c == Some(false)
    }

    // ------------------------------------------------------------------------------------------------------------------ WCK edges

    fn edge(&mut self, t: u64, rising: bool, pins: &PinsIn) {
        if rising {
            self.ridx += 1;
        }
        let h = if rising { 2 * self.ridx } else { 2 * self.ridx + 1 };
        if rising {
            self.rise_t[self.ridx.rem_euclid(4) as usize] = t;
            self.rising(t, pins);
            self.rck.on_rising(t, self.ridx);
        }
        self.data_edge(h, rising, pins);
    }

    fn rising(&mut self, t: u64, pins: &PinsIn) {
        if let Some(lt) = self.last_rise_t {
            let period = t - lt;
            self.wck_period_ps = period;
            if self.retune_pending {
                self.retune(period);
            }
            if !matches!(self.st, St::Sleep | St::SrSleep) {
                self.wck_monitor(period);
            }
            if matches!(self.st, St::Init | St::CaTrain | St::AwaitCsp) && (period as i64) < crate::mutation::lit("init_wck_ps", 500) && !self.csp_seen && !self.init_wck_flag && self.first_wck_seen {
                self.init_wck_flag = true;
                self.viol(Rule::init_wck, None, None, format!("WCK period {period} ps during initialisation, fWCK must stay at or below 2 GHz"));
            }
        }
        self.last_rise_t = Some(t);
        match self.st {
            St::Init | St::CaTrain | St::AwaitCsp => {
                if !self.first_wck_seen {
                    self.first_wck_seen = true;
                    let lim = if self.cfg.options.init.tinit2_ps != 0 { self.cfg.options.init.tinit2_ps } else { 4_000_000_000 };
                    if self.st == St::Init && t - self.reset_rise < lim {
                        self.viol(Rule::tINIT2, None, None, format!("WCK started {} ps after RESET_n rose, min {lim} ps", t - self.reset_rise));
                    }
                }
                if self.st == St::Init {
                    self.init_wck_cnt += 1;
                    if self.init_wck_cnt >= 4 * crate::mutation::lit("tinit3_nck4", 100) {
                        self.st = St::CaTrain;
                        self.cat_ready_t = t + self.tm.tcate_ps as u64;
                        self.rck.async_start(true, t, crate::rck::Trig::Cate);
                        self.ca_cnt = 0;
                        self.low_run = 0;
                    }
                }
                self.ca_sample(t, pins);
            }
            St::Sleep | St::SrSleep => {}
            _ => {
                let sub = (self.ridx + self.off).rem_euclid(4) as usize;
                self.fb[sub] = pins.ca;
                if sub == 3 {
                    self.frame(t);
                }
            }
        }
    }

    /// CA handling of the states before the first CSP (§5.2, §6.4): training echo, CATX detection, CSP detection.
    fn ca_sample(&mut self, t: u64, pins: &PinsIn) {
        if self.st == St::CaTrain {
            let dq = pins.dq[10].bit();
            if dq.is_some() && self.dqe_prev.is_some() && dq != self.dqe_prev {
                self.dqe_change_t = t;
            }
            if dq.is_some() {
                self.dqe_prev = dq;
            }
        }
        let bits = match lvl_bits(&pins.ca) {
            Some(b) => b,
            None => {
                if self.st == St::CaTrain && self.dqe_change_t != 0 && t - self.dqe_change_t < self.tm.tdqe_post_ps as u64 {
                    self.viol(Rule::tDQE_POST, None, None, format!("CA unknown {} ps after DQE changed, tDQE_POST = {} ps", t - self.dqe_change_t, self.tm.tdqe_post_ps));
                } else if self.st != St::Init {
                    self.viol(Rule::x_ca, None, None, "CA level unknown during CA training / CSP".into());
                }
                [true; 5]
            }
        };
        match self.st {
            St::Init | St::CaTrain => {
                let idx = (self.ca_cnt % 4) as usize;
                if self.st == St::CaTrain {
                    if idx == 0 {
                        self.dqe_at0 = pins.dq[10] != Level::M1;
                    }
                    self.ca_hist[idx] = bits;
                    if idx == 3 {
                        let (a, b) = if self.dqe_at0 { (0, 1) } else { (2, 3) };
                        let mut lv = [Level::X; 10];
                        for k in 0..5 {
                            lv[2 * k] = Level::from_bit(self.ca_hist[a][k]);
                            lv[2 * k + 1] = Level::from_bit(self.ca_hist[b][k]);
                        }
                        let h_ready = 2 * self.ridx + 1 + 8 * self.cfg.profile.tadr_nck;
                        if t >= self.cat_ready_t {
                            self.ca_ret.push((h_ready, lv));
                        }
                    }
                }
                self.ca_cnt += 1;
                if bits == [false; 5] {
                    self.low_run += 1;
                    if self.low_run == crate::mutation::lit("catx_len", 16) && self.st == St::Init {
                        self.viol(Rule::tINIT3, None, None, format!("CATX complete after {} WCK cycles, WCK must be stable for tINIT3 = 100 nCK4 first", self.init_wck_cnt));
                    }
                } else {
                    if self.low_run >= crate::mutation::lit("catx_len", 16) {
                        self.catx_done(t);
                        self.csp_in_await(bits);
                    }
                    self.low_run = 0;
                }
            }
            St::AwaitCsp => self.csp_in_await(bits),
            _ => {}
        }
    }

    fn catx_done(&mut self, t: u64) {
        self.csp_fb_start(t);
        self.st = St::AwaitCsp;
        self.awaiting = Await::Catx;
        self.catx_ridx = self.ridx - 1;
        self.catx_t = t;
        self.csp_prog = 0;
        self.ca_ret_cur = None;
        self.ca_ret.clear();
        if self.rck.aon_wanted {
            self.rck.async_start(false, t, crate::rck::Trig::Catx);
        } else {
            self.rck.async_stop(t, Some(Rule::RCK_catx_stop), self.tm_pub.catx_stop_ps, self.tm.catx_stop_ps);
        }
    }

    /// One CA sample while only NOP2 and CSP are legal.
    fn csp_in_await(&mut self, bits: [bool; 5]) {
        const CSP0: [bool; 5] = [true, false, true, false, true];
        const HI: [bool; 5] = [true; 5];
        match self.csp_prog {
            0 => {
                if bits == CSP0 {
                    self.csp_prog = 1;
                    self.csp_start_ridx = self.ridx;
                    self.csp_start_t = self.t;
                    if let Some(tp) = self.capar_await_t.take() {
                        let lim = (self.mr.capar2err() as u64 + 2) * self.tck4() + crate::mutation::lit("tcapar2csp_add", 0) as u64;
                        if self.t.saturating_sub(tp) < lim {
                            self.viol(Rule::tCAPAR2CSP, Some("CSP"), None, format!("CSP {} ps after a CA parity error, tCAPAR2CSP = CAPAR2ERR + 2 tCK4 = {lim} ps", self.t.saturating_sub(tp)));
                        }
                    }
                    if let Some(f0) = self.csp_fail_t {
                        let lim = ((self.mr.capar2err() as i64 + 1) * self.tm.tck4_ps as i64).max(self.tm.tcsp_ack_post_ps) as u64;
                        if self.t.saturating_sub(f0) < lim || self.mr.caparblk() {
                            self.viol(Rule::CSP_retry, Some("CSP"), None, format!("CSP retry {} ps after the CSP with the parity error, limit max(CAPAR2ERR + 1 tCK4, tCSP_ACK_POST) = {lim} ps (CAPARBLK must be off)", self.t.saturating_sub(f0)));
                        }
                    }
                    let since = self.ridx - self.catx_ridx;
                    if self.awaiting == Await::Catx && since < 4 * self.tm.tcatx {
                        self.viol(Rule::tCATX, Some("CSP"), None, format!("CSP {since} WCK cycles after CATX, tCATX = {} nCK4", self.tm.tcatx));
                    }
                    if self.mr.ecs_on() && self.sleep_enter_srse {
                        let from = if self.awaiting == Await::Slx { Some(self.slx_start_t) } else if self.cat_after_srsleep { Some(self.catx_t) } else { None };
                        if let Some(f0) = from {
                            let lim = self.tm.tslx_ecs_ps as u64;
                            if self.t.saturating_sub(f0) < lim {
                                self.viol(Rule::tSLX_ECS, Some("CSP"), None, format!("CSP {} ps after the Self Refresh Sleep exit, tSLX_ECS = {lim} ps", self.t.saturating_sub(f0)));
                            }
                            self.ecs_ird_guard_until = self.t + self.tm.tcsp2ird_ecs_ps as u64;
                        }
                    }
                    if self.awaiting == Await::Slx {
                        let lim = self.tm.tcsp_pre as u64 * self.tck4();
                        let d = self.t - self.slx_exit_t;
                        if d < lim {
                            self.viol(Rule::tCSP_PRE, Some("CSP"), None, format!("CSP {d} ps after SLX, tCSP_PRE = {lim} ps"));
                        } else if self.freq_changed && d < lim + self.tm.tslxfc_ps as u64 {
                            self.viol(Rule::tSLXFC, Some("CSP"), None, format!("CSP {d} ps after SLX with a WCK frequency change, tSLXFC + tCSP_PRE = {} ps", lim + self.tm.tslxfc_ps as u64));
                        }
                    }
                } else if bits == [true, true, true, true, false] && self.mr.capar() {
                    // a NOP2 frame with a CA parity error while waiting for the CSP (§7.6 Figure 147): ERR -1 after CAPAR2ERR
                    let c = self.cyc();
                    self.err_push(c + self.mr.capar2err() as i64, Level::M1);
                    self.capar_await_t = Some(self.t);
                    self.events.push(Event::CaParity);
                    self.viol(Rule::capar_error, None, None, "CA parity error while waiting for the CSP (reported on ERR)".into());
                } else if bits != HI && !self.csp_phase_flag {
                    self.csp_phase_flag = true;
                    self.viol(Rule::csp_phase, None, None, format!("CA activity {bits:?} while only NOP2 / CSP is legal"));
                }
            }
            n => {
                if n == 3 && bits == [true, true, true, true, false] && self.mr.capar() {
                    // CSP with a CA parity error (§7.6, Figure 146): not recognised, ERR = -1 after CAPAR2ERR; with CAPARBLK the device enters CA training itself
                    self.csp_prog = 0;
                    self.csp_fail_t = Some(self.csp_start_t);
                    let c = self.cyc();
                    self.err_push(c + self.mr.capar2err() as i64, Level::M1);
                    self.events.push(Event::CaParity);
                    self.viol(Rule::capar_error, Some("CSP"), None, "CA parity error in the CSP command (reported on ERR; the CSP is not recognised)".into());
                    if self.mr.caparblk() {
                        self.st = St::CaTrain;
                        self.cat_ready_t = self.t + self.tm.tcate_ps as u64;
                        self.ca_cnt = 0;
                        self.low_run = 0;
                    }
                    return;
                }
                if bits != HI {
                    self.viol(Rule::csp_phase, Some("CSP"), None, "CSP must be followed by three all-high CA cycles".into());
                    self.csp_prog = 0;
                    return;
                }
                if n == 3 {
                    self.csp_done();
                } else {
                    self.csp_prog += 1;
                }
            }
        }
    }

    fn csp_done(&mut self) {
        if self.mr.csp_fb() {
            // the CSP was decoded: ERR returns to +1 tCSP_ACK_POST after it (§7.6)
            self.csp_fb_until = Some(self.csp_start_t + self.tm.tcsp_ack_post_ps as u64);
        }
        self.csp_fail_t = None;
        self.vrange_ref = self.mr.r[12] & 0xf; // the supply range of the stable operation after this CSP (DVS reference)
        let s = self.csp_start_ridx;
        self.off = (-s).rem_euclid(4);
        self.st = if self.resume_sr { St::Sr } else { St::Normal };
        self.csp_seen = true;
        self.csp_prog = 0;
        self.csp_phase_flag = false;
        self.last_k = [[None; 16]; NK];
        self.quiet_until = NEG;
        self.nop_until = NEG;
        self.dec.clear();
        self.last_col_cnop = true;
        self.csp_cyc = self.cyc();
        self.last_ref_c = self.csp_cyc;
        self.ref_flagged = false;
        self.blocked = false;
        self.fifo_w = 0;
        self.fifo_r = 0;
        self.fifo.clear();
        self.wr_q.clear();
        self.rd_q.clear();
        if self.log_cmds {
            self.cmd_log.push((self.csp_cyc, "CSP"));
        }
    }

    fn sleep_exit(&mut self, t: u64, pins: &PinsIn) {
        match pins.ca[0].bit() {
            Some(false) => {
                if self.slx_low_since.is_none() {
                    self.slx_low_since = Some(t);
                }
            }
            Some(true) => {
                if let Some(s) = self.slx_low_since.take() {
                    if self.hibernate_exit_pulse(s, t) {
                        return;
                    }
                    let lim = self.tm.tslx as u64 * self.tck4();
                    if t - s < lim {
                        self.viol(Rule::tSLX, None, None, format!("CA0 low for {} ps, tSLX = {lim} ps", t - s));
                    }
                    let min = self.tm.tsleep as u64 * self.tck4();
                    if self.st == St::SrSleep {
                        let m = self.tm.tsrfslp_ps as u64;
                        if s - self.sleep_enter_t < m {
                            self.viol(Rule::tSRFSLP, None, None, format!("self refresh sleep exit {} ps after entry, tSRFSLP = {m} ps", s - self.sleep_enter_t));
                        }
                    } else if s - self.sleep_enter_t < min {
                        self.viol(Rule::tSLEEP, None, None, format!("sleep exit {} ps after entry, tSLEEP = {min} ps", s - self.sleep_enter_t));
                    }
                    self.sleep_exit_state(s, t);
                    self.slx_start_t = s;
                    if self.st == St::SrSleep {
                        self.ecs_background(s);
                        self.raa_sr_exit(s);
                    }
                    self.last_refab_t = t;
                    let slx2cat = if self.st == St::SrSleep { self.mr.srslx2cat() } else { self.mr.slx2cat() };
                    self.slx_exit_t = t;
                    if !slx2cat {
                        self.csp_fb_start(t);
                    }
                    self.awaiting = Await::Slx;
                    self.csp_prog = 0;
                    self.csp_phase_flag = false;
                    self.wck_lvl = None;
                    self.cat_after_srsleep = slx2cat && self.sleep_enter_srse;
                    // §6.15 (p.211): the device returns to Self Refresh with TR = H after a Self Refresh Sleep exit (SRX and tXS follow), to bank idle after a Sleep exit
                    self.resume_sr = self.sleep_enter_srse;
                    self.sr_tr = true;
                    if slx2cat {
                        self.rck.async_start(true, t, crate::rck::Trig::SlxCat);
                        self.cat_ready_t = t + self.tm.tslx_cat_ps as u64 + self.cat_ready_ext;
                        self.st = St::CaTrain;
                        self.ca_cnt = 0;
                        self.low_run = 0;
                    } else {
                        self.st = St::AwaitCsp;
                        if self.rck.aon_wanted {
                            self.rck.async_start(false, t, crate::rck::Trig::Slx);
                        }
                    }
                }
            }
            None => {}
        }
    }

    // ------------------------------------------------------------------------------------------------------------------ data pins

    fn data_edge(&mut self, h: i64, _rising: bool, pins: &PinsIn) {
        // write capture
        let mut done: Vec<WrWin> = Vec::new();
        let mut i = 0;
        while i < self.wr_q.len() {
            let u = h - self.wr_q[i].h0;
            let n = self.wr_q[i].ui.len() as i64;
            if (0..n).contains(&u) {
                self.wr_q[i].ui[u as usize] = pins.dq;
            }
            if u >= n - 1 {
                done.push(self.wr_q.remove(i));
            } else {
                i += 1;
            }
        }
        for w in done {
            self.finish_write(w);
        }
        // outputs
        let mut o = PinsOut::default();
        let mut oe: u16 = 0;
        let mut dq = [Level::X; 11];
        if let Some(r) = self.ca_ret.iter().filter(|r| r.0 <= h).max_by_key(|r| r.0) {
            self.ca_ret_cur = Some(r.1);
        }
        self.ca_ret.retain(|r| r.0 > h);
        if self.st == St::CaTrain {
            if let Some(l) = self.ca_ret_cur {
                for p in 0..10 {
                    dq[p] = l[p];
                    oe |= 1 << p;
                }
            }
        }
        let dqmap = self.mr.dq_map();
        if dqmap & 0x10 != 0 && self.mr.is_written(29) {
            for p in 0..10 {
                dq[p] = if p as u8 == dqmap & 0xf { Level::M1 } else { Level::P1 };
                oe |= 1 << p;
            }
        }
        let mut keep = VecDeque::new();
        while let Some(b) = self.rd_q.pop_front() {
            let n = b.ui.len() as i64;
            let u = h - b.h0;
            for p in 0..10 {
                if (0..n).contains(&u) {
                    dq[p] = b.ui[u as usize][p];
                    oe |= 1 << p;
                }
            }
            let ue = h - b.h0 - b.dqe_delay;
            if (0..n).contains(&ue) && !b.dqe_hz {
                dq[10] = b.ui[ue as usize][10];
                oe |= 1 << 10;
            }
            if h < b.h0 + n + b.dqe_delay + 1 {
                keep.push_back(b);
            }
        }
        self.rd_q = keep;
        o.dq = dq;
        o.dq_oe = oe;
        // ERR (PAM3 pin, +1 idle, 1 nCK4 pulses, §2.11 Table 12)
        if self.csp_seen && !matches!(self.st, St::Sleep | St::SrSleep) && (self.err_features() || h < self.err_until_h) {
            o.err_oe = true;
            o.err = Level::P1;
            if let Some(from) = self.csp_fb_from {
                let ps = self.t;
                if ps >= from && self.csp_fb_until.is_none_or(|u| ps < u) {
                    o.err = Level::Z0;
                }
            }
            let c_h = h.div_euclid(8);
            let _ = c_h;
            for &(h0, l) in &self.err_q {
                if (h0..h0 + 8).contains(&h) {
                    o.err = l;
                }
            }
            self.err_q.retain(|e| e.0 + 8 > h);
        }
        self.out = o;
    }

    fn finish_write(&mut self, w: WrWin) {
        let name = if w.kind == WrKind::Wr { "WR" } else { "WRTR" };
        if w.kind == WrKind::Wrtr {
            // WRTR in FIFO mode: the burst goes into the read FIFO (§5.4.3.2), bit pair per symbol (defined here)
            let mut e = [0u16; 32];
            for (u, ui) in w.ui.iter().enumerate() {
                for (p, l) in ui.iter().enumerate() {
                    match self.mr.pam3() {
                        true => match l.code2() {
                            Some(c) => {
                                e[2 * u] |= ((c & 1) as u16) << p;
                                e[2 * u + 1] |= ((c >> 1) as u16) << p;
                            }
                            None => self.viol(Rule::x_data, Some(name), None, format!("WRTR symbol of pin {p} UI {u} is unknown")),
                        },
                        false => match l.bit() {
                            Some(b) => e[u] |= (b as u16) << p,
                            None => self.viol(Rule::x_data, Some(name), None, format!("WRTR beat of pin {p} UI {u} is unknown")),
                        },
                    }
                }
            }
            if !w.bad && !self.mr.dt_lfsr() {
                self.fifo_push(e);
            }
            if let Some(exp) = w.exp {
                let (pam3, eye, dual) = (self.mr.pam3(), self.mr.dt_eye_mask(), self.mr.lfsr_dual());
                for p in 0..11 {
                    if !pam3 && (p == 8 || p == 9) {
                        continue; // DQ[9:8] are disabled in NRZ mode (§5.4.1.6)
                    }
                    let rx: Vec<Level> = w.ui.iter().map(|ui| ui[p]).collect();
                    self.lf.count(p, exp[p], &rx, pam3, eye, dual);
                }
            }
            return;
        }
        let pam3 = self.mr.pam3();
        let mut cell = Cell { data: [0; 8], x: false, psn: false, flips: 0 };
        let mut crc_err = false;
        let mut dpp_err = false;
        if pam3 {
            let mut wire: Pam3Wire = [[Level::X; PAM3_UI]; 11];
            let mut unk = false;
            for (u, ui) in w.ui.iter().enumerate() {
                for p in 0..11 {
                    wire[p][u] = ui[p];
                    unk |= ui[p] == Level::X;
                }
            }
            let dx = if self.mr.dpp() { Some(decode_pam3_dpp(&wire)) } else { None };
            let rx = match &dx {
                Some(d) => d.rx.clone(),
                None => decode_pam3(&wire),
            };
            if unk {
                self.viol(Rule::x_data, Some(name), Some(w.bank), "write burst has unknown symbols".into());
                cell.x = true;
            } else if !rx.data_ok {
                self.viol(Rule::wr_data_enc, Some(name), Some(w.bank), "write burst is not made of 11b7S / 3b2S codewords".into());
                cell.x = true;
            } else {
                cell.data = rx.data;
                let mut d = cell.data;
                scramble(&mut d, u32::from_le_bytes(self.scr));
                cell.data = d;
            }
            if let Some(d) = &dx {
                if d.sev == Some(true) {
                    self.viol(Rule::wr_data_enc, Some(name), Some(w.bank), "severity symbol on a write burst".into());
                }
                cell.psn = d.psn && self.mr.poison();
                if !cell.x && !unk {
                    let mut raw = rx.data;
                    scramble(&mut raw, u32::from_le_bytes(self.scr));
                    if d.parity != Some(dpp_parity(&raw, d.psn, true)) && d.sev != Some(true) {
                        dpp_err = true;
                    }
                }
            } else if let Some(md) = rx.md {
                if md.sev {
                    self.viol(Rule::wr_data_enc, Some(name), Some(w.bank), "severity symbol on a write burst".into());
                }
                cell.psn = md.psn && self.mr.poison();
            }
            if self.mr.wrcrc() && !unk && !rx.crc_ok() {
                crc_err = true;
            }
        } else {
            let mut nw = NrzWire { dq: [[Level::X; NRZ_BEATS]; 8], dqe: [Level::X; NRZ_BEATS] };
            let mut unk = false;
            for (u, ui) in w.ui.iter().enumerate().take(NRZ_BEATS) {
                for p in 0..8 {
                    nw.dq[p][u] = ui[p];
                    unk |= ui[p] == Level::X;
                }
                nw.dqe[u] = ui[10];
                unk |= ui[10] == Level::X;
            }
            let dx = if self.mr.dpp() { Some(decode_nrz_dpp(&nw)) } else { None };
            let rx = match &dx {
                Some(d) => d.rx.clone(),
                None => decode_nrz(&nw),
            };
            if unk || !rx.data_ok {
                self.viol(Rule::x_data, Some(name), Some(w.bank), "NRZ write burst has unknown beats".into());
                cell.x = true;
            } else {
                cell.data = rx.data;
                let mut d = cell.data;
                scramble(&mut d, u32::from_le_bytes(self.scr));
                cell.data = d;
                if let Some(d) = &dx {
                    cell.psn = d.psn == Some(true) && self.mr.poison();
                    if d.sev == Some(true) {
                        self.viol(Rule::wr_data_enc, Some(name), Some(w.bank), "severity beat on a write burst".into());
                    } else if d.parity != Some(dpp_parity(&cell.data, d.psn == Some(true), false)) {
                        dpp_err = true;
                    }
                }
            }
            if self.mr.wrcrc() && !unk && !rx.crc_ok() {
                crc_err = true;
            }
        }
        if dpp_err && !crc_err {
            // the ERR code of a write DPP parity error is the one of a write CRC error (Table 132), IRA 15 DQ7 tells them apart
            cell.x = true;
            self.dpp_flag = true;
            self.events.push(Event::DppParity);
            self.viol(Rule::dpp_error, Some(name), Some(w.bank), "write DPP parity mismatch (reported on ERR)".into());
            let l2e = self.mr.wrcrc2err(self.cfg.options.ext_wrcrc2err) as i64;
            self.err_push(w.cmd_c + l2e, Level::Z0);
        }
        if crc_err {
            cell.x = true;
            self.events.push(Event::WriteCrc);
            self.viol(Rule::crc_error, Some(name), Some(w.bank), "write CRC mismatch (reported on ERR)".into());
            let l2e = self.mr.wrcrc2err(self.cfg.options.ext_wrcrc2err) as i64;
            self.err_push(w.cmd_c + l2e, Level::Z0);
        }
        if w.bad {
            cell.x = true;
        }
        if self.mr.ecc_tm() && w.kind == WrKind::Wr {
            // ECC engine test mode: the core is not accessed; the burst is the error vector (§7.3)
            if !cell.x && !w.bad {
                let mut d = cell.data;
                scramble(&mut d, u32::from_le_bytes(self.scr)); // back to the wire data
                if self.ecc_pend.is_some() {
                    self.viol(Rule::ecctm_seq, Some(name), Some(w.bank), "WR in the ECC engine test mode without the RD of the previous WR (a single WR is followed by a single RD)".into());
                }
                self.ecc_pend = Some((w.bank, w.col, d));
            }
            return;
        }
        let absent = !self.cfg.density.row_exists(w.row);
        if !absent {
            if let Some(i) = self.pending_inject.iter().position(|e| (e.0, e.1, e.2) == (w.bank, w.row, w.col)) {
                let e = self.pending_inject.remove(i);
                cell.flips = cell.flips.saturating_add(e.3);
            }
            self.mem.put(w.bank, w.row, w.col, cell);
        }
    }

    fn err_push(&mut self, c: i64, l: Level) {
        let h0 = self.h_start(c);
        self.err_q.push((h0, l));
    }

    fn fifo_push(&mut self, e: [u16; 32]) {
        if self.fifo.len() < Self::FIFO_DEPTH {
            self.fifo.push(e);
        } else {
            let i = self.fifo_w % Self::FIFO_DEPTH;
            self.fifo[i] = e;
        }
        self.fifo_w += 1;
    }

    // ------------------------------------------------------------------------------------------------------------------ frames

    fn lat(&self) -> Lat {
        let m = &self.mr;
        let t = &self.tm;
        let w = |n: u8| m.is_written(n);
        let mut l = Lat {
            rl: if w(1) { m.rl() as i64 } else { t.rl_min as i64 },
            dqerl: if w(1) { m.dqerl() as i64 } else { 0 },
            wl: if w(2) { m.wl() as i64 } else { t.wl_min as i64 },
            bl8: if m.pam3() { 2 } else { 4 },
            wrcrc2err: if w(2) { m.wrcrc2err(self.cfg.options.ext_wrcrc2err) as i64 } else { t.wrcrc2err_min as i64 },
            ras: if w(3) { m.ras() as i64 } else { t.tras_min },
            wr: if w(4) { m.wr() as i64 } else { t.twr },
            rtpsb: if w(4) { m.rtpsb(self.cfg.options.ext_rtpsb) as i64 } else { t.trtpsb },
            rcken: 0,
            rck_ls: m.rck_ls() as i64,
            rckstop_lat: 0,
        };
        // explicit CAPARBLK_LAT adds to the RCK enable and stop latencies (§6.9 p.168-169)
        let cabl = if m.caparblk() && m.caparblk_explicit() { m.caparblk_lat() as i64 } else { 0 };
        l.rcken = if w(9) { m.rcken() as i64 } else { t.rl_min as i64 } + cabl;
        l.rckstop_lat = if w(9) { m.rckstop_lat() as i64 } else { 10 } + cabl;
        crate::mutation::lat(&mut l);
        l
    }

    fn frame(&mut self, t: u64) {
        let c = self.cyc();
        self.advance(c);
        let cabi_en = self.mr.cabi_en();
        let raw = match frame_bits(&self.fb) {
            Some(b) => b,
            None => {
                self.viol(Rule::x_ca, None, None, "CA level unknown in a command frame".into());
                self.dec.clear();
                return;
            }
        };
        let l = uninvert(&self.fb, cabi_en).map(|x| x.0).unwrap();
        if self.mr.capar() && !parity_ok(&raw) {
            self.events.push(Event::CaParity);
            self.viol(Rule::capar_error, None, None, "CA parity error (reported on ERR)".into());
            let lat = self.mr.capar2err() as i64;
            self.err_push(c + lat, Level::M1);
            self.dec.clear();
            self.last_col_cnop = true;
            if self.mr.caparblk() {
                self.blocked = true;
                self.blocked_c = c;
            }
            return;
        }
        let (rs, cs) = self.dec.frame(&l);
        if matches!(rs, Slot::Illegal) {
            self.viol(Rule::cmd_illegal, None, None, "row bus encoding is not in Table 75".into());
        }
        if matches!(cs, Slot::Illegal) {
            self.viol(Rule::cmd_illegal, None, None, "column bus encoding is not in Table 75".into());
        }
        let row = if let Slot::Cmd(r) = rs { Some(r) } else { None };
        let col = if let Slot::Cmd(x) = cs { Some(x) } else { None };
        // pairing (Table 75): MRS, LDFF, PDE, SLE, SRE, SRSE, PDX, CATE need CNOP on the column bus
        let col_is_cnop = matches!(cs, Slot::Cmd(ColCmd::Cnop { .. }));
        if let Some(r) = row {
            if r.needs_cnop() {
                let first_ok = !matches!(r, RowCmd::Mrs { .. } | RowCmd::Ldff { .. }) || self.last_col_cnop;
                if !(col_is_cnop && first_ok) {
                    self.viol(Rule::cmd_pair, Some(r.name()), None, "this row command needs CNOP1 / CNOP2 on the column bus".into());
                }
            }
        }
        self.last_col_cnop = col_is_cnop || matches!(cs, Slot::First if false);
        if matches!(cs, Slot::First) {
            self.last_col_cnop = false;
        }
        if self.blocked {
            if let Some(RowCmd::Cate) = row {
                if c - self.blocked_c < self.capar_unlock() {
                    self.viol(Rule::tCAPAR_UNLOCK, Some("CATE"), None, format!("CATE {} nCK4 after the parity error, tCAPAR_UNLOCK = {}", c - self.blocked_c, self.capar_unlock()));
                }
                self.blocked = false;
            } else if row.map(|r| !matches!(r, RowCmd::Nop)).unwrap_or(false) || col.map(|x| !matches!(x, ColCmd::Cnop { .. })).unwrap_or(false) {
                self.viol(Rule::capar_blocked, None, None, "command while the channel is blocked after a CA parity error".into());
                return;
            }
        }
        let any = row.map(|r| !matches!(r, RowCmd::Nop)).unwrap_or(false) || col.map(|x| !matches!(x, ColCmd::Cnop { .. })).unwrap_or(false);
        if any && c < self.nop_until {
            self.viol(Rule::tCPDED, None, None, format!("command {} nCK4 after SRE / SLE / SRSE, only NOP2 is allowed for tCPDED = {}", c - (self.nop_until - self.cpded()), self.cpded()));
        }
        self.hppr_observe(row, col, c);
        self.ecctm_observe(row, col);
        if let Some(r) = row {
            self.row_cmd(t, c, r);
        }
        if let Some(x) = col {
            self.col_cmd(t, c, x);
        }
    }

    fn capar_unlock(&self) -> i64 {
        let drfm = self.mr.drfm();
        let b = if drfm { self.tm.tdrfm_per_brc * self.mr.brc() as i64 / 2 } else { self.tm.trfcab };
        b + self.tm.trp
    }
    fn cpded(&self) -> i64 {
        let c2e = self.mr.capar2err() as i64;
        (c2e + crate::mutation::lit("cpded_add", 2)).max(crate::mutation::lit("cpded_min", 10))
    }

    /// Per-frame bookkeeping: auto precharge, tRAS(max), the refresh deadline.
    fn advance(&mut self, c: i64) {
        for b in 0..16 {
            if let Some(at) = self.banks[b].ap_at {
                if c >= at {
                    self.banks[b].ap_at = None;
                    self.banks[b].row = None;
                    self.last_k[K::Pre as usize][b] = Some((at, true));
                }
            }
            if self.banks[b].row.is_some() && !self.banks[b].tras_flagged && c - self.banks[b].act_c > self.tm.tras_max {
                self.banks[b].tras_flagged = true;
                self.viol(Rule::tRAS_max, None, Some(b as u8), format!("bank open for {} nCK4, max {} (9 x tREFI)", c - self.banks[b].act_c, self.tm.tras_max));
            }
        }
        if matches!(self.st, St::Normal) && !self.abref_flagged && self.mr.field(5, 8, 7) != 3 && self.hppr.phase == crate::mgmt::HpprPhase::Idle {
            let lim = (1_000_000_000i64 + crate::mutation::lit("tabref_add", 0) * self.tm.tck4_ps as i64) as u64;
            if self.t.saturating_sub(self.last_refab_t) > lim {
                self.abref_flagged = true;
                self.viol(Rule::tABREF, None, None, format!("{} ps without a REFab, tABREF = {lim} ps (auto-calibration updates)", self.t - self.last_refab_t));
            }
        }
        if matches!(self.st, St::Normal) && self.mr.ecs_on() && !self.ecs_flagged {
            let lim = (9 * self.tm.tecsint_ps + crate::mutation::lit("tecsint_add", 0) * self.tm.tck4_ps as i64) as u64;
            if self.t.saturating_sub(self.ecs_credit_t) > lim {
                self.ecs_flagged = true;
                self.viol(Rule::tECSint, None, None, format!("{} ps without a REFab with TR = L, 9 x tECSint = {lim} ps", self.t - self.ecs_credit_t));
            }
        }
        // during hPPR the array is not refreshed (§7.7.1 Figure 153 note 3): no refresh deadline until the next RESET_n
        if matches!(self.st, St::Normal) && !self.ref_flagged && self.hppr.phase == crate::mgmt::HpprPhase::Idle && c - self.last_ref_c > crate::mutation::lit("postpone_n", 9) * self.tm.tref_i {
            self.ref_flagged = true;
            self.viol(Rule::tREFI_postpone, None, None, format!("{} nCK4 since the last refresh, max 9 x tREFI = {}", c - self.last_ref_c, 9 * self.tm.tref_i));
        }
    }

    // ------------------------------------------------------------------------------------------------------------------ checks

    /// Run the delay matrix for `next` at cycle `c`; returns true when a rule fired.
    fn check(&mut self, c: i64, next: K, bank: Option<u8>) -> bool {
        let lat = self.lat();
        let mut seen: Vec<Rule> = Vec::new();
        let mut found = Vec::new();
        for &pk in K::ALL.iter() {
            for b in 0..16usize {
                if let Some((pc, tr)) = self.last_k[pk as usize][b] {
                    let same = (pk.has_bank() && next.has_bank() && bank == Some(b as u8)) || (pk == K::Ird && next == K::Ird && self.ird_same);
                    let mut g = gaps(pk, tr, next, same, &self.tm, &lat);
                    if pk == K::Refab && next == K::Pde && !tr && self.mr.ecs_on() {
                        // REFab with TR = L and Auto ECS on: the ECS operation needs tREF_ECS_PDE before the power-down entry (Table 150)
                        g.push((Rule::tREFPDE, self.tm.tref_ecs_pde));
                    }
                    for (rule, lim) in g {
                        let lim = lim + crate::mutation::rule_delta(rule);
                        if c - pc < lim && !seen.contains(&rule) {
                            seen.push(rule);
                            found.push((rule, c - pc, lim, pk, b));
                        }
                    }
                }
            }
        }
        let bad = !found.is_empty();
        for (rule, d, lim, pk, b) in found {
            let bk = if next.has_bank() { bank } else { None };
            let _ = b;
            self.viol(rule, Some(next.name()), bk, format!("{} {} nCK4 after {}, min {}", next.name(), d, pk.name(), lim));
        }
        bad
    }

    fn record(&mut self, c: i64, k: K, bank: Option<u8>, tr: bool) {
        self.last_k[k as usize][bank.unwrap_or(0) as usize] = Some((c, tr));
        if self.log_cmds {
            self.cmd_log.push((c, k.name()));
        }
    }

    /// Checks common to every command: the quiet windows after power-down / self refresh exit and CSP, MR12 vs the running WCK.
    fn common(&mut self, c: i64, name: &'static str) -> bool {
        let mut bad = false;
        if c - self.csp_cyc < self.tm.tcsp_post {
            self.viol(Rule::tCSP_POST, Some(name), None, format!("{name} {} nCK4 after CSP, tCSP_POST = {}", c - self.csp_cyc, self.tm.tcsp_post));
            bad = true;
        }
        if c < self.mod15_until {
            self.viol(Rule::tMOD15, Some(name), None, format!("{name} {} nCK4 after the MRS to MR15 (CAPAR fields), tMOD15 = 2 x tMOD", self.tm.tmod * 2 - (self.mod15_until - c)));
            bad = true;
        }
        if c < self.modrck_until {
            self.viol(Rule::tMODRCK, Some(name), None, format!("{name} before tMODRCK = {} nCK4 after the RCKMODE change (MR9)", self.tm.tmodrck));
            bad = true;
        }
        if c < self.quiet_until {
            let r = self.quiet_rule;
            self.viol(r, Some(name), None, format!("{name} before {} elapsed", r.name()));
            bad = true;
        }
        bad
    }

    /// MR12 OP[8:4] against the WCK the channel runs at (the measured period; the configured one before WCK was measured). The power-up default 0 names any rate at or below fWCKNRZ.
    fn mr_wck_check(&mut self, name: &'static str) {
        let cur = self.cfg.twck_ps as u64;
        // a measured period within the WCK monitor's tolerance of the configured one is the configured rate (a bench period is not an exact multiple, and may fall in the next MR12 range)
        let p = if self.wck_period_ps != 0 && self.wck_period_ps <= 5000 && self.wck_period_ps.abs_diff(cur) > cur / crate::mutation::lit("fchange_div", 32) as u64 { self.wck_period_ps } else { cur };
        let code = self.mr.wck_freq_code();
        let want = crate::profile::mr12_code_of(p as u32);
        // the power-up default 0 also covers a clock slower than the 200 MHz minimum (reported by the hPPR / init rules), never a clock above fWCKNRZ
        let slow = self.wck_period_ps >= 500;
        if code != want && !(code == 0 && (p >= 500 || slow)) {
            self.viol(Rule::mr_wck, Some(name), None, format!("MR12 WCK frequency code {code} but the running fWCK {:.0} MHz needs {want}", 1_000_000.0 / p as f64));
        }
    }

    // ------------------------------------------------------------------------------------------------------------------ row bus

    fn row_cmd(&mut self, t: u64, c: i64, r: RowCmd) {
        if matches!(r, RowCmd::Nop) {
            return;
        }
        let name = r.name();
        match self.st {
            St::Pd => {
                if r == RowCmd::PdxSrx {
                    self.pdx(c);
                } else {
                    self.viol(Rule::state, Some(name), None, "only PDX is legal in power-down".into());
                }
                return;
            }
            St::Sr => {
                if matches!(r, RowCmd::Mrs { .. } | RowCmd::Ldff { .. }) {
                    // Table 103: MRS and data training in Self Refresh only with TR = H; they run like in bank idle (no bank is open)
                    if !self.sr_tr {
                        self.viol(Rule::SR_tr, Some(name), None, format!("{name} in Self Refresh entered with TR = L (MRS, IRD, RCK and data training need TR = H)"));
                        return;
                    }
                } else if matches!(r, RowCmd::Cate) {
                    // CATE regardless of TR: the CSP after the CATX returns the channel to Self Refresh (Table 103 note 3)
                } else if r == RowCmd::PdxSrx {
                    self.srx(c);
                    return;
                } else if r == RowCmd::Sle {
                    // Sleep entry from Self Refresh: Self Refresh Sleep (Table 103), Hibernate Self Refresh Sleep when MR8 OP11 is set (§6.15.1); the SRE gives no tREFabSLE here
                    self.record(c, K::Sle, None, false);
                    self.nop_until = c + 1 + self.cpded();
                    self.st = St::SrSleep;
                    self.sleep_enter_t = t;
                    self.sleep_enter_srse = true;
                    self.sleep_entry_state(true);
                    let nom = (self.mr.capar2err() as i64 + 2).max(10) * self.tm_pub.tck4_ps as i64;
                    self.rck.async_stop(t, Some(Rule::RCK_sleep), nom, self.cpded() * self.tck4() as i64);
                    self.slx_low_since = None;
                    return;
                } else {
                    self.viol(Rule::state, Some(name), None, "only MRS, data training, CATE, SLE and SRX are legal in self refresh".into());
                    return;
                }
            }
            St::Sleep | St::SrSleep => {
                self.viol(Rule::state, Some(name), None, "no command is legal in sleep (exit with CA0)".into());
                return;
            }
            _ => {}
        }
        let mut bad = self.common(c, name);
        match r {
            RowCmd::Nop => {}
            RowCmd::Act { bank, row } => {
                self.mr_wck_check(name);
                bad |= self.check(c, K::Act, Some(bank));
                let b = bank as usize;
                if self.banks[b].row.is_some() || self.banks[b].ap_at.is_some() {
                    self.viol(Rule::state, Some(name), Some(bank), "ACT to a bank that is not idle".into());
                    return;
                }
                if row >= (1 << self.cfg.density.row_bits()) {
                    self.viol(Rule::state, Some(name), Some(bank), format!("row {row:#x} is outside the row address range"));
                    bad = true;
                }
                self.banks[b] = Bank { row: Some(row), absent: !self.cfg.density.row_exists(row), act_c: c, ap_at: None, tras_flagged: false };
                self.raa_act(bank, name);
                self.drfm_busy_check(c, name);
                let _ = bad;
                self.record(c, K::Act, Some(bank), false);
            }
            RowCmd::Prepb { bank, drfm } => {
                self.check(c, K::Pre, Some(bank));
                // DRFM enabled and the DRFM bit 0B: the row address of the open row is sampled for a later DRFMpb (§6.13.2)
                if self.mr.drfm() && !drfm {
                    if let Some(r) = self.banks[bank as usize].row {
                        self.drfm_row[bank as usize] = Some(r);
                    }
                }
                self.banks[bank as usize].row = None;
                self.banks[bank as usize].ap_at = None;
                self.record(c, K::Pre, Some(bank), false);
            }
            RowCmd::Preab => {
                self.check(c, K::Preab, None);
                for b in 0..16 {
                    self.banks[b].row = None;
                    self.banks[b].ap_at = None;
                }
                self.record(c, K::Preab, None, false);
            }
            RowCmd::Refpb { bank } | RowCmd::Rfmpb { bank, .. } => {
                let k = if matches!(r, RowCmd::Refpb { .. }) { K::Refpb } else { K::Rfmpb };
                if k == K::Rfmpb && self.rfm_params().is_none() {
                    return; // a device that does not require RFM executes RFMpb as RNOP (§6.13)
                }
                self.check(c, k, Some(bank));
                self.drfm_busy_check(c, name);
                let directed = matches!(r, RowCmd::Rfmpb { drfm: false, .. }) && self.mr.drfm();
                let directed_rec = self.raa_refresh(k == K::Rfmpb, Some(bank), directed, c);
                let b = bank as usize;
                if self.banks[b].row.is_some() || self.banks[b].ap_at.is_some() {
                    self.viol(Rule::state, Some(name), Some(bank), "per-bank refresh needs the bank idle".into());
                }
                if k == K::Refpb {
                    if self.refpb_done >> b & 1 != 0 {
                        self.viol(Rule::refpb_order, Some(name), Some(bank), "bank already refreshed in this REFpb set".into());
                    }
                    self.refpb_done |= 1 << b;
                    if self.refpb_done == 0xffff {
                        self.refpb_done = 0;
                        self.last_ref_c = c;
                        self.ref_flagged = false;
                    }
                }
                self.record(c, k, Some(bank), directed_rec);
            }
            RowCmd::Refab { tr } | RowCmd::Sre { tr } => {
                let sre = matches!(r, RowCmd::Sre { .. });
                self.check(c, K::Refab, None);
                self.drfm_busy_check(c, name);
                if self.banks.iter().any(|b| b.row.is_some() || b.ap_at.is_some()) {
                    self.viol(Rule::state, Some(name), None, format!("{name} needs all banks precharged"));
                }
                if !sre {
                    self.raa_refresh(false, None, false, c);
                    self.last_refab_t = self.t;
                    self.abref_flagged = false;
                } else {
                    self.sr_raa_t = Some(self.t);
                }
                self.refpb_done = 0;
                self.last_ref_c = c;
                self.ref_flagged = false;
                if !sre {
                    self.record(c, K::Refab, None, tr);
                }
                if self.mr.ecs_on() && !tr {
                    if sre {
                        self.sr_ecs_t = Some(self.t);
                    } else {
                        self.ecs_ops(1);
                        self.ecs_credit_t = self.t;
                        self.ecs_flagged = false;
                    }
                }
                if sre {
                    self.st = St::Sr;
                    self.sr_tr = tr;
                    self.resume_sr = false;
                    self.sr_enter_c = c;
                    self.sr_enter_t = t;
                    self.nop_until = c + 1 + self.cpded();
                }
            }
            RowCmd::Rfmab => {
                if self.rfm_params().is_none() {
                    return;
                }
                self.check(c, K::Rfmab, None);
                self.drfm_busy_check(c, name);
                self.raa_refresh(true, None, false, c);
                if self.banks.iter().any(|b| b.row.is_some() || b.ap_at.is_some()) {
                    self.viol(Rule::state, Some(name), None, "RFMab needs all banks precharged".into());
                }
                self.record(c, K::Rfmab, None, false);
            }
            RowCmd::Mrs { mr, op } => self.mrs(c, mr, op),
            RowCmd::Ldff { b, d } => {
                self.check(c, K::Ldff, None);
                if self.st == St::Sr {
                    self.sre_delay(c, name, Rule::tSRE2LDFF, self.tm.tsre2ldff);
                } else if !self.banks.iter().any(|x| x.row.is_some()) {
                    self.viol(Rule::train_seq, Some(name), None, "LDFF needs an open bank (§5.4)".into());
                }
                if self.mr.dt_lfsr() {
                    self.viol(Rule::lfsr_mode, Some(name), None, "LDFF is not allowed with DT_LFSR = 1 (MR23 OP0)".into());
                } else {
                    self.fifo_cur[b as usize & 31] = d & 0x7ff;
                    if b == 31 {
                        let e = self.fifo_cur;
                        self.fifo_push(e);
                    }
                }
                self.record(c, K::Ldff, None, false);
            }
            RowCmd::Pde => {
                self.check(c, K::Pde, None);
                self.st = St::Pd;
                self.pd_enter_c = c;
                self.record(c, K::Pde, None, false);
            }
            RowCmd::Sle | RowCmd::Srse => {
                let srse = r == RowCmd::Srse;
                self.check(c, K::Sle, None);
                if self.banks.iter().any(|b| b.row.is_some() || b.ap_at.is_some()) {
                    self.viol(Rule::state, Some(name), None, format!("{name} needs all banks precharged"));
                }
                self.record(c, K::Sle, None, false);
                self.nop_until = c + 1 + self.cpded();
                self.st = if srse { St::SrSleep } else { St::Sleep };
                if srse {
                    self.sr_enter_c = c;
                    self.sr_enter_t = t;
                }
                self.sleep_enter_t = t;
                self.sleep_enter_srse = srse;
                self.sleep_entry_state(srse);
                if srse && self.mr.ecs_on() {
                    self.sr_ecs_t = Some(t);
                }
                if srse {
                    self.sr_raa_t = Some(t);
                }
                let nom = (self.mr.capar2err() as i64 + 2).max(10) * self.tm_pub.tck4_ps as i64;
                self.rck.async_stop(t, Some(Rule::RCK_sleep), nom, self.cpded() * self.tck4() as i64);
                self.slx_low_since = None;
                self.refpb_done = 0;
            }
            RowCmd::PdxSrx => {
                self.viol(Rule::state, Some(name), None, "PDX / SRX outside power-down / self refresh".into());
            }
            RowCmd::Cate => {
                if self.banks.iter().any(|b| b.row.is_some() || b.ap_at.is_some()) {
                    self.viol(Rule::state, Some(name), None, "CATE needs all banks precharged".into());
                }
                self.resume_sr = self.st == St::Sr;
                self.st = St::CaTrain;
                self.cat_ready_t = t + self.tm.tcate_ps as u64;
                self.rck.async_start(true, t, crate::rck::Trig::Cate);
                self.ca_cnt = 0;
                self.low_run = 0;
                self.ca_ret.clear();
                self.ca_ret_cur = None;
                self.dec.clear();
            }
        }
    }

    /// Self Refresh entry to a data training command (Table 150 tSRE2LDFF / tSRE2RDTR / tSRE2WRTR, vendor cells defined here), counted from the SRE.
    fn sre_delay(&mut self, c: i64, name: &'static str, rule: Rule, lim: i64) {
        let d = c - self.sr_enter_c;
        if d < lim {
            self.viol(rule, Some(name), None, format!("{name} {d} nCK4 after the SRE, {} = {lim}", rule.name()));
        }
    }

    fn pdx(&mut self, c: i64) {
        let d = c - self.pd_enter_c;
        if d > self.tm.tpd_max {
            self.viol(Rule::tPD_max, Some("PDX"), None, format!("power-down lasted {d} nCK4, max 9 x tREFI = {}", self.tm.tpd_max));
        }
        self.st = St::Normal;
        self.quiet_until = c + self.tm.txp;
        self.quiet_rule = Rule::tXP;
    }

    fn srx(&mut self, c: i64) {
        let d = (c - self.sr_enter_c).max(((self.t - self.sr_enter_t) / self.tm.tck4_ps) as i64);
        if d < self.tm.tsr {
            self.viol(Rule::tSR, Some("SRX"), None, format!("self refresh lasted {d} nCK4, tSR = {}", self.tm.tsr));
        }
        self.ecs_background(self.t);
        self.raa_sr_exit(self.t);
        self.last_refab_t = self.t;
        self.st = St::Normal;
        self.sr_tr = false;
        self.resume_sr = false;
        self.quiet_until = c + self.tm.trfcab;
        self.quiet_rule = Rule::tXS;
        self.last_ref_c = c;
        self.ref_flagged = false;
        self.last_k = [[None; 16]; NK];
    }

    /// `n` Auto ECS operations (§7.2.6).
    fn ecs_ops(&mut self, n: u64) {
        let (overwrite, on) = (self.mr.field(22, 8, 8) != 0, self.mr.ecs_on());
        for _ in 0..n {
            match self.ecs.op(&mut self.mem, overwrite, on) {
                crate::mgmt::EcsHit::Corrected => self.events.push(Event::EccCorrected),
                crate::mgmt::EcsHit::Uncorrected => self.events.push(Event::EccUncorrectable),
                crate::mgmt::EcsHit::None => {}
            }
        }
    }

    /// The ECS operations of a self refresh (TR = L) or self refresh sleep period that ends at `end` (ps): one per tECSint (defined here), and the ECS
    /// credit restarts (§7.2.6: the interval timing restarts upon self refresh exit).
    fn ecs_background(&mut self, end: u64) {
        if let Some(s) = self.sr_ecs_t.take() {
            if self.mr.ecs_on() {
                let n = end.saturating_sub(s) / self.tm.tecsint_ps as u64;
                self.ecs_ops(n.min(1 << 20));
            }
        }
        self.ecs_credit_t = self.t;
        self.ecs_flagged = false;
    }

    /// The legality of the value just written to `mr` (latency ranges of the data rate, feature combinations): run on the written value also when an FDMR write is postponed.
    fn mr_value_checks(&mut self, mr: u8, name: &'static str) {
        // latency legality: the programmed value may not undercut the device's own minimum at this data rate (profile, defined here)
        let t = self.tm.clone();
        let lat = self.lat();
        let chk = |v: i64, min: i64, what: &str| -> Option<String> { if v < min { Some(format!("{what} = {v} below the minimum {min} nCK4 of this rate")) } else { None } };
        let mut msgs = Vec::new();
        match mr {
            1 => msgs.extend(chk(lat.rl, t.rl_min as i64, "RL")),
            2 => {
                msgs.extend(chk(lat.wl, t.wl_min as i64, "WL"));
                msgs.extend(chk(lat.wrcrc2err, t.wrcrc2err_min as i64, "WRCRC2ERR"));
            }
            3 => msgs.extend(chk(lat.ras, t.tras_min, "RAS")),
            4 => {
                msgs.extend(chk(lat.wr, t.twr, "WR"));
                msgs.extend(chk(lat.rtpsb, t.trtpsb, "RTPSB"));
            }
            9 => msgs.extend(chk(self.mr.rcken() as i64, self.cfg.profile.rcken_min as i64, "RCKEN")),
            15 => msgs.extend(chk(self.mr.capar2err() as i64, if self.mr.capar() { self.cfg.profile.capar2err_min as i64 } else { 0 }, "CAPAR2ERR")),
            _ => {}
        }
        for m in msgs {
            self.viol(Rule::mr_latency, Some(name), None, m);
        }
        if mr == 5 && self.mr.sev2err() && !self.cfg.options.opt_sev2err {
            self.viol(Rule::mr_combination, Some(name), None, "SEV2ERR is not supported by this device".into());
        }
        if mr == 0 && self.mr.poison() && !self.mr.severity() {
            self.viol(Rule::poison_mode, Some(name), None, "POISON on needs SEVERITY on".into());
        }
        if mr == 15 && self.mr.csp_fb() && !self.cfg.options.opt_csp_fb {
            self.viol(Rule::mr_combination, Some(name), None, "CSP feedback is not supported by this device".into());
        }
    }

    fn mrs(&mut self, c: i64, mr: u8, op: u16) {
        let name = "MRS";
        self.check(c, K::Mrs, None);
        if let Some(why) = check_reserved(mr, op) {
            self.viol(Rule::mr_reserved, Some(name), None, why);
            self.record(c, K::Mrs, None, false);
            return;
        }
        if self.banks.iter().any(|b| b.row.is_some()) && !writable_when_active(mr) {
            self.viol(Rule::mr_state, Some(name), None, format!("MR{mr} cannot be written while a bank is active"));
        }
        let old = self.mr.r[mr as usize];
        if mr == 9 || mr == 12 {
            let l = self.lat();
            let (om, nm) = ((old & 3) as u8, (op & 3) as u8);
            if self.rck_run {
                self.viol(Rule::rck_mode, Some(name), None, format!("MR{mr} written while the RCK runs: RCKSTOP and tRCKSTOP2MR9_12 first"));
            } else if let Some((pc, _)) = self.last_k[K::Rckstop as usize][0] {
                let lim = l.rckstop_lat + crate::mutation::lit("rckstop2mr_add", 4) + self.tm.rck2hz;
                if c - pc < lim {
                    self.viol(Rule::tRCKSTOP2MR9_12, Some(name), None, format!("MR{mr} {} nCK4 after RCKSTOP, min {lim}", c - pc));
                }
            }
            if mr == 9 && om != nm && om != 0 && nm != 0 {
                self.viol(Rule::rck_mode, Some(name), None, "RCK mode changed directly between two active modes: disable it first (§6.9)".into());
            }
            let always_on = self.mr.rckmode() == 3;
            if always_on && ((mr == 9 && (old ^ op) & 0xffc != 0) || (mr == 12 && (old ^ op) & 0xc00 != 0)) {
                self.viol(Rule::rck_mode, Some(name), None, format!("MR{mr} RCK fields changed while RCK is always on (§6.9)"));
            }
            if mr == 9 && ((om == 0 && nm == 3) || (om == 3 && nm == 0)) {
                self.modrck_until = c + self.tm.tmodrck;
            }
        }
        if mr == 8 {
            let (o, n) = ((old >> 5) & 3, (op >> 5) & 3);
            if n == 1 && o != 1 {
                self.dcc_start_c = c;
            }
            if n == 3 && o == 1 {
                let lim = self.tm.tdcc;
                if c - self.dcc_start_c < lim {
                    self.viol(Rule::tDCC, Some(name), None, format!("DCC hold {} nCK4 after the DCC start (MR8 OP[6:5] = 01B -> 11B), tDCC = {lim} nCK4", c - self.dcc_start_c));
                }
            }
        }
        if mr == 0 && old >> 11 & 1 == 0 && op >> 11 & 1 != 0 && self.fd_pend.iter().any(|p| p.is_some()) {
            self.viol(Rule::FD_FLAG_pending, Some(name), None, "FD_FLAG set to 1B while MR10 - MR15 changes wait for the next sleep entry".into());
        }
        if (10..=15).contains(&mr) {
            let fd = self.mr.r[0] >> 11 & 1 != 0;
            if fd && mr == 12 {
                self.viol(Rule::FD_FLAG_mr12, Some(name), None, "MR12 written with FD_FLAG = 1B (MR12 changes only in sleep, with FD_FLAG = 0B)".into());
            }
            if fd && mr == 15 && old & 1 != 0 {
                if (old ^ op) >> 8 & 0xf != 0 {
                    self.viol(Rule::FD_FLAG_capar, Some(name), None, "CAPAR2ERR changed with FD_FLAG = 1B while CAPAR is enabled".into());
                }
                if old >> 1 & 1 != 0 && (old ^ op) >> 3 & 7 != 0 {
                    self.viol(Rule::FD_FLAG_capar, Some(name), None, "CAPARBLK_LAT changed with FD_FLAG = 1B while CAPAR and CAPARBLK are enabled".into());
                }
            }
            if !fd {
                // FD_FLAG = 0B: only the last code of each FDMR is kept and takes effect at the next sleep exit (writing the current code back cancels it)
                self.fd_pend[mr as usize - 10] = if op & 0xfff != old { Some(op & 0xfff) } else { None };
                self.mr.written |= 1 << mr;
                self.mr.r[mr as usize] = op & 0xfff;
                self.mr_value_checks(mr, name);
                self.mr.r[mr as usize] = old;
                self.record(c, K::Mrs, None, false);
                return;
            }
        }
        if mr == 15 && (old ^ op) & (0b11 | 0xf00) != 0 {
            self.mod15_until = c + crate::mutation::lit("tmod15_mult", 2) * self.tm.tmod;
        }
        self.mr.r[mr as usize] = op & 0xfff;
        self.mr.written |= 1 << mr;
        if mr == 31 {
            self.hppr_mr31(op);
        }
        if mr == 8 {
            self.rfm_mr8(old, op, name);
        }
        if matches!(mr, 5 | 8) {
            if self.mr.dpp() && !self.cfg.options.feat.dpp {
                self.viol(Rule::mr_combination, Some(name), None, "DPP is not supported by this device (IRA 3 DQ7 = 1B)".into());
            }
            if self.mr.dpp_tm() && !self.mr.dpp() {
                self.viol(Rule::mr_combination, Some(name), None, "DPP test mode (MR5 OP11) needs DPP on (MR8 OP8, §7.8.3)".into());
            }
        }
        if mr == 30 {
            self.ecctm_mr30(old, op, name);
        }
        if mr == 23 {
            self.caosc_mr23(old, op, name);
        }
        if matches!(mr, 0 | 5 | 8 | 15) {
            self.err_mr(c, mr, name);
        }
        if mr == 22 {
            let (on, rules) = (op >> 11 & 1 != 0, op >> 8 & 1 != 0);
            if op & (1 << 10) != 0 {
                self.ecs.reset();
            } else if let Some((lon, lrules)) = self.ecs.locked {
                if (on, rules) != (lon, lrules) {
                    self.viol(Rule::ECS_mr, Some(name), None, "Auto ECS enable / log rules changed after the first ECS operation without an ECS reset (MR22 OP10)".into());
                }
            }
            if op & (1 << 9) != 0 {
                self.ecs.clear_flags();
            }
            if on && old >> 11 & 1 == 0 {
                self.ecs_credit_t = self.t;
                self.ecs_flagged = false;
            }
            self.mr.r[22] &= !((1 << 9) | (1 << 10)); // ECS_FLAG_RESET and ECS_RESET are self clearing
        }
        self.mr_value_checks(mr, name);
        if mr == 24 || mr == 25 {
            if mr == 25 && self.mr.lfsr_prbs11() && op as i64 & crate::mutation::lit("prbs11_seed_mask", 0x1e) != 0 {
                self.viol(Rule::lfsr_seed, Some(name), None, "MR25 OP[4:1] (seed bits [14:11]) must be 0000B when PRBS11 is selected".into());
            }
            self.lf.write_seed(mr, op);
        }
        if mr == 26 {
            self.lf.write_lane(op);
        }
        if mr == 23 {
            if (old ^ op) & 2 != 0 {
                self.lf.invalidate();
            }
            if op & 4 != 0 {
                self.lf.reset_counters();
                self.mr.r[23] &= !(1 << 2); // LFSR_CNT_RESET is self clearing
            }
            if self.mr.lfsr_dual() && self.mr.dt_eye_mask() != 0 {
                self.viol(Rule::lfsr_eye, Some(name), None, "dual 6-bit burst error counters need DT_EYE_MASK = 00B".into());
            }
        }
        if mr == 23 && self.mr.field(23, 8, 8) != 0 {
            self.fifo.clear();
            self.fifo_w = 0;
            self.fifo_r = 0;
            self.mr.r[23] &= !(1 << 8); // FIFO_PTR_RST is self clearing
        }
        if mr == 20 {
            let addr = self.mr.field(20, 11, 9) as usize;
            let v = (op & 0xff) as u8;
            if addr < 4 {
                self.scr[addr] = v;
            } else if addr == 7 {
                self.scr = [v; 4];
            }
        }
        if mr == 9 {
            // RCK mode 2: RCKSTRT / RCKSTOP controlled
            if (old ^ op) & 3 != 0 {
                let t = self.t;
                if op & 3 == 3 {
                    self.rck.aon_wanted = true;
                    self.rck.async_start(false, t, crate::rck::Trig::Mode);
                } else if old & 3 == 3 {
                    self.rck.aon_wanted = false;
                    self.rck.async_stop(t, None, 0, 0);
                }
                self.rck_run = false;
                self.rckstrt_c = None;
            }
        }
        let _ = old;
        self.record(c, K::Mrs, None, false);
    }

    // ------------------------------------------------------------------------------------------------------------------ column bus

    fn col_cmd(&mut self, _t: u64, c: i64, x: ColCmd) {
        if matches!(x, ColCmd::Cnop { .. }) {
            return;
        }
        let name = x.name();
        let in_sr = self.st == St::Sr && matches!(x, ColCmd::Ird { .. } | ColCmd::Rdtr | ColCmd::Rdwtec | ColCmd::Wrtr | ColCmd::Rckstrt | ColCmd::Rckstop);
        if in_sr {
            // Table 103 / Figure 112 note 1: IRD, RCKSTRT / RCKSTOP and data training in Self Refresh only with TR = H
            if !self.sr_tr {
                self.viol(Rule::SR_tr, Some(name), None, format!("{name} in Self Refresh entered with TR = L (MRS, IRD, RCK and data training need TR = H)"));
                return;
            }
        } else if !matches!(self.st, St::Normal) {
            if !matches!(self.st, St::Pd | St::Sr | St::Sleep | St::SrSleep) {
                return;
            }
            self.viol(Rule::state, Some(name), None, "column command outside normal operation".into());
            return;
        }
        let mut bad = self.common(c, name);
        let lat = self.lat();
        let pam3 = self.mr.pam3();
        let n_ui: usize = if pam3 { 16 } else { 32 };
        match x {
            ColCmd::Cnop { .. } => {}
            ColCmd::Rd { bank, col, ap } | ColCmd::Wr { bank, col, ap } => {
                let wr = matches!(x, ColCmd::Wr { .. });
                let k = match (wr, ap) {
                    (false, false) => K::Rd,
                    (false, true) => K::Rda,
                    (true, false) => K::Wr,
                    (true, true) => K::Wra,
                };
                self.mr_wck_check(name);
                if !wr {
                    self.rck_read(c, name);
                }
                bad |= self.check(c, k, Some(bank));
                let b = bank as usize;
                let mut bk = self.banks[b];
                let tm_mode = self.mr.ecc_tm();
                if tm_mode {
                    // the ECC engine test mode does not access the core: no active row is needed
                    bk = Bank { row: Some(0), absent: false, act_c: c, ap_at: None, tras_flagged: false };
                }
                if bk.row.is_none() || bk.ap_at.is_some() {
                    self.viol(Rule::state, Some(name), Some(bank), format!("{name} to a bank that is not active"));
                    self.record(c, k, Some(bank), false);
                    return;
                }
                let row = bk.row.unwrap();
                if !wr {
                    let cell = self.mem.get(bank, row, col);
                    self.last_sev = false;
                    let ui = if bk.absent || bad {
                        self.x_burst(n_ui)
                    } else if tm_mode {
                        self.ecctm_read(bank, col, n_ui)
                    } else {
                        self.read_burst(cell, n_ui)
                    };
                    if self.last_sev && self.mr.sev2err() {
                        // tSEV2ERR: defined here = RL (Figure 103 shows tSEV2ERR = RL = 10), trit 0 for 1 nCK4 (Table 13)
                        self.err_push(c + lat.rl, Level::Z0);
                    }
                    let h0 = self.h_start(c + lat.rl);
                    self.rd_q.push_back(OutBurst { h0, ui, dqe_delay: 8 * lat.dqerl, dqe_hz: self.mr.dqe_hz() });
                    if ap {
                        let at = (bk.act_c + lat.ras).max(c + lat.rtpsb);
                        self.banks[b].ap_at = Some(at);
                    }
                } else {
                    let h0 = self.h_start(c + lat.wl);
                    self.wr_q.push(WrWin { exp: None, h0, ui: vec![[Level::X; 11]; n_ui], bank, row, col, cmd_c: c, kind: WrKind::Wr, bad });
                    if ap {
                        let at = (bk.act_c + lat.ras).max(c + lat.wl + lat.bl8 + lat.wr);
                        self.banks[b].ap_at = Some(at);
                    }
                }
                self.record(c, k, Some(bank), false);
            }
            ColCmd::Ird { ira } => {
                // back-to-back IRD to the same IRA (supported for IRA 0-7, 32-39, 43) is spaced by tIRD2IRDSA instead of tIRD2IRD (Table 77 note 2)
                self.ird_same = self.last_ira == Some(ira) && matches!(ira, 0..=7 | 32..=39 | 43);
                self.last_ira = Some(ira);
                self.rck_read(c, name);
                self.check(c, K::Ird, None);
                let guarded = matches!(ira, 16 | 18..=24) && self.t < self.ecs_ird_guard_until;
                if guarded {
                    self.viol(Rule::tCSP2IRD_ECS, Some(name), None, format!("IRD of IRA {ira} {} ps before tCSP2IRD_ECS expires", self.ecs_ird_guard_until - self.t));
                }
                let w = self.ird_byte(ira);
                // §6.6: one bit per DQ[7:0] held for the whole burst (+1 / -1, H / L), DQ[9:8] and DQE drive +1 / H, no CRC
                let ui: Vec<[Level; 11]> = if guarded {
                    self.x_burst(n_ui)
                } else {
                    (0..n_ui).map(|_| std::array::from_fn(|p| if p < 8 { Level::from_bit(w >> p & 1 != 0) } else { Level::P1 })).collect()
                };
                let h0 = self.h_start(c + lat.rl);
                self.rd_q.push_back(OutBurst { h0, ui, dqe_delay: 8 * lat.dqerl, dqe_hz: self.mr.dqe_hz() });
                self.record(c, K::Ird, None, false);
            }
            ColCmd::Rdtr | ColCmd::Rdwtec => {
                let k = if x == ColCmd::Rdtr { K::Rdtr } else { K::Rdwtec };
                self.rck_read(c, name);
                self.check(c, k, None);
                if in_sr {
                    self.sre_delay(c, name, Rule::tSRE2RDTR, self.tm.tsre2rdtr);
                } else if !self.banks.iter().any(|b| b.row.is_some()) {
                    self.viol(Rule::train_seq, Some(name), None, "training read needs an open bank (§5.4)".into());
                }
                if k == K::Rdwtec && !self.mr.dt_lfsr() {
                    self.viol(Rule::lfsr_mode, Some(name), None, "RDWTEC is not allowed with DT_LFSR = 0 (MR23 OP0)".into());
                    let h0 = self.h_start(c + lat.rl);
                    let ui = self.x_burst(n_ui);
                    self.rd_q.push_back(OutBurst { h0, ui, dqe_delay: 8 * lat.dqerl, dqe_hz: self.mr.dqe_hz() });
                } else if self.mr.dt_lfsr() {
                    let ui = if bad {
                        self.x_burst(n_ui)
                    } else if k == K::Rdtr {
                        let w = self.lfsr_words(name);
                        self.lane_burst(&(0..11).map(|p| crate::lfsr::lane_levels(w[p], pam3)).collect::<Vec<_>>(), n_ui)
                    } else {
                        let dual = self.mr.lfsr_dual();
                        let lv: Vec<Vec<Level>> = (0..11).map(|p| self.lf.rdwtec_levels(p, pam3, dual)).collect();
                        if !self.mr.lfsr_manual_reset() {
                            self.lf.reset_counters();
                        }
                        self.lane_burst(&lv, n_ui)
                    };
                    let h0 = self.h_start(c + lat.rl);
                    self.rd_q.push_back(OutBurst { h0, ui, dqe_delay: 8 * lat.dqerl, dqe_hz: self.mr.dqe_hz() });
                } else {
                    let ui = self.fifo_burst(n_ui);
                    let h0 = self.h_start(c + lat.rl);
                    self.rd_q.push_back(OutBurst { h0, ui, dqe_delay: 8 * lat.dqerl, dqe_hz: self.mr.dqe_hz() });
                }
                self.record(c, k, None, false);
            }
            ColCmd::Wrtr => {
                self.check(c, K::Wrtr, None);
                if in_sr {
                    self.sre_delay(c, name, Rule::tSRE2WRTR, self.tm.tsre2wrtr);
                } else if !self.banks.iter().any(|b| b.row.is_some()) {
                    self.viol(Rule::train_seq, Some(name), None, "WRTR needs an open bank (§5.4)".into());
                }
                let mut exp = None;
                if self.mr.dt_lfsr() && !bad {
                    exp = Some(self.lfsr_words(name));
                }
                let h0 = self.h_start(c + lat.wl);
                self.wr_q.push(WrWin { exp, h0, ui: vec![[Level::X; 11]; n_ui], bank: 0, row: 0, col: 0, cmd_c: c, kind: WrKind::Wrtr, bad });
                self.record(c, K::Wrtr, None, false);
            }
            ColCmd::Rckstrt | ColCmd::Rckstop => {
                let strt = x == ColCmd::Rckstrt;
                let n0 = self.viols.len();
                self.check(c, if strt { K::Rckstrt } else { K::Rckstop }, None);
                let flag_pst = self.viols[n0..].iter().any(|v| v.rule == Rule::tRD2RCKSTOP);
                let m = self.mr.rckmode();
                if strt && m != 2 {
                    self.viol(Rule::rck_mode, Some(name), None, "RCKSTRT needs RCK mode 2 (MR9 OP[1:0] = 10B)".into());
                } else if !strt && !matches!(m, 1 | 2) {
                    self.viol(Rule::rck_mode, Some(name), None, "RCKSTOP needs an RCK start mode (MR9 OP[1:0] = 01B or 10B)".into());
                } else if strt {
                    self.rck_run = true;
                    self.rckstrt_c = Some(c);
                    self.rck_st(name);
                    self.rck_begin(c, n0);
                } else {
                    self.rck_run = false;
                    self.rckstrt_c = None;
                    let stop = 4 * (c + lat.rckstop_lat) - self.off;
                    self.rck.stop_cmd(stop, flag_pst);
                }
                self.record(c, if strt { K::Rckstrt } else { K::Rckstop }, None, false);
            }
        }
    }

    /// The expected lane words of the next LFSR burst (RDTR or WRTR); advances the generators. Reports a missing seed.
    fn lfsr_words(&mut self, name: &'static str) -> [u32; 11] {
        if !self.lf.seeds_valid() {
            self.viol(Rule::lfsr_seed, Some(name), None, "the LFSR seeds were not programmed (MR24 / MR25, all three groups) since reset or the last LFSR_TYPE change".into());
        }
        let prbs11 = self.mr.lfsr_prbs11();
        let w = self.lf.words(prbs11, if self.mr.pam3() { self.mr.dt_eye_mask() } else { 0 });
        self.lf.advance(prbs11);
        w
    }

    /// A burst from per-lane level sequences; NRZ drives DQ[9:8] high like every NRZ read of this model.
    fn lane_burst(&self, lanes: &[Vec<Level>], n: usize) -> Vec<[Level; 11]> {
        let pam3 = self.mr.pam3();
        (0..n)
            .map(|u| std::array::from_fn(|p| if !pam3 && (p == 8 || p == 9) { Level::P1 } else { lanes[p][u] }))
            .collect()
    }

    /// tRCK_ST (§6.9 Table 88 note 2): RCKEN, from the start command, leaves tRCK_ST after the High-Z to static transition tRCK2LZ.
    fn rck_st(&mut self, name: &'static str) {
        let l = self.lat();
        let min = crate::mutation::lit("tRCK_ST", 4);
        let st = l.rcken - self.tm.rck2lz;
        if st < min {
            self.viol(Rule::tRCK_ST, Some(name), None, format!("RCKEN {} nCK4 leaves a static preamble of {st} nCK4 after tRCK2LZ = {}, tRCK_ST = {min}", l.rcken, self.tm.rck2lz));
        }
    }

    /// tRCK_HS (§6.9 Table 88 note 3), the high-speed preamble, at least tRCK_HS(min).
    fn rck_hs(&mut self, name: &'static str, hs: i64) {
        let min = self.tm.rck_hs_min;
        if hs < min {
            self.viol(Rule::tRCK_HS, Some(name), None, format!("tRCK_HS = {hs} nCK4 (RL - RCKEN - RCK_LS, + the RCKSTRT to Read delay) below the minimum {min}"));
        }
    }

    /// A Read command (RD, RDA, IRD, RDTR, RDWTEC) in an RCK start mode (§6.9): mode 01B starts the RCK with the first Read, mode 10B with the
    /// RCKSTRT before it.
    fn rck_read(&mut self, c: i64, name: &'static str) {
        let l = self.lat();
        let n0 = self.viols.len();
        match self.mr.rckmode() {
            1 if !self.rck_run => {
                self.rck_run = true;
                self.rck_st(name);
                self.rck_hs(name, l.rl - l.rcken - l.rck_ls);
                self.rck_begin(c, n0);
            }
            2 => {
                if let Some(sc) = self.rckstrt_c.take() {
                    self.rck_hs(name, l.rl + (c - sc) - l.rcken - l.rck_ls);
                }
            }
            _ => {}
        }
        let flag_hs = self.viols[n0..].iter().any(|v| v.rule == Rule::tRCK_HS);
        let open = 4 * (c + l.rl) - self.off;
        let end = 4 * (c + l.rl + l.bl8 + l.dqerl) - self.off;
        self.rck.read(open, end, flag_hs);
    }

    /// Start the RCK waveform of a command run at CK4 cycle `c` (the Read of mode 01B or the RCKSTRT of mode 10B); `n0`: violations before the command-time
    /// checks of this command (tRCK_ST / tRCK_HS already reported are not reported a second time by the waveform checks).
    fn rck_begin(&mut self, c: i64, n0: usize) {
        let l = self.lat();
        let open_ridx = 4 * c - self.off;
        let open_t = self.rise_t[open_ridx.rem_euclid(4) as usize];
        let flag_st = self.viols[n0..].iter().any(|v| v.rule == Rule::tRCK_ST);
        let flag_hs = self.viols[n0..].iter().any(|v| v.rule == Rule::tRCK_HS);
        self.rck.start_cmd(open_t, open_ridx, 4 * (c + l.rcken) - self.off, 4 * l.rck_ls, flag_st, flag_hs);
    }

    /// The RCK pins and the host-side waveform checks at the end of an eval.
    fn rck_service(&mut self, t: u64) {
        self.rck.poll(t);
        for (r, m) in self.rck.take_findings() {
            self.viol(r, None, None, m);
        }
        let single = !self.mr.rcktype_diff();
        let half = self.mr.rcklevel() && self.mr.pam3();
        let (a, b) = self.rck.pins(t, self.ridx, self.wck_lvl, single, half);
        self.out.rck_oe = a.is_some();
        self.out.rck_t = a.unwrap_or(Level::X);
        self.out.rck_c_oe = b.is_some();
        self.out.rck_c = b.unwrap_or(Level::X);
    }

    /// The RCK waveform of the device so far: every phase boundary with its exact time.
    pub fn rck_segments(&self) -> &[crate::rck::RckSeg] {
        &self.rck.log
    }

    fn x_burst(&self, n: usize) -> Vec<[Level; 11]> {
        vec![[Level::X; 11]; n]
    }

    /// The wire image of one stored burst, with the on-die ECC and poison reporting of §7.2.
    fn read_burst(&mut self, cell: Cell, n: usize) -> Vec<[Level; 11]> {
        if cell.x {
            return self.x_burst(n);
        }
        let mut d = cell.data;
        let mut md = Md::default();
        if cell.flips == 1 {
            self.events.push(Event::EccCorrected);
        } else if cell.flips >= 2 {
            self.events.push(Event::EccUncorrectable);
            for k in 0..cell.flips as usize {
                d[k % 8] ^= 1 << (3 * k % 32);
            }
            md.sev = self.mr.severity();
            self.last_sev = md.sev;
            if self.mr.sev2err() {
                md.sev = false; // the severity goes to ERR instead of the DQE symbol (SEV2ERR, §2.11)
            }
        }
        md.psn = cell.psn && self.mr.poison();
        let raw = d;
        scramble(&mut d, u32::from_le_bytes(self.scr));
        let crc = self.mr.rdcrc();
        if self.mr.dpp() {
            // Data Path Protection (§7.8): the parity of the corrected data (before the scrambler) rides in the metadata symbol, the poison bit in the remainder pair / DQE beat 2;
            // the test mode returns the parity inverted
            let pam3 = self.mr.pam3();
            let par = dpp_parity(&raw, md.psn, pam3) ^ self.mr.dpp_tm();
            if pam3 {
                let w = encode_pam3_dpp(&d, md.sev, md.psn, Some(par), crc);
                return (0..PAM3_UI).map(|u| std::array::from_fn(|p| w[p][u])).collect();
            }
            let w = encode_nrz_dpp(&d, md.sev, md.psn, Some(par), crc);
            return (0..NRZ_BEATS)
                .map(|u| {
                    let mut r = [Level::X; 11];
                    for p in 0..8 {
                        r[p] = w.dq[p][u];
                    }
                    r[8] = Level::P1;
                    r[9] = Level::P1;
                    r[10] = w.dqe[u];
                    r
                })
                .collect();
        }
        if self.mr.pam3() {
            let w = encode_pam3(&d, md, crc);
            (0..PAM3_UI).map(|u| std::array::from_fn(|p| w[p][u])).collect()
        } else {
            let w = encode_nrz(&d, md, crc);
            (0..NRZ_BEATS)
                .map(|u| {
                    let mut r = [Level::X; 11];
                    for p in 0..8 {
                        r[p] = w.dq[p][u];
                    }
                    r[8] = Level::P1;
                    r[9] = Level::P1;
                    r[10] = w.dqe[u];
                    r
                })
                .collect()
        }
    }

    fn fifo_burst(&mut self, n: usize) -> Vec<[Level; 11]> {
        if self.fifo.is_empty() {
            return self.x_burst(n);
        }
        let e = self.fifo[self.fifo_r % self.fifo.len()];
        self.fifo_r += 1;
        let pam3 = self.mr.pam3();
        (0..n)
            .map(|u| {
                std::array::from_fn(|p| {
                    if pam3 {
                        let code = ((e[2 * u] >> p & 1) | ((e[2 * u + 1] >> p & 1) << 1)) as u8;
                        Level::from_code2(code)
                    } else {
                        Level::from_bit(e[u] >> p & 1 != 0)
                    }
                })
            })
            .collect()
    }

    /// The junction temperature of the sensor (degrees C); the maximum temperature log follows it.
    pub fn set_temperature_c(&mut self, c: i32) {
        self.temp_c = c;
        self.sample_temperature();
    }

    /// Temperature sensor code of Range 0 (Table 84): 0 = -40 C in steps of 2 C, 80 = 120 C, saturating there.
    fn temp_code(&self) -> u8 {
        ((self.temp_c + crate::mutation::lit("temp_offset", 40) as i32).div_euclid(2)).clamp(0, crate::mutation::lit("temp_max_code", 80) as i32) as u8
    }

    fn sample_temperature(&mut self) {
        self.max_temp_code = self.max_temp_code.max(self.temp_code());
    }

    /// The Info Read register `ira` (Table 76, Tables 78-87). RFU bits read 1B (Table 76 note 1). Features of the optional kind that this model
    /// does not implement read "not supported" (1B) where the table encodes support with 0B; ECS, hPPR and CAOSC logs are not modelled and read
    /// "nothing logged" / "no resource" (defined here).
    pub fn ird_byte(&mut self, ira: u8) -> u8 {
        let o = &self.cfg.options;
        let nb = |b: bool, bit: u8| (b as u8) << bit;
        match ira {
            0 => (o.revision_id & 0xf) << 4 | (o.manufacturer_id & 0xf),
            1 => {
                // PAM3 FIFO depth 8 (00B), NRZ depth same (0B), ECS UE count / column logging not supported (1B), device density (Table 79)
                let dens = match (self.cfg.density, o.channels) {
                    (Density::Gb4, 4) | (Density::Gb8, 2) => 1,
                    (Density::Gb6, 4) | (Density::Gb12, 2) => 2,
                    (Density::Gb8, 4) | (Density::Gb16, 2) => 3,
                    (Density::Gb12, 4) | (Density::Gb24, 2) => 4,
                    (Density::Gb16, 4) | (Density::Gb32, 2) => 5,
                    _ => 0,
                };
                nb(!o.feat.ecs_ue_count, 4) | nb(!o.feat.ecs_ue_col, 3) | dens
            }
            2 => {
                // ERR driver offset, CTLE / DFE sub-addresses, DCC: analog, not supported; DQE_HZ supported; scramble 8-bit = 1B
                nb(true, 7) | nb(true, 6) | nb(false, 5) | nb(true, 4) | nb(!o.opt_scramble32, 3) | nb(!o.feat.ecc_eng_ce, 2) | nb(true, 1) | nb(!o.opt_sev2err, 0)
            }
            3 => {
                // DPP not supported, TS range 1 not supported, half-CK4 ERR training not implemented, ECC engine 2-channel test not required,
                // CAPARBLK_LAT type (explicit only 10B / implicit only 11B), CSP feedback, BRC 2 / 3 / 4
                let ty: u8 = if o.explicit_caparblk { 0b10 } else { 0b11 };
                nb(!o.feat.dpp, 7) | nb(true, 6) | nb(true, 5) | nb(true, 4) | ty << 2 | nb(!o.opt_csp_fb, 1) | nb(true, 0)
            }
            4 => self.rfm_ird(4),
            5..=7 => self.rfm_ird(ira),
            15 => {
                // Write DPP Parity Error Flag (DQ7), cleared by the read-out (Table 83)
                let v = 0x7f | nb(self.dpp_flag, 7);
                self.dpp_flag = false;
                v
            }
            16 => {
                self.sample_temperature();
                nb(self.ecs.any_flag(), 7) | self.temp_code()
            }
            17 => {
                self.sample_temperature();
                let v = 0x80 | self.max_temp_code;
                self.max_temp_code = 0; // reset by the readout
                v
            }
            40..=42 => self.caosc_ird(ira),
            18 => ((self.ecs.ce_log.0 & 0xf) << 4) | (self.ecs.ue_log.0 & 0xf),
            19 => (self.ecs.ce_log.1 >> 8) as u8,
            20 => self.ecs.ce_log.1 as u8,
            21 => (self.ecs.ue_log.1 >> 8) as u8,
            22 => self.ecs.ue_log.1 as u8,
            23 => {
                if self.ecs.ue_col_sup {
                    0x80 | self.ecs.ue_log.2
                } else {
                    0xff
                }
            }
            24 => {
                // the read-out clears the three ECS error flags (§7.2.6); the UE count is unchanged
                let v = nb(self.ecs.ce_flag, 7) | nb(self.ecs.ue_flag, 6) | nb(self.ecs.uecnt_flag, 5) | 0x10 | if self.ecs.ue_count_sup { self.ecs.ue_count & 0xf } else { 0xf };
                self.ecs.clear_flags();
                v
            }
            25 | 26 => self.hppr_ird(ira),
            32..=39 => (o.serial_id >> (8 * (ira - 32) as u32)) as u8,
            43 => 0xf0 | nb(!o.ext_wrcrc2err, 3) | nb(!o.ext_rtpsb, 2) | nb(!o.sleep_during_refresh, 1),
            96..=127 => 0,
            _ => 0xff, // 8-14, 27-31, 44-95 RFU
        }
    }

    /// The MR12 rate code range row of the configured rate (for reports).
    pub fn rate_upper_mhz(&self) -> u32 {
        RATES.iter().find(|r| r.0 == self.cfg.mr12_code()).map(|r| r.1).unwrap_or(0)
    }
}

/// A chip: up to four channels sharing RESET_n (§2.1, §3.1): 4-channel mode uses A-D, 2-channel mode A and C (twice the density per channel).
pub struct Chip {
    pub channels: Vec<Device>,
}

impl Chip {
    pub fn new(cfg: &Config, channels: usize) -> Chip {
        Chip { channels: (0..channels).map(|_| Device::new(cfg.clone())).collect() }
    }
    pub fn eval(&mut self, t_ps: u64, pins: &[PinsIn]) -> Vec<PinsOut> {
        self.channels.iter_mut().zip(pins).map(|(d, p)| d.eval(t_ps, p)).collect()
    }
}
