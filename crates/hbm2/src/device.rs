// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The HBM channel (H2, H3): pin-level event-driven model of ONE channel. `eval(t_ps, &PinsIn) -> PinsOut` is called on every input change. This
//! file holds the state, the clock / pin-change watchers and the cycle machinery; commands are in `cmd.rs`, power and refresh in `power.rs`, the
//! data path in `data.rs`, the IEEE 1500 port in `port1500.rs`.

use crate::command::Target;
use crate::config::{CheckMode, Config, Variant};
use crate::memory::Memory;
use crate::mr::ModeRegisters;
use crate::pins::{Bits, PinsIn, PinsOut};
use crate::port1500::Wsp;
use crate::remap::{LaneRepair, Remap};
use crate::rules::{Rule, Violation};
use crate::timing::{Timings, nck_ru};
use std::collections::{BTreeSet, VecDeque};

/// Lifecycle (RESET_n, §4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Life {
    /// RESET_n (or HBM_RESET) asserted.
    Reset,
    /// Out of reset, CKE not yet registered HIGH: precharge power-down.
    Init,
    /// Running.
    Run,
}

/// Power state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pwr {
    Active,
    PowerDown,
    SelfRefresh,
}

/// One bank of a pseudo channel.
#[derive(Clone, Copy, Debug)]
pub struct Bank {
    pub row: Option<u32>,
    /// Cycle of the second ACT cycle that opened the current / last row.
    pub act_cyc: Option<u64>,
    pub act_ps: u64,
    /// Cycle from which RD/WR to the row are allowed counts from here (imPRE: act_cyc + tRP(imPRE)).
    pub act_eff: u64,
    pub impre: bool,
    /// Cycle from which an ACT may be issued (precharge started + tRP).
    pub idle_ready: u64,
    pub idle_rule: Rule,
    pub last_rd: Option<u64>,
    /// Cycle at which the last write data ended (WRITE + WL + BL/2).
    pub wr_end: Option<u64>,
    /// REFSB in progress until this cycle.
    pub ref_until: u64,
    /// Auto precharge pending: the bank is closing.
    pub closing: bool,
    pub taint: bool,
}

impl Default for Bank {
    fn default() -> Bank {
        Bank::new()
    }
}

impl Bank {
    pub const fn new() -> Bank {
        Bank {
            row: None,
            act_cyc: None,
            act_ps: 0,
            act_eff: 0,
            impre: false,
            idle_ready: 0,
            idle_rule: Rule::tRP,
            last_rd: None,
            wr_end: None,
            ref_until: 0,
            closing: false,
            taint: false,
        }
    }
}

/// Last column command of a pseudo channel.
#[derive(Clone, Copy, Debug)]
pub struct ColHist {
    pub cyc: u64,
    pub rd: bool,
    pub bank: u32,
}

/// State of one pseudo channel (the only one in legacy mode); Table 3 timings are tracked per pseudo channel.
#[derive(Clone, Debug)]
pub struct PcState {
    pub banks: Vec<Bank>,
    /// The last four ACT / REFSB command cycles (tFAW).
    pub faw: VecDeque<u64>,
    pub last_act: Option<(u64, u32, bool)>,
    pub last_col: Option<ColHist>,
    pub last_rd_col: Option<ColHist>,
    pub last_wr_col: Option<ColHist>,
    /// REF in progress until this cycle.
    pub ref_until: u64,
    pub last_refsb: Option<(u64, u32)>,
    pub refsb_done: Vec<bool>,
    pub refsb_count: u32,
    /// Cycle at which the last REFSB set was completed (tRFCSB before the next set starts).
    pub refsb_set_end: Option<u64>,
    /// Times (ps) of the last REF commands (16 kept).
    pub ref_hist: VecDeque<u64>,
    pub last_ref_ps: Option<u64>,
    /// Cycles of the last ACTs that started an imPRE (concurrency limit).
    pub impre_hist: VecDeque<u64>,
    pub needs_ref_before_sre: bool,
}

impl PcState {
    pub fn new_pub(banks: usize) -> PcState {
        PcState {
            banks: vec![Bank::new(); banks],
            faw: VecDeque::new(),
            last_act: None,
            last_col: None,
            last_rd_col: None,
            last_wr_col: None,
            ref_until: 0,
            last_refsb: None,
            refsb_done: vec![false; banks],
            refsb_count: 0,
            refsb_set_end: None,
            ref_hist: VecDeque::new(),
            last_ref_ps: None,
            impre_hist: VecDeque::new(),
            needs_ref_before_sre: false,
        }
    }
}

/// A pending ACT (first cycle seen).
#[derive(Clone, Copy, Debug)]
pub struct ActPend {
    pub t: Target,
    pub ra_hi: u32,
}

/// Cached limits in clocks (all JESD235D limits resolve here once; every check evaluates through [`Channel::need`]).
#[derive(Clone, Debug, Default)]
pub struct Cks {
    pub trc: i64,
    pub tras: i64,
    pub trp: i64,
    pub trcdrd: i64,
    pub trcdwr: i64,
    pub trrds: i64,
    pub trrdl: i64,
    pub tfaw: i64,
    pub trtps: [i64; 2],
    pub trtpl: [i64; 2],
    pub twr: i64,
    pub tccds: [i64; 2],
    pub tccdl: [i64; 2],
    pub tccdr: i64,
    pub twtrs: i64,
    pub twtrl: i64,
    pub trfc: i64,
    pub trfcsb: i64,
    pub trrefd: i64,
    pub tmrd: i64,
    pub tmod: i64,
    pub txp: i64,
    pub txs: i64,
    pub txsmrs: i64,
    pub tcpded: i64,
    pub tckesr: i64,
    pub tcksre: i64,
    pub tcksrx: i64,
    pub tcke_ps: i64,
    pub trefi_ps: i64,
    pub tpd_ps: i64,
    pub tinit3_ps: i64,
    pub tinit4: i64,
    pub tinit5: i64,
    pub tparac: i64,
    pub tpardq: i64,
    // ps limits
    pub tis: i64,
    pub tih: i64,
    pub tipw: i64,
    pub tds: i64,
    pub tdh: i64,
    pub tdpw: i64,
    pub tdqss_min: i64,
    pub tdqss_max: i64,
    pub tdqsh: i64,
    pub tdqsl: i64,
    pub tdss: i64,
    pub tdsh: i64,
    pub tch_min: i64,
    pub tch_max: i64,
    pub tcl_min: i64,
    pub tcl_max: i64,
    pub tck_min: i64,
    pub tck_max: i64,
    pub tdqsck_max: i64,
    pub tdqsq_max: i64,
}

impl Cks {
    fn resolve(cfg: &Config, t: &Timings) -> Cks {
        let tck = t.tck;
        let hbm1 = cfg.variant == Variant::Hbm1;
        let ck = |n: &str| t.ck(n);
        let ps = |n: &str| t.ps(n);
        let trfc = ck("tRFC");
        let trfc_ps = t.ps("tRFC");
        let tcke = t.min("tCKE").expect("tCKE");
        Cks {
            trc: ck("tRC"),
            tras: ck("tRAS"),
            trp: ck("tRP"),
            trcdrd: ck("tRCDRD"),
            trcdwr: ck("tRCDWR"),
            trrds: ck("tRRDS"),
            trrdl: ck("tRRDL"),
            tfaw: ck("tFAW"),
            trtps: [ck("tRTPS.BL2"), ck("tRTPS.BL4")],
            trtpl: [ck("tRTPL.BL2"), ck("tRTPL.BL4")],
            twr: ck("tWR"),
            tccds: [ck("tCCDS.BL2"), ck("tCCDS.BL4")],
            tccdl: [ck("tCCDL.BL2"), ck("tCCDL.BL4")],
            tccdr: if hbm1 { 0 } else { ck("tCCDR.BL4") },
            twtrs: ck("tWTRS"),
            twtrl: ck("tWTRL"),
            trfc,
            trfcsb: if hbm1 { ck("tRC") } else { ck("tRFCSB") },
            trrefd: if hbm1 { ck("tRRDS") } else { ck("tRREFD") },
            tmrd: ck("tMRD"),
            tmod: ck("tMOD"),
            txp: ck("tXP"),
            txs: nck_ru((5 * tck).max(trfc_ps + 10_000), tck),
            txsmrs: ck("tXP"),
            tcpded: ck("tCPDED"),
            tckesr: nck_ru(tcke.ps, tck) + 1,
            tcksre: ck("tCKSRE"),
            tcksrx: ck("tCKSRX"),
            tcke_ps: tcke.ps,
            trefi_ps: t.max_ps("tREFI"),
            tpd_ps: tcke.ps,
            tinit3_ps: if cfg.opts.fast_init.1 > 0 { cfg.opts.fast_init.1 as i64 } else { ps("tINIT3") },
            tinit4: ck("tINIT4"),
            tinit5: ck("tINIT5"),
            tparac: ck("tPARAC"),
            tpardq: ck("tPARDQ"),
            tis: ps("tIS"),
            tih: ps("tIH"),
            tipw: ps("tIPW"),
            tds: ps("tDS"),
            tdh: ps("tDH"),
            tdpw: ps("tDPW"),
            tdqss_min: t.ps("tDQSS"),
            tdqss_max: t.max_ps("tDQSS"),
            tdqsh: ps("tDQSH"),
            tdqsl: ps("tDQSL"),
            tdss: ps("tDSS"),
            tdsh: ps("tDSH"),
            tch_min: ps("tCH"),
            tch_max: t.max_ps("tCH"),
            tcl_min: ps("tCL"),
            tcl_max: t.max_ps("tCL"),
            tck_min: ps("tCK"),
            tck_max: t.max_ps("tCK"),
            tdqsck_max: t.max_ps("tDQSCK"),
            tdqsq_max: t.max_ps("tDQSQ"),
        }
    }
}

/// One HBM channel.
pub struct Channel {
    pub(crate) cfg: Config,
    pub(crate) t: Timings,
    pub(crate) c: Cks,
    pub(crate) mr: ModeRegisters,
    pub(crate) mem: Memory,
    pub(crate) viols: Vec<Violation>,
    pub(crate) fatal: Option<Violation>,
    pub(crate) trace: Option<Vec<String>>,
    // ---- time
    pub(crate) now: u64,
    pub(crate) ck_level: Option<bool>,
    pub(crate) rises: u64,
    pub(crate) cyc: u64,
    pub(crate) t_rise: u64,
    pub(crate) t_fall: u64,
    pub(crate) t_rise_prev: Option<u64>,
    pub(crate) period: u64,
    pub(crate) good_edges: u64,
    pub(crate) prev: Option<PinsIn>,
    // ---- lifecycle
    pub(crate) life: Life,
    pub(crate) pwr: Pwr,
    pub(crate) reset_low_since: Option<u64>,
    pub(crate) first_reset_done: bool,
    pub(crate) reset_release_ps: u64,
    pub(crate) hbm_reset: bool,
    pub(crate) cke_prev: bool,
    pub(crate) cke_change_ps: Option<u64>,
    pub(crate) cke_high_ps: Option<u64>,
    pub(crate) cke_low_ps: Option<u64>,
    // ---- sampled cycle
    pub(crate) rise_r: Bits,
    pub(crate) rise_c: Bits,
    pub(crate) cke_cur: bool,
    pub(crate) have_rise: bool,
    pub(crate) act_pend: Option<ActPend>,
    // ---- per pseudo channel
    pub(crate) pcs: Vec<PcState>,
    // ---- global command gates (cycle from which a non-NOP command may be issued)
    pub(crate) gate_xp: u64,
    pub(crate) gate_xs: u64,
    pub(crate) gate_xsmrs: u64,
    pub(crate) gate_mod: u64,
    pub(crate) gate_init: u64,
    pub(crate) gate_upd: u64,
    pub(crate) pd_entry_cyc: u64,
    pub(crate) pd_entry_ps: u64,
    pub(crate) pd_clock_edges: u64,
    pub(crate) pd_clock_gap_seen: bool,
    pub(crate) last_act_cyc: Option<u64>,
    pub(crate) last_pre_cyc: Option<u64>,
    pub(crate) last_ref_cyc: Option<u64>,
    pub(crate) last_refsb_cyc: Option<u64>,
    pub(crate) last_rd_cyc: Option<u64>,
    pub(crate) last_wr_cyc: Option<u64>,
    pub(crate) last_wra_cyc: Option<u64>,
    pub(crate) last_impre_cyc: Option<u64>,
    pub(crate) last_mrs_cyc: Option<u64>,
    // ---- TRR
    pub(crate) trr: Option<crate::cmd::Trr>,
    // ---- parity
    pub(crate) par_start_cyc: u64,
    pub(crate) aerr: BTreeSet<u64>,
    pub(crate) derr: [BTreeSet<u64>; 4],
    pub(crate) aerr_level: bool,
    pub(crate) derr_level: u8,
    pub(crate) det_ca: u64,
    pub(crate) det_dq: u64,
    // ---- data path
    pub(crate) lb: crate::loopback::Loopback,
    pub(crate) rd: Vec<crate::data::ReadBurst>,
    pub(crate) wr: Vec<crate::data::WriteBurst>,
    pub(crate) last_out: crate::data::BusState,
    pub(crate) dbi_reset: bool,
    pub(crate) h: u64,
    pub(crate) chg_cmd: [i64; 17],
    pub(crate) chg_data: Vec<i64>,
    pub(crate) wdqs_prev: [Option<bool>; 4],
    pub(crate) wdqs_edge_t: [i64; 4],
    pub(crate) wdqs_edge_dir: [Option<bool>; 4],
    pub(crate) last_dqs_for_hold: [i64; 4],
    pub(crate) last_wdqs_fall_t: [i64; 4],
    pub(crate) last_ck_rise_t: i64,
    pub(crate) last_ck_edge_t: i64,
    // ---- temperature, remap, test port
    pub(crate) temp_c: i32,
    pub(crate) cattrip_sticky: bool,
    pub(crate) remap: Remap,
    pub(crate) lane_hard: LaneRepair,
    pub(crate) tr: crate::testregs::TestRegs,
    pub(crate) wsp: Wsp,
    pub(crate) out_cache: PinsOut,
    /// A violation was reported since the start of the current command (its data becomes X).
    pub(crate) cur_taint: bool,
    pub(crate) overdue: Vec<bool>,
    pub(crate) ext_reset_prev: Option<bool>,
    pub(crate) ext_reset_high: bool,
    pub(crate) cke_prev_level: bool,
    pub(crate) ck_epoch_ps: u64,
    pub(crate) pd_edges_at_gap: u64,
    pub(crate) rd_out: crate::data::RdOut,
    pub(crate) prev_col_was_write: bool,
    pub(crate) hbm_reset_ps: u64,
}

impl Channel {
    pub fn new(cfg: Config) -> Channel {
        let t = Timings::resolve(&cfg);
        let c = Cks::resolve(&cfg, &t);
        let banks = cfg.org.banks() as usize;
        let pcs = (0..cfg.pcs()).map(|_| PcState::new_pub(banks)).collect();
        let mem = Memory::new(cfg.opts.uninit);
        let temp_c = cfg.opts.temp_c;
        let wsp = Wsp::new(&cfg);
        let mut ch = Channel {
            cfg,
            t,
            c,
            mr: ModeRegisters::default(),
            mem,
            viols: Vec::new(),
            fatal: None,
            trace: None,
            now: 0,
            ck_level: None,
            rises: 0,
            cyc: 0,
            t_rise: 0,
            t_fall: 0,
            t_rise_prev: None,
            period: 0,
            good_edges: 0,
            prev: None,
            life: Life::Reset,
            pwr: Pwr::PowerDown,
            reset_low_since: Some(0),
            first_reset_done: false,
            reset_release_ps: 0,
            hbm_reset: false,
            cke_prev: false,
            cke_change_ps: None,
            cke_high_ps: None,
            cke_low_ps: Some(0),
            rise_r: Bits::default(),
            rise_c: Bits::default(),
            cke_cur: false,
            have_rise: false,
            act_pend: None,
            pcs,
            gate_xp: 0,
            gate_xs: 0,
            gate_xsmrs: 0,
            gate_mod: 0,
            gate_init: 0,
            gate_upd: 0,
            pd_entry_cyc: 0,
            pd_entry_ps: 0,
            pd_clock_edges: 0,
            pd_clock_gap_seen: false,
            last_act_cyc: None,
            last_pre_cyc: None,
            last_ref_cyc: None,
            last_refsb_cyc: None,
            last_rd_cyc: None,
            last_wr_cyc: None,
            last_wra_cyc: None,
            last_impre_cyc: None,
            last_mrs_cyc: None,
            trr: None,
            par_start_cyc: u64::MAX,
            aerr: BTreeSet::new(),
            derr: Default::default(),
            aerr_level: false,
            derr_level: 0,
            det_ca: 0,
            det_dq: 0,
            rd: Vec::new(),
            wr: Vec::new(),
            last_out: Default::default(),
            dbi_reset: true,
            h: 0,
            chg_cmd: [i64::MIN / 2; 17],
            chg_data: vec![i64::MIN / 2; 128 + 16 + 16 + 4],
            wdqs_prev: [None; 4],
            wdqs_edge_t: [i64::MIN / 2; 4],
            wdqs_edge_dir: [None; 4],
            last_dqs_for_hold: [i64::MIN / 2; 4],
            last_wdqs_fall_t: [i64::MIN / 2; 4],
            last_ck_rise_t: i64::MIN / 2,
            lb: crate::loopback::Loopback::default(),
            last_ck_edge_t: i64::MIN / 2,
            temp_c,
            cattrip_sticky: false,
            remap: Remap::default(),
            lane_hard: LaneRepair::default(),
            tr: crate::testregs::TestRegs::default(),
            wsp,
            out_cache: PinsOut::default(),
            cur_taint: false,
            overdue: Vec::new(),
            ext_reset_prev: None,
            ext_reset_high: false,
            cke_prev_level: false,
            ck_epoch_ps: 0,
            pd_edges_at_gap: 0,
            rd_out: Default::default(),
            prev_col_was_write: false,
            hbm_reset_ps: 0,
        };
        ch.reset_state();
        ch
    }

    // ---------------------------------------------------------------- public accessors
    pub fn config(&self) -> &Config {
        &self.cfg
    }
    pub fn timings(&self) -> &Timings {
        &self.t
    }
    pub fn cks(&self) -> &Cks {
        &self.c
    }
    pub fn mode_registers(&self) -> &ModeRegisters {
        &self.mr
    }
    pub fn memory(&self) -> &Memory {
        &self.mem
    }
    pub fn memory_mut(&mut self) -> &mut Memory {
        &mut self.mem
    }
    pub fn pc_state(&self, pc: usize) -> &PcState {
        &self.pcs[pc]
    }
    pub fn life(&self) -> Life {
        self.life
    }
    pub fn power(&self) -> Pwr {
        self.pwr
    }
    /// The cycle (rising edge count - 1) the channel is in.
    pub fn cycle(&self) -> u64 {
        self.cyc
    }
    /// Take the violations reported since the last call.
    pub fn take_violations(&mut self) -> Vec<Violation> {
        std::mem::take(&mut self.viols)
    }
    /// The first violation in `Strict` mode.
    pub fn fatal(&self) -> Option<&Violation> {
        self.fatal.as_ref()
    }
    /// Command/address parity errors and DQ parity errors the device detected (not violations).
    pub fn detected(&self) -> (u64, u64) {
        (self.det_ca, self.det_dq)
    }
    pub fn enable_trace(&mut self) {
        self.trace = Some(Vec::new());
    }
    pub fn take_trace(&mut self) -> Vec<String> {
        self.trace.as_mut().map(std::mem::take).unwrap_or_default()
    }
    /// Set the die temperature (TEMP pins, TEMPERATURE instruction, CATTRIP trip above 120 C: defined here).
    pub fn set_temperature_c(&mut self, c: i32) {
        self.temp_c = c;
        if c > 120 {
            self.cattrip_sticky = true;
        }
    }
    /// Power removal: clears the sticky CATTRIP and the hard lane repair registers are NOT cleared (fuses): only CATTRIP.
    pub fn power_cycle(&mut self) {
        self.cattrip_sticky = false;
    }
    pub fn lane_repair(&self) -> LaneRepair {
        self.remap.regs
    }
    /// Hard lane repair register (copied into the shadow register on every reset).
    pub fn hard_lane_repair(&self) -> LaneRepair {
        self.lane_hard
    }
    pub fn set_hard_lane_repair(&mut self, r: LaneRepair) {
        self.lane_hard = r;
    }

    // ---------------------------------------------------------------- limit accessor (the mutation hook)
    /// `base` plus the mutation offset of `rule` (identity without the `mutation` feature).
    #[inline(always)]
    pub(crate) fn need(&self, rule: Rule, base: i64) -> i64 {
        #[cfg(feature = "mutation")]
        {
            base + crate::mutation::delta(rule)
        }
        #[cfg(not(feature = "mutation"))]
        {
            let _ = rule;
            base
        }
    }

    pub(crate) fn tr(&mut self, s: impl FnOnce() -> String) {
        if let Some(t) = self.trace.as_mut() {
            t.push(format!("{} cyc {}: {}", self.now, self.cyc, s()));
        }
    }

    /// Report a violation of `rule`.
    pub(crate) fn viol(&mut self, rule: Rule, detail: impl Into<String>) {
        let v = Violation { rule, t_ps: self.now, cyc: self.cyc, detail: detail.into() };
        if self.cfg.opts.check == CheckMode::Strict && self.fatal.is_none() && rule.owner() == crate::rules::Owner::Check {
            self.fatal = Some(v.clone());
        }
        if rule.owner() == crate::rules::Owner::Check {
            self.cur_taint = true;
        }
        self.viols.push(v);
    }
}

