// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The ONFI timing and protocol checker. It observes the bus (host pins and the target's outputs), knows the data interface and
//! timing mode (it decodes Set Features of address 01h and Reset itself, independently of the device model) and reports every
//! rule break as a named, cited [`Rule`].
//!
//! Every limit is a table value (`crate::spec`), compared in femtoseconds so relative limits are exact; a gap of `d` ps violates a
//! minimum iff `d * 1000 < min`. Deadline rules (an output that must have happened by a time) are evaluated at the deadline
//! itself, so the caller must call `eval` at `wake()` (the `Sim` helper and the Carcilator wrappers do).

use crate::Ps;
use crate::pins::{PinsIn, PinsOut};
use crate::rule_enum;
use crate::rules::Violation;
use crate::spec::{Iface, Timing};

rule_enum! {
    /// Every checked rule. IDs are stable; `docs/ref/onfi/rules.md` is generated from this table.
    pub enum Rule {
        BusyCmd => ("ONFI-C1", "ONFI 5.2 Table 6-1 (acceptable while busy)", "a cycle other than Read Status, Read Status Enhanced or a reset is latched while R/B_n is low"),
        Twb => ("ONFI-C2", "ONFI 5.2 Table 4-63 note 4 (tWB)", "a command cycle starts before tWB has elapsed after a busy-starting confirm"),
        Tww => ("ONFI-C3", "ONFI 5.2 Table 4-63 (tWW)", "WP_n changes less than tWW before a command cycle"),
        Tceh => ("ONFI-C4", "ONFI 5.2 Table 4-72/4-73/4-74/4-75 (tCEH)", "CE_n high time below tCEH"),
        Tch => ("ONFI-C5", "ONFI 5.2 Table 4-72/4-73/4-75 (tCH)", "CE_n released less than tCH after a latch edge"),
        Tcs => ("ONFI-C6", "ONFI 5.2 Table 4-72/4-73/4-75 (tCS)", "latch edge less than tCS after CE_n fell"),
        Tadl => ("ONFI-C7", "ONFI 5.2 Table 4-63 note 2 (tADL), defined here: to the first data cycle", "data input starts less than tADL after the last address cycle"),
        Twhr => ("ONFI-C8", "ONFI 5.2 Table 4-63 note 2 (tWHR)", "data output starts less than tWHR after a Read ID / Read Status / Read Status Enhanced cycle"),
        Tccs => ("ONFI-C9", "ONFI 5.2 Table 4-63 (tCCS), Table 4-64; value defined here (500 ns)", "data output starts less than tCCS after a Change Read Column confirm"),
        Trr => ("ONFI-C10", "ONFI 5.2 Table 4-72/4-73/4-74 (tRR)", "data output starts less than tRR after R/B_n rose"),
        Trhw => ("ONFI-C11", "ONFI 5.2 Table 4-72/4-73 (tRHW)", "a command / address / data-in cycle starts less than tRHW after the last data output cycle"),
        Tcs3 => ("ONFI-C12", "ONFI 5.2 Table 4-68 (tCS3)", "data input starts less than tCS3 after CE_n fell when CE_n had been high longer than 1 us"),
        Titc => ("ONFI-C13", "ONFI 5.2 Table 4-63 (tITC), Section 4.5", "a cycle starts less than tITC after the Set Features that changes the interface"),
        CtlX => ("ONFI-X1", "ONFI 5.2 Section 4.20 (all control signals driven when CE_n is low); four-state rule defined here", "a control pin is unknown (X/Z) while CE_n is low"),
        DqX => ("ONFI-X2", "defined here (four-state)", "DQ is unknown at a command or address latch edge"),
        Bus => ("ONFI-C14", "defined here (bus contention)", "host and target drive DQ at the same time"),
        TwbDev => ("ONFI-V1", "ONFI 5.2 Table 4-63 (tWB)", "R/B_n does not fall within tWB of a busy-starting confirm"),
        Tfeat => ("ONFI-V2", "ONFI 5.2 Table 4-63 note 1 (tFEAT)", "Set / Get Features busy longer than tFEAT"),
        Trst => ("ONFI-V3", "ONFI 5.2 Table 4-63, Tables 4-72..4-75 (tRST)", "reset busy longer than tRST for the operation it interrupted"),
        Trea => ("ONFI-V4", "ONFI 5.2 Table 4-72/4-73 (tREA)", "DQ not valid tREA after RE_n fell (SDR)"),
        Trhz => ("ONFI-V5", "ONFI 5.2 Table 4-72/4-73 (tRHZ)", "DQ still driven tRHZ after RE_n rose (SDR)"),
        Tchz => ("ONFI-V6", "ONFI 5.2 Table 4-72/4-73/4-75 (tCHZ)", "DQ still driven tCHZ after CE_n rose"),
        Trloh => ("ONFI-V7", "ONFI 5.2 Table 4-72/4-73 (tRLOH)", "DQ unknown less than tRLOH after RE_n fell (SDR)"),
        Tcls => ("ONFI-S1", "ONFI 5.2 Table 4-72/4-73 (tCLS)", "CLE setup before the WE_n rising edge below tCLS"),
        Tclh => ("ONFI-S2", "ONFI 5.2 Table 4-72/4-73 (tCLH)", "CLE hold after the WE_n rising edge below tCLH"),
        Tals => ("ONFI-S3", "ONFI 5.2 Table 4-72/4-73 (tALS)", "ALE setup before the WE_n rising edge below tALS"),
        Talh => ("ONFI-S4", "ONFI 5.2 Table 4-72/4-73 (tALH)", "ALE hold after the WE_n rising edge below tALH"),
        Twp => ("ONFI-S5", "ONFI 5.2 Table 4-72/4-73 (tWP)", "WE_n low pulse below tWP"),
        Twh => ("ONFI-S6", "ONFI 5.2 Table 4-72/4-73 (tWH)", "WE_n high time below tWH"),
        Twc => ("ONFI-S7", "ONFI 5.2 Table 4-72/4-73 (tWC)", "WE_n cycle time below tWC"),
        Tds => ("ONFI-S8", "ONFI 5.2 Table 4-72/4-73 (tDS)", "DQ setup before the WE_n rising edge below tDS"),
        Tdh => ("ONFI-S9", "ONFI 5.2 Table 4-72/4-73 (tDH)", "DQ hold after the WE_n rising edge below tDH"),
        Trp => ("ONFI-S10", "ONFI 5.2 Table 4-72/4-73 (tRP); NV-DDR2/3 Table 4-79 (tRP(abs), min; also max 0.545 tRC(avg) in modes 20..22)", "RE_n low pulse outside tRP (below the minimum; NV-DDR3 modes 20..22 also above the maximum)"),
        Treh => ("ONFI-S11", "ONFI 5.2 Table 4-72/4-73 (tREH); NV-DDR2/3 Table 4-79 (tREH(abs), min; also max 0.545 tRC(avg) in modes 20..22)", "RE_n high time outside tREH (below the minimum; NV-DDR3 modes 20..22 also above the maximum)"),
        Trc => ("ONFI-S12", "ONFI 5.2 Table 4-72/4-73 (tRC)", "RE_n cycle time below tRC"),
        Tar => ("ONFI-S13", "ONFI 5.2 Table 4-72/4-73 (tAR)", "RE_n falls less than tAR after ALE fell"),
        Tclr => ("ONFI-S14", "ONFI 5.2 Table 4-72/4-73 (tCLR)", "RE_n falls less than tCLR after CLE fell"),
        Tcr => ("ONFI-S15", "ONFI 5.2 Table 4-72/4-73 (tCR)", "RE_n falls less than tCR after CE_n fell"),
        Tcr2 => ("ONFI-S16", "ONFI 5.2 Table 4-72/4-73 (tCR2, Read ID: 150 ns)", "RE_n falls less than tCR2 after CE_n fell when CE_n had been high longer than 1 us"),
        Tdsc => ("ONFI-D1", "ONFI 5.2 Table 4-77 (tDSC(abs))", "DQS rising-to-rising period below tDSC(abs) during a data input burst"),
        Tdqsh => ("ONFI-D2", "ONFI 5.2 Table 4-77 (tDQSH(abs), min; max 0.545 tDSC(avg) in modes 20..22)", "DQS high pulse outside tDQSH(abs) during a data input burst"),
        Tdqsl => ("ONFI-D3", "ONFI 5.2 Table 4-77 (tDQSL(abs), min; max 0.545 tDSC(avg) in modes 20..22)", "DQS low pulse outside tDQSL(abs) during a data input burst"),
        TdsDq => ("ONFI-D4", "ONFI 5.2 Table 4-77 (tDS_relaxed / tDS)", "DQ setup before a DQS edge below tDS (data input burst)"),
        TdhDq => ("ONFI-D5", "ONFI 5.2 Table 4-77 (tDH_relaxed / tDH)", "DQ hold after a DQS edge below tDH (data input burst)"),
        Twpre => ("ONFI-D6", "ONFI 5.2 Section 4.18.4 (tWPRE); 15 ns from ONFI 4.2 Table 4-78 (absent from the 5.2 table print), defined here", "DQS write preamble (low before the first rising edge) below tWPRE"),
        Twpst => ("ONFI-D7", "ONFI 5.2 Table 4-75 (tWPST)", "DQS held low less than tWPST after the last data edge before the burst ends"),
        Twpsth => ("ONFI-D8", "ONFI 5.2 Table 4-75 (tWPSTH), Table 4-70 note 3", "a confirm command's WE_n falls less than tWPSTH after the last DQS edge of a data input burst"),
        Tdbs => ("ONFI-D9", "ONFI 5.2 Table 4-70 (tDBS)", "DQS and RE_n not high tDBS before CLE, ALE and CE_n all low at the start of a data burst"),
        DqWin => ("ONFI-D10", "ONFI 5.2 Table 4-77 tDS+tDH (with training), modes 13..15; tDIVW1 (DQ Rx mask), modes 16..22: read as the DQ-stable window around a DQS edge, defined here", "the DQ-stable window around a DQS edge of a data input burst (last DQ change before the edge to the first one after it) is below tDS+tDH (modes 13..15) / tDIVW1 (modes 16..22)"),
        Tdqsd => ("ONFI-V8", "ONFI 5.2 Table 4-79 (tDQSD)", "the target drives DQS outside tDQSD (min..max) after RE_n fell"),
        Tck => ("ONFI-N1", "ONFI 5.2 Table 4-74 (tCK(abs) = tCK(avg) + tJIT(per))", "CLK rising-to-rising period outside tCK(abs) (NV-DDR)"),
        Tckh => ("ONFI-N2", "ONFI 5.2 Table 4-74 (tCKH(abs))", "CLK high pulse outside tCKH(abs) (NV-DDR)"),
        Tckl => ("ONFI-N3", "ONFI 5.2 Table 4-74 (tCKL(abs))", "CLK low pulse outside tCKL(abs) (NV-DDR)"),
        WrS => ("ONFI-N4", "ONFI 5.2 Table 4-74 (tCALS), Section 4.20.2", "W/R_n changes less than tCALS before a CLK rising edge (NV-DDR)"),
        WrH => ("ONFI-N5", "ONFI 5.2 Table 4-74 (tCALH), Section 4.20.2", "W/R_n changes less than tCALH after a CLK rising edge (NV-DDR)"),
        Tcad => ("ONFI-N6", "ONFI 5.2 Table 4-74 (tCADf / tCADs), Figure 4-31 note 1; measured rising edge to rising edge, defined here", "a command, address or first data cycle starts less than tCAD after the previous non-idle cycle (NV-DDR)"),
        Tdqss => ("ONFI-N7", "ONFI 5.2 Table 4-74 (tDQSS)", "the first DQS rising edge of a data input burst is outside tDQSS (0.75..1.25 tCK) of the CLK rising edge that starts it (NV-DDR)"),
        Tdss => ("ONFI-N8", "ONFI 5.2 Table 4-74 (tDSS)", "a DQS falling edge less than tDSS before the next CLK rising edge (NV-DDR)"),
        Tdsh => ("ONFI-N9", "ONFI 5.2 Table 4-74 (tDSH)", "a DQS falling edge less than tDSH after the previous CLK rising edge (NV-DDR)"),
        Twrck => ("ONFI-N10", "ONFI 5.2 Table 4-74 (tWRCK)", "the first data output cycle starts less than tWRCK after W/R_n fell (NV-DDR)"),
        Tckwr => ("ONFI-N11", "ONFI 5.2 Table 4-74 (tCKWR = RoundUp{(tDQSCK(max) + tCK) / tCK} clocks), Section 4.20.2.5", "W/R_n is sampled high less than tCKWR clocks after the last data output cycle (NV-DDR)"),
        NvRes => ("ONFI-N12", "ONFI 5.2 Table 4-5 (reserved bus states)", "a CLK rising edge samples a reserved bus state: exactly one of CLE / ALE high with W/R_n low (NV-DDR)"),
        Tdqsck => ("ONFI-V10", "ONFI 5.2 Table 4-74 (tDQSCK)", "a DQS edge of the target is outside tDQSCK (min..max) after its CLK edge (NV-DDR)"),
        Tdqsq => ("ONFI-V11", "ONFI 5.2 Table 4-74 (tDQSQ)", "DQ not valid tDQSQ after a DQS edge of the target (NV-DDR)"),
        Tqh => ("ONFI-V12", "ONFI 5.2 Table 4-74 (tQH = tHP - tQHS; tHP lower bound 0.43 tCK from tCKH(abs), defined here)", "DQ goes unknown less than tQH after a DQS edge of the target (NV-DDR)"),
        Tdqshz => ("ONFI-V13", "ONFI 5.2 Table 4-74 (tDQSHZ)", "DQ or DQS still driven tDQSHZ after W/R_n rose (NV-DDR)"),
        Tdqsre => ("ONFI-V9", "ONFI 5.2 Table 4-79 (tDQSRE)", "a DQS edge of the target is outside tDQSRE (min..max) after its RE_n edge"),
        Tzq => ("ONFI-V14", "ONFI 5.2 Table 4-67 (tZQCL 1 us, tZQCS 0.4 us), Sections 6.27, 6.28", "a ZQ calibration busy (R/B_n low) is longer than tZQCL (F9h) / tZQCS (D9h)"),
        OdtIface => ("ONFI-O1", "ONFI 5.2 Section 6.25 (ODT Configure shall not be issued in the NV-DDR data interface)", "an ODT Configure command (E2h) is latched while the NV-DDR interface is active"),
        OdtRtt => ("ONFI-O2", "ONFI 5.2 Section 6.25, Table 6-13 (Rtt fields 6h-Fh reserved, Rtt2[7:4] reserved 0h)", "an ODT Configure data byte sets a reserved Rtt value or a reserved field"),
        Todt => ("ONFI-O3", "ONFI 5.2 Section 6.25 (40 ns after the Rtt2 data cycle in the SDR interface); measured WE_n rising edge to the next WE_n falling edge, defined here", "a cycle starts less than 40 ns after the Rtt2 data cycle of an ODT Configure (SDR)"),
    }
}

/// What the checker needs to know besides the pins.
#[derive(Clone, Debug)]
pub struct ChkCfg {
    pub iface: Iface,
    pub mode: u32,
    /// Actual average host period for relative limits (None: the nominal mode period).
    pub host_period: Option<Ps>,
    /// tCCS of the target (vendor value, defined here).
    pub tccs: Ps,
    /// NV-DDR: the target's parameter page (byte 143 bit 0) asks for tCADs (slow) instead of tCADf (fast).
    pub cad_slow: bool,
}

impl Default for ChkCfg {
    fn default() -> Self {
        ChkCfg { iface: Iface::Sdr, mode: 0, host_period: None, tccs: 500_000, cad_slow: false }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Dl {
    Wb(Ps),
    Feat,
    Zq,
    Rst(Ps),
    Rea(Ps),
    Rhz,
    Chz,
    Dqsd(Ps),
    Dqsre(Ps),
    Dqsq(Ps),
    Dqshz(Ps),
}

#[derive(Default, Clone, Debug)]
pub(crate) struct Stamps {
    pub ce_fall: Option<Ps>,
    pub ce_rise: Option<Ps>,
    pub cle_rise: Option<Ps>,
    pub cle_fall: Option<Ps>,
    pub ale_rise: Option<Ps>,
    pub ale_fall: Option<Ps>,
    pub we_fall: Option<Ps>,
    pub we_rise: Option<Ps>,
    pub re_fall: Option<Ps>,
    pub re_rise: Option<Ps>,
    pub wp_chg: Option<Ps>,
    pub dq_chg: Option<Ps>,
    pub rb_fall: Option<Ps>,
    pub rb_rise: Option<Ps>,
    pub addr_rise: Option<Ps>,
    pub confirm_rise: Option<Ps>,
    /// WE_n rising edge of the Rtt2 data cycle of an ODT Configure, until the next cycle starts (tODT, SDR)
    pub odt_end: Option<Ps>,
    pub last_re_cycle: Option<Ps>,
    pub itc_start: Option<Ps>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Cyc {
    Cmd,
    Addr,
    Din,
}

pub struct Checker {
    pub cfg: ChkCfg,
    pub tim: Timing,
    pub(crate) prev: Option<(PinsIn, PinsOut)>,
    pub(crate) s: Stamps,
    pub(crate) v: Vec<Violation<Rule>>,
    pub(crate) dls: Vec<(Ps, Dl)>,
    pub(crate) last_cyc: Option<Cyc>,
    pub(crate) last_op: u8,
    pub(crate) op_addr_cnt: u32,
    pub(crate) op_data_cnt: u32,
    pub(crate) odt_bytes: [u8; 4],
    pub(crate) feat_addr: u8,
    pub(crate) feat_bytes: [u8; 4],
    pub(crate) pending: Option<(Iface, u32)>,
    pub(crate) busy_class: Option<usize>,
    pub(crate) dq_valid_since_fall: bool,
    pub(crate) ce_high_long: bool,
    pub(crate) ddr: crate::checker_ddr::DdrChk,
    off: Option<Rule>,
    pub(crate) rst_tweak: i64,
}

impl Checker {
    pub fn new(cfg: ChkCfg) -> Checker {
        let mut tim = Timing::new(cfg.iface, cfg.mode);
        if let Some(p) = cfg.host_period {
            tim = tim.at_period(p);
        }
        #[allow(unused_mut)]
        let mut c = Checker {
            cfg,
            tim,
            prev: None,
            s: Stamps::default(),
            v: Vec::new(),
            dls: Vec::new(),
            last_cyc: None,
            last_op: 0,
            op_addr_cnt: 0,
            op_data_cnt: 0,
            odt_bytes: [0; 4],
            feat_addr: 0,
            feat_bytes: [0; 4],
            pending: None,
            busy_class: None,
            dq_valid_since_fall: false,
            ce_high_long: false,
            ddr: Default::default(),
            off: None,
            rst_tweak: 0,
        };
        #[cfg(feature = "mutation")]
        c.apply_mutation();
        c
    }

    #[cfg(feature = "mutation")]
    fn apply_mutation(&mut self) {
        // ONFI_MUTATE = "<name>:<min|max>:<ps>" offsets one limit; "off:<ID>" switches one rule off
        if let Ok(m) = std::env::var("ONFI_MUTATE") {
            let p: Vec<&str> = m.split(':').collect();
            if p.len() == 3 && p[0] == "off" {
                self.off = Rule::ALL.iter().copied().find(|r| r.id() == p[1]);
            } else if p.len() == 3 && p[0] == "tCCS" {
                // the vendor tCCS of the checker configuration (a limit "defined here")
                let d: i64 = p[2].parse().unwrap_or(0);
                self.cfg.tccs = (self.cfg.tccs as i64 + d) as u64;
            } else if p.len() == 3 && p[0] == "tRST" {
                self.rst_tweak = p[2].parse().unwrap_or(0);
            } else if p.len() == 3 {
                let name: &'static str = Box::leak(p[0].to_string().into_boxed_str());
                self.tim.tweak = Some((name, p[1] == "max", p[2].parse().unwrap_or(0)));
            }
        }
    }

    pub fn s_rb_rise(&self) -> Option<Ps> {
        self.s.rb_rise
    }

    pub fn s_ce_fall(&self) -> Option<Ps> {
        self.s.ce_fall
    }

    pub fn s_ce_high_long(&self) -> bool {
        self.ce_high_long
    }

    pub fn take_violations(&mut self) -> Vec<Violation<Rule>> {
        std::mem::take(&mut self.v)
    }

    pub fn violations(&self) -> &[Violation<Rule>] {
        &self.v
    }

    pub(crate) fn report(&mut self, rule: Rule, t: Ps, msg: String) {
        if self.off == Some(rule) {
            return;
        }
        self.v.push(Violation { rule, t, msg });
    }

    /// `gap` ps against the minimum `name`; reports `rule` when below.
    pub(crate) fn chk_min(&mut self, rule: Rule, name: &str, t: Ps, since: Option<Ps>, what: &str) {
        if let Some(s) = since
            && t >= s
            && self.tim.below_min(name, t - s)
        {
            let m = self.tim.min_fs(name).unwrap_or(0);
            self.report(rule, t, format!("{what}: {} ps < {name} min {} fs", t - s, m));
        }
    }

    /// Maximum side of a pulse width (NV-DDR3 modes 20..22: tDQSH / tDQSL / tRP / tREH (abs) up to 0.545 of the average period).
    pub(crate) fn chk_max(&mut self, rule: Rule, name: &str, t: Ps, since: Option<Ps>, what: &str) {
        if let Some(s) = since
            && t >= s
            && self.tim.above_max(name, t - s)
        {
            let m = self.tim.max_fs(name).unwrap_or(0);
            self.report(rule, t, format!("{what}: {} ps > {name} max {} fs", t - s, m));
        }
    }

    pub(crate) fn chk_min_v(&mut self, rule: Rule, name: &str, limit_fs: i64, t: Ps, since: Option<Ps>, what: &str) {
        if let Some(s) = since
            && t >= s
            && ((t - s) as i64) * 1000 < limit_fs
        {
            self.report(rule, t, format!("{what}: {} ps < {name} min {limit_fs} fs", t - s));
        }
    }

    /// Earliest armed deadline after `t`.
    pub fn wake(&self, t: Ps) -> Option<Ps> {
        self.dls.iter().map(|d| d.0).filter(|&x| x > t).min()
    }

    fn arm(&mut self, at: Ps, d: Dl) {
        self.dls.push((at, d));
    }

    pub fn eval(&mut self, t: Ps, p: &PinsIn, o: &PinsOut) {
        // deadlines first (an output due by time D is judged at D, or at the first call after D)
        let mut due: Vec<(Ps, Dl)> = Vec::new();
        self.dls.retain(|d| {
            if d.0 <= t {
                due.push(*d);
                false
            } else {
                true
            }
        });
        due.sort_by_key(|d| d.0);
        for (at, d) in due {
            self.deadline(t, at, d, p, o);
        }
        let Some((q, qo)) = self.prev else {
            self.prev = Some((*p, *o));
            self.init_levels(t, p, o);
            return;
        };
        if p.ctl_x != 0 && !p.ce_n {
            self.report(Rule::CtlX, t, format!("control pins unknown: mask {:#x}", p.ctl_x));
        }
        // level changes: stamps first
        if q.ce_n && !p.ce_n {
            self.ce_fall(t);
        }
        if !q.ce_n && p.ce_n {
            self.s.ce_rise = Some(t);
        }
        if !q.cle && p.cle {
            self.s.cle_rise = Some(t);
        }
        if q.cle && !p.cle {
            self.s.cle_fall = Some(t);
        }
        if !q.ale && p.ale {
            self.s.ale_rise = Some(t);
        }
        if q.ale && !p.ale {
            self.s.ale_fall = Some(t);
        }
        if q.wp_n != p.wp_n {
            self.s.wp_chg = Some(t);
        }
        let dq_changed = (q.host_dq_oe || p.host_dq_oe) && (q.dq != p.dq || q.dq_x != p.dq_x || q.host_dq_oe != p.host_dq_oe);
        if dq_changed && p.host_dq_oe {
            self.s.dq_chg = Some(t);
        }
        if q.host_dq_oe && o.dq_oe && p.host_dq_oe {
            self.report(Rule::Bus, t, "DQ driven by host and target".into());
        }
        if qo.rb_n && !o.rb_n {
            self.s.rb_fall = Some(t);
            if self.last_op == 0xEF || self.last_op == 0xEE {
                self.arm_feat(t);
            }
            if self.last_op == 0xD9 || self.last_op == 0xF9 {
                // tZQCL / tZQCS count from R/B_n falling (as tFEAT does)
                let d = self.tim.max(if self.last_op == 0xD9 { "tZQCS" } else { "tZQCL" });
                self.arm(t + d, Dl::Zq);
            }
        }
        if !qo.rb_n && o.rb_n {
            self.s.rb_rise = Some(t);
            self.busy_class = None;
        }
        match self.cfg.iface {
            Iface::Sdr => self.sdr_edges(t, &q, p, &qo, o),
            _ => self.ddr_edges(t, &q, p, &qo, o),
        }
        // hold checks of level changes against the last latch edge
        self.hold_checks(t, &q, p, dq_changed);
        if !q.ce_n && p.ce_n {
            // cycle-to-cycle rules do not span a deselect (defined here)
            self.s.we_rise = None;
            self.s.we_fall = None;
            self.s.re_fall = None;
            self.s.re_rise = None;
            self.s.last_re_cycle = None;
        }
        self.prev = Some((*p, *o));
    }

    fn init_levels(&mut self, t: Ps, p: &PinsIn, o: &PinsOut) {
        if !p.ce_n {
            self.s.ce_fall = Some(t);
        }
        if !o.rb_n {
            self.s.rb_fall = Some(t);
        }
    }

    fn ce_fall(&mut self, t: Ps) {
        self.chk_min(Rule::Tceh, "tCEH", t, self.s.ce_rise, "CE_n high time");
        self.ce_high_long = self.s.ce_rise.is_some_and(|r| t - r > 1_000_000);
        self.s.ce_fall = Some(t);
        // the interface selected by Set Features / Reset applies when CE_n falls (Section 4.5)
        if let Some((i, m)) = self.pending.take() {
            self.set_mode(i, m);
        }
    }

    pub(crate) fn set_mode(&mut self, i: Iface, m: u32) {
        let m = m.min(i.modes() - 1);
        self.cfg.iface = i;
        self.cfg.mode = m;
        let mut tim = Timing::new(i, m);
        if let Some(p) = self.cfg.host_period {
            tim = tim.at_period(p);
        }
        tim.tweak = self.tim.tweak;
        self.tim = tim;
    }

    fn arm_feat(&mut self, t: Ps) {
        let d = self.tim.max("tFEAT");
        self.arm(t + d, Dl::Feat);
    }

    fn deadline(&mut self, t: Ps, at: Ps, d: Dl, p: &PinsIn, o: &PinsOut) {
        match d {
            Dl::Wb(conf) => {
                if o.rb_n && self.s.rb_fall.is_none_or(|f| f < conf) {
                    self.report(Rule::TwbDev, t, format!("R/B_n still high {} ps after the confirm at {conf}", t - conf));
                }
            }
            Dl::Feat => {
                if !o.rb_n {
                    self.report(Rule::Tfeat, t, "R/B_n still low after tFEAT".into());
                }
            }
            Dl::Zq => {
                if !o.rb_n {
                    self.report(Rule::Tzq, t, "R/B_n still low after tZQCL / tZQCS".into());
                }
            }
            Dl::Rst(_) => {
                if !o.rb_n {
                    self.report(Rule::Trst, t, "R/B_n still low after tRST".into());
                }
            }
            Dl::Rea(fall) => {
                if self.s.re_fall == Some(fall) && !p.ce_n && (o.dq_x != 0 || !o.dq_oe) {
                    self.report(Rule::Trea, t, format!("DQ not valid {} ps after RE_n fell", at - fall));
                }
            }
            Dl::Rhz => {
                if p.re_n && !p.ce_n && o.dq_oe && self.s.re_rise == Some(at - self.tim.max("tRHZ")) {
                    self.report(Rule::Trhz, t, "DQ still driven after tRHZ".into());
                }
            }
            Dl::Dqsd(_) | Dl::Dqsre(_) | Dl::Dqsq(_) | Dl::Dqshz(_) => self.ddr_deadline(t, d, o),
            Dl::Chz => {
                if p.ce_n && o.dq_oe && self.s.ce_rise == Some(at - self.tim.max("tCHZ")) {
                    self.report(Rule::Tchz, t, "DQ still driven after tCHZ".into());
                }
            }
        }
    }

    /// A WE_n latch edge (SDR) or its equivalent: classify, track the opcode state, return the cycle kind.
    pub(crate) fn note_cycle(&mut self, t: Ps, kind: Cyc, v: u8) {
        self.last_cyc = Some(kind);
        match kind {
            Cyc::Cmd => {
                self.last_op = v;
                self.op_addr_cnt = 0;
                self.op_data_cnt = 0;
                match v {
                    0x30 | 0x31 | 0x32 | 0x35 | 0x3F => {
                        self.s.confirm_rise = Some(t);
                        self.busy_class = Some(0);
                        self.arm(t + self.tim.max("tWB"), Dl::Wb(t));
                    }
                    0x10 | 0x11 | 0x15 => {
                        self.s.confirm_rise = Some(t);
                        self.busy_class = Some(1);
                        self.arm(t + self.tim.max("tWB"), Dl::Wb(t));
                    }
                    0xD0 | 0xD1 => {
                        self.s.confirm_rise = Some(t);
                        self.busy_class = Some(2);
                        self.arm(t + self.tim.max("tWB"), Dl::Wb(t));
                    }
                    0xFF | 0xFC | 0xFA => {
                        self.s.confirm_rise = Some(t);
                        self.arm(t + self.tim.max("tWB"), Dl::Wb(t));
                        // tRST by the operation that was running (measured from the latest legal R/B_n fall: defined here)
                        if let Some(c) = self.busy_class {
                            let m = crate::spec::trst_max(self.cfg.iface, self.cfg.mode)[c];
                            self.arm((t + self.tim.max("tWB") + m).saturating_add_signed(self.rst_tweak), Dl::Rst(t));
                        }
                        self.pending = if v == 0xFF && self.cfg.iface != Iface::NvDdr3 { Some((Iface::Sdr, 0)) } else { self.pending };
                        // the class of the interrupted operation stays in rst_class
                    }
                    // ZQ calibration starts at its LUN address cycle (6.27, 6.28), see the Addr arm
                    0xE2 => {
                        self.odt_bytes = [0; 4];
                        if self.cfg.iface == Iface::NvDdr {
                            self.report(Rule::OdtIface, t, "ODT Configure in the NV-DDR interface".into());
                        }
                    }
                    _ => {}
                }
            }
            Cyc::Addr => {
                self.op_addr_cnt += 1;
                self.s.addr_rise = Some(t);
                match self.last_op {
                    0xEC | 0xEE => {
                        self.s.confirm_rise = Some(t);
                        self.arm(t + self.tim.max("tWB"), Dl::Wb(t));
                    }
                    0xEF => self.feat_addr = v,
                    0xD9 | 0xF9 => {
                        self.s.confirm_rise = Some(t);
                        self.arm(t + self.tim.max("tWB"), Dl::Wb(t));
                    }
                    _ => {}
                }
            }
            Cyc::Din => {
                if self.last_op == 0xE2 {
                    // ODT Configure data M0 M1 Rtt1 Rtt2 (each byte twice in the NV-DDR2 / NV-DDR3 interfaces)
                    let dup = if self.cfg.iface == Iface::Sdr { 1 } else { 2 };
                    if self.op_data_cnt % dup == 0 && self.op_data_cnt / dup < 4 {
                        self.odt_bytes[(self.op_data_cnt / dup) as usize] = v;
                    }
                    self.op_data_cnt += 1;
                    if self.op_data_cnt == 4 * dup {
                        let [_, _, r1, r2] = self.odt_bytes;
                        if (r1 >> 4) > 5 || (r1 & 0xF) > 5 || (r2 & 0xF) > 5 || (r2 >> 4) != 0 {
                            self.report(Rule::OdtRtt, t, format!("ODT Configure Rtt1 {r1:#04x} Rtt2 {r2:#04x}: reserved value"));
                        }
                        self.s.odt_end = Some(t);
                    }
                }
                if self.last_op == 0xEF {
                    let dup = if self.cfg.iface == Iface::Sdr { 1 } else { 2 };
                    if self.op_data_cnt % dup == 0 && self.op_data_cnt / dup < 4 {
                        self.feat_bytes[(self.op_data_cnt / dup) as usize] = v;
                    }
                    self.op_data_cnt += 1;
                    if self.op_data_cnt == 4 * dup {
                        self.s.confirm_rise = Some(t);
                        self.arm(t + self.tim.max("tWB"), Dl::Wb(t));
                        if self.feat_addr == 0x01 {
                            let p1 = self.feat_bytes[0];
                            let mode = (p1 & 0x0F) as u32 | (((p1 >> 7) & 1) as u32) << 4;
                            let iface = match (p1 >> 4) & 3 {
                                0 => Iface::Sdr,
                                1 => Iface::NvDdr,
                                2 => Iface::NvDdr2,
                                _ => Iface::NvDdr3,
                            };
                            self.pending = Some((iface, mode));
                            self.s.itc_start = Some(t);
                        }
                    }
                }
            }
        }
    }

    fn hold_checks(&mut self, t: Ps, q: &PinsIn, p: &PinsIn, dq_changed: bool) {
        if self.cfg.iface == Iface::NvDdr {
            if !q.ce_n && p.ce_n {
                self.chk_min(Rule::Tch, "tCH", t, self.s.we_rise, "CE_n hold");
            }
            return self.nvddr_hold(t, q, p, dq_changed);
        }
        let ddr = self.cfg.iface != Iface::Sdr;
        let we = self.s.we_rise;
        if q.cle != p.cle {
            self.chk_min(Rule::Tclh, if ddr { "tCALH" } else { "tCLH" }, t, we, "CLE hold");
        }
        if q.ale != p.ale {
            self.chk_min(Rule::Talh, if ddr { "tCALH" } else { "tALH" }, t, we, "ALE hold");
        }
        if !q.ce_n && p.ce_n {
            self.chk_min(Rule::Tch, "tCH", t, we, "CE_n hold");
            // outputs must reach Hi-Z within tCHZ
            let d = self.tim.max("tCHZ");
            self.arm(t + d, Dl::Chz);
        }
        if dq_changed {
            self.chk_min(Rule::Tdh, if ddr { "tCAH" } else { "tDH" }, t, we, "DQ hold");
        }
        if ddr {
            self.ddr_hold(t, q, p, dq_changed);
        }
    }

    pub(crate) fn we_edges(&mut self, t: Ps, q: &PinsIn, p: &PinsIn, o: &PinsOut) {
        let ddr = self.cfg.iface != Iface::Sdr;
        let (n_cls, n_clh, n_als, n_alh, n_ds) = if ddr { ("tCALS", "tCALH", "tCALS", "tCALH", "tCAS") } else { ("tCLS", "tCLH", "tALS", "tALH", "tDS") };
        let _ = (n_clh, n_alh);
        let sel = !p.ce_n;
        if q.we_n && !p.we_n {
            // WE_n falls: a cycle starts
            if sel {
                self.chk_min(Rule::Twh, "tWH", t, self.s.we_rise, "WE_n high time");
                self.chk_min(Rule::Trhw, "tRHW", t, self.s.last_re_cycle, "data out to WE_n");
                self.chk_min(Rule::Tww, "tWW", t, self.s.wp_chg, "WP_n to command");
                if let Some(c) = self.s.confirm_rise {
                    self.chk_min_v(Rule::Twb, "tWB", self.tim.max_fs("tWB").unwrap_or(0) + 0, t, Some(c), "after confirm");
                }
                if let Some(i) = self.s.itc_start {
                    let l = self.tim.max_fs("tITC").unwrap_or(0);
                    self.chk_min_v(Rule::Titc, "tITC", l, t, Some(i), "after interface change");
                }
                if let Some(e) = self.s.odt_end.take()
                    && let Some(l) = self.tim.min_fs("tODT")
                {
                    self.chk_min_v(Rule::Todt, "tODT", l, t, Some(e), "Rtt2 cycle of ODT Configure to the next cycle");
                }
            }
            self.s.we_fall = Some(t);
        }
        if !q.we_n && p.we_n && sel {
            // latch edge
            let kind = if p.cle && !p.ale {
                Some(Cyc::Cmd)
            } else if p.ale && !p.cle {
                Some(Cyc::Addr)
            } else if !p.ale && !p.cle && !ddr {
                Some(Cyc::Din)
            } else {
                None
            };
            self.chk_min(Rule::Twp, "tWP", t, self.s.we_fall, "WE_n low pulse");
            self.chk_min(Rule::Tcs, "tCS", t, self.s.ce_fall, "CE_n setup");
            self.chk_min(Rule::Twc, "tWC", t, self.s.we_rise.filter(|&r| self.s.ce_rise.is_none_or(|c| c < r)), "WE_n cycle");
            self.chk_min(Rule::Tds, n_ds, t, self.s.dq_chg, "DQ setup");
            match kind {
                Some(Cyc::Cmd) => {
                    self.chk_min(Rule::Tcls, n_cls, t, self.s.cle_rise, "CLE setup");
                    if p.dq_x != 0 {
                        self.report(Rule::DqX, t, "DQ unknown at a command latch".into());
                    }
                }
                Some(Cyc::Addr) => {
                    self.chk_min(Rule::Tals, n_als, t, self.s.ale_rise, "ALE setup");
                    if p.dq_x != 0 {
                        self.report(Rule::DqX, t, "DQ unknown at an address latch".into());
                    }
                }
                Some(Cyc::Din) => {
                    self.chk_min(Rule::Tcls, n_cls, t, self.s.cle_fall, "CLE low setup");
                    self.chk_min(Rule::Tals, n_als, t, self.s.ale_fall, "ALE low setup");
                    if self.ce_high_long {
                        self.chk_min(Rule::Tcs3, "tCS3", t, self.s.ce_fall, "CE_n setup (data input)");
                    }
                    if self.last_cyc == Some(Cyc::Addr) {
                        // tADL: from the last address cycle's WE_n rise to the WE_n fall of the first data cycle (defined here)
                        if let (Some(a), Some(f)) = (self.s.addr_rise, self.s.we_fall) {
                            self.chk_min(Rule::Tadl, "tADL", f, Some(a), "address to data");
                        }
                    }
                }
                None => {}
            }
            if let Some(k) = kind {
                let latched_busy = !o.rb_n && !matches!((k, p.dq), (Cyc::Cmd, 0x70 | 0x78 | 0xFF | 0xFC | 0xFA));
                if latched_busy {
                    self.report(Rule::BusyCmd, t, format!("cycle {k:?} {:#04x} while R/B_n low", p.dq));
                }
                self.note_cycle(t, k, p.dq);
            }
            self.s.we_rise = Some(t);
        }
    }

    /// Checks of the first RE_n fall of a data output sequence (shared by every interface).
    pub(crate) fn re_start_checks(&mut self, t: Ps) {
        self.chk_min(Rule::Tclr, "tCLR", t, self.s.cle_fall, "CLE to RE_n");
            self.chk_min(Rule::Tar, "tAR", t, self.s.ale_fall, "ALE to RE_n");
            let rid = self.last_op == 0x90;
            if self.ce_high_long {
                let name = if rid { "tCR2 (Read ID)" } else { "tCR2" };
                self.chk_min(Rule::Tcr2, name, t, self.s.ce_fall, "CE_n to RE_n (after >1 us high)");
            } else {
                self.chk_min(Rule::Tcr, "tCR", t, self.s.ce_fall, "CE_n to RE_n");
            }
            self.chk_min(Rule::Trr, "tRR", t, self.s.rb_rise, "R/B_n to RE_n");
            match self.last_op {
                0x70 | 0x78 | 0x90 if self.last_cyc != Some(Cyc::Din) => {
                    self.chk_min(Rule::Twhr, "tWHR", t, self.s.we_rise, "WE_n to RE_n");
                }
                0xE0 => {
                    let l = self.cfg.tccs as i64 * 1000;
                    self.chk_min_v(Rule::Tccs, "tCCS", l, t, self.s.we_rise, "WE_n to RE_n");
                }
                _ => {}
            }
    }

    fn sdr_edges(&mut self, t: Ps, q: &PinsIn, p: &PinsIn, _qo: &PinsOut, o: &PinsOut) {
        let sel = !p.ce_n;
        self.we_edges(t, q, p, o);
        if q.re_n && !p.re_n && sel {
            self.chk_min(Rule::Trc, "tRC", t, self.s.re_fall, "RE_n cycle");
            self.chk_min(Rule::Treh, "tREH", t, self.s.re_rise, "RE_n high time");
            self.re_start_checks(t);
            self.s.re_fall = Some(t);
            self.arm(t + self.tim.max("tREA"), Dl::Rea(t));
            self.dq_valid_since_fall = false;
            self.s.last_re_cycle = None;
        }
        if !q.re_n && p.re_n && sel {
            self.chk_min(Rule::Trp, "tRP", t, self.s.re_fall, "RE_n low pulse");
            self.s.re_rise = Some(t);
            self.s.last_re_cycle = Some(t);
            let d = self.tim.max("tRHZ");
            self.arm(t + d, Dl::Rhz);
        }
        // data-out validity: DQ must not go unknown before tRLOH(min) after RE_n fell
        if let Some(f) = self.s.re_fall
            && !p.ce_n
            && !p.re_n
            && _qo.dq_oe
            && _qo.dq_x == 0
            && o.dq_x != 0
        {
            self.chk_min(Rule::Trloh, "tRLOH", t, Some(f), "DQ hold after RE_n fall");
        }
    }
}
