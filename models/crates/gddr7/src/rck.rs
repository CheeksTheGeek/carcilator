// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The RCK output waveform of one channel (JESD239F §6.9, §5.2, §6.14 / §6.15) and the host-side checks of it.
//!
//! The device drives RCK_t / RCK_c as a sequence of phases whose boundaries are exact picoseconds (asynchronous ones: tRCK2LZ, tRCK2HZ,
//! the always-on restarts) or WCK edges (synchronous ones: RCKEN, RCK_LS, RCKSTOP_LAT):
//!
//! ```text
//!   High-Z --tRCK2LZ--> static (t low, c high) --RCKEN--> half rate (RCK_LS) --> WCK rate --RCKSTOP_LAT--> static --tRCK2HZ--> High-Z
//! ```
//!
//! *Half rate* toggles on every rising WCK edge (4 RCK cycles in 2 CK4), *WCK rate* follows the WCK level (RCK_t = WCK_t, no analog delay),
//! *CK4 rate* (CA training) toggles every second rising WCK edge. In RCK always-on mode and in CA training the RCK goes from High-Z straight to
//! toggling (§6.9.1, §5.2).
//!
//! The host-side checks observe the generated waveform and the events that started it. Every check is a named rule (docs/design/gddr7.md):
//! tRCK2LZ, tRCK_ST, RCK(ls), tRCK_HS, tRCKPST, tRCK2HZ, tRCK_AON_CATX, tRCK_AON_SLX, tCATE2RCK, tSLXCAT2RCK, RCK(catx_stop), RCK(sleep).
//! A device output that the specification leaves to the vendor (tRCK2LZ, tRCK2HZ, tCATE, tSLX_CAT) is the profile value (defined here); the
//! limits that the specification prints (tRCK_ST >= 4 nCK4, tRCKPST >= 2 nCK4, the formulas of Table 150 notes 82 / 83) are exact.
//!
//! [`RckDefect`] makes a device whose waveform is off by exactly one step from a limit, so that the checks and the negative runs have something
//! to catch; the nominal device sits exactly AT every limit it has to meet.

use crate::level::Level;
use crate::rules::Rule;

/// A defect of the device waveform: the quantity named by the kind is forced to `limit + delta` (delta 0 = exactly at the limit; the unit of
/// delta is given per kind: ps or WCK edges).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RckDefect {
    /// RCK leaves High-Z `tRCK2LZ(max) + delta` ps after the start command (ps).
    Lz,
    /// The static preamble lasts `4 nCK4 + delta` WCK edges (tRCK_ST min).
    StaticPre,
    /// The half-rate preamble lasts `RCK_LS + delta` WCK edges.
    LsLen,
    /// The high-speed preamble before the first data lasts `tRCK_HS(min) + delta` WCK edges.
    HsPre,
    /// The high-speed postamble after the last data lasts `tRCKPST(min) + delta` WCK edges.
    Postamble,
    /// The static postamble lasts `tRCK2HZ(max) + delta` ps.
    Hz,
    /// After CATX the always-on RCK restarts `tCATX + tCSP_POST + delta` ps later (ps).
    AonCatx,
    /// After a sleep exit the always-on RCK restarts `tSLX + tCSP_PRE + tCSP_POST + delta` ps later (ps).
    AonSlx,
    /// The CK4-rate RCK starts `tCATE + tADR - tCK4 + delta` ps after the CA training entry (ps).
    Cate2Rck,
    /// The CK4-rate RCK starts `tSLX_CAT + tADR - tCK4 + delta` ps after a sleep exit into CA training (ps).
    SlxCat2Rck,
    /// The CK4-rate RCK stops `tCATX + delta` ps after CATX (ps; command RCK modes).
    CatxStop,
    /// The RCK stops `tCPDED + delta` ps after SLE / SRSE (ps).
    SleepStop,
}

impl RckDefect {
    pub const ALL: [RckDefect; 12] = [
        RckDefect::Lz,
        RckDefect::StaticPre,
        RckDefect::LsLen,
        RckDefect::HsPre,
        RckDefect::Postamble,
        RckDefect::Hz,
        RckDefect::AonCatx,
        RckDefect::AonSlx,
        RckDefect::Cate2Rck,
        RckDefect::SlxCat2Rck,
        RckDefect::CatxStop,
        RckDefect::SleepStop,
    ];
    /// The rule that exposes the defect.
    pub fn rule(self) -> Rule {
        match self {
            RckDefect::Lz => Rule::tRCK2LZ,
            RckDefect::StaticPre => Rule::tRCK_ST,
            RckDefect::LsLen => Rule::RCK_ls,
            RckDefect::HsPre => Rule::tRCK_HS,
            RckDefect::Postamble => Rule::tRCKPST,
            RckDefect::Hz => Rule::tRCK2HZ,
            RckDefect::AonCatx => Rule::tRCK_AON_CATX,
            RckDefect::AonSlx => Rule::tRCK_AON_SLX,
            RckDefect::Cate2Rck => Rule::tCATE2RCK,
            RckDefect::SlxCat2Rck => Rule::tSLXCAT2RCK,
            RckDefect::CatxStop => Rule::RCK_catx_stop,
            RckDefect::SleepStop => Rule::RCK_sleep,
        }
    }
    /// The unit of `delta`: picoseconds (true) or WCK edges (false).
    pub fn in_ps(self) -> bool {
        !matches!(self, RckDefect::StaticPre | RckDefect::LsLen | RckDefect::HsPre | RckDefect::Postamble)
    }
    /// The delta that puts the quantity one step beyond its limit (max limits: +1, min limits: -1; ps or WCK edges as the kind states).
    pub fn violating_delta(self) -> i64 {
        match self {
            RckDefect::Lz | RckDefect::Hz | RckDefect::AonCatx | RckDefect::AonSlx | RckDefect::Cate2Rck | RckDefect::SlxCat2Rck | RckDefect::CatxStop | RckDefect::SleepStop => 1,
            RckDefect::StaticPre | RckDefect::HsPre | RckDefect::Postamble | RckDefect::LsLen => -1,
        }
    }
    /// 1-based index (the E2E testbench parameter RCK_DEFECT).
    pub fn from_index(i: u32) -> Option<RckDefect> {
        RckDefect::ALL.get((i as usize).wrapping_sub(1)).copied()
    }
}

/// The limits the checks use (picoseconds unless stated); filled from [`crate::profile::Timings`].
#[derive(Clone, Copy, Debug, Default)]
pub struct RckLim {
    pub tck4: i64,
    /// tRCK2LZ (max) and tRCK2HZ (max): Table 150 prints both as vendor maxima, the profile values (defined here).
    pub lz: i64,
    pub hz: i64,
    pub cate2rck: i64,
    pub slxcat2rck: i64,
    pub aon_catx: i64,
    pub aon_slx: i64,
    pub catx_stop: i64,
    /// tRCK_HS(min) in nCK4.
    pub hs_min: i64,
}

/// A phase of the RCK pins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RckPhase {
    HiZ,
    /// RCK_t low, RCK_c high.
    Static,
    /// Half WCK rate (the RCK_LS preamble).
    Half,
    /// WCK rate.
    Full,
    /// CK4 rate (CA training).
    Ck4,
}

/// One phase boundary of the generated waveform (exact time).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RckSeg {
    pub t_ps: u64,
    pub phase: RckPhase,
}

/// What started an asynchronous run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trig {
    /// MR9 RCKMODE 00B -> 11B (within tMOD, §6.9.1: not a rule of this model).
    Mode,
    /// CATX with RCK always on.
    Catx,
    /// Sleep exit with RCK always on.
    Slx,
    /// CA training entry (CATE, power-up, parity block).
    Cate,
    /// Sleep exit into CA training.
    SlxCat,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// Started by a Read or RCKSTRT, ended by RCKSTOP.
    Cmd,
    /// Toggling at WCK rate from the start (always on).
    Aon,
    /// Toggling at CK4 rate (CA training).
    Cat,
}

#[derive(Clone, Debug)]
struct Run {
    kind: Kind,
    t0: u64,
    ls_checked: bool,
    drive_t: u64,
    /// Absolute deadline of the start (ps) and its rule.
    start_deadline: Option<(i64, Rule)>,
    start_flagged: bool,
    drive_seen: bool,
    /// Command runs: the rising edge at which the toggling starts, its time, the half-rate length (edges) and the length the host expects.
    tog_ridx: i64,
    tog_t: Option<u64>,
    ls_edges: i64,
    exp_ls: i64,
    hs_logged: bool,
    stop_ridx: Option<i64>,
    stop_t: Option<u64>,
    /// First data / end of the last burst (rising edge indices).
    first_data: Option<i64>,
    last_end: Option<i64>,
    /// The command-time rule of the same fault already fired (one fault, one report).
    flag_st: bool,
    flag_hs: bool,
    flag_pst: bool,
    /// Asynchronous end: static from `.0`, High-Z from `.1`; the deadline of the stop and its rule.
    ends: Option<(u64, u64)>,
    end_deadline: Option<(i64, Rule)>,
    end_flagged: bool,
    /// Command runs after the stop edge: High-Z from.
    hz_t: Option<u64>,
}

/// The RCK engine of a device.
#[derive(Clone, Debug)]
pub struct RckEngine {
    /// The runs in flight: a run in its postamble overlaps the preamble of the next one (Figure 87), so there can be two.
    runs: Vec<Run>,
    /// The limits the checks use (the checker's view, offset by the mutation hook) and the true limits the nominal device and the defects are built from.
    pub lim: RckLim,
    nom: RckLim,
    defect: Option<(RckDefect, i64)>,
    pub log: Vec<RckSeg>,
    findings: Vec<(Rule, String)>,
    /// RCK always-on is the programmed mode (MR9 RCKMODE = 11B).
    pub aon_wanted: bool,
}

fn lit(k: &str, v: i64) -> i64 {
    crate::mutation::lit(k, v)
}

impl RckEngine {
    pub fn new(nom: RckLim, lim: RckLim, defect: Option<(RckDefect, i64)>) -> RckEngine {
        RckEngine { runs: Vec::new(), lim, nom, defect, log: Vec::new(), findings: Vec::new(), aon_wanted: false }
    }

    /// The restart limit of an always-on RCK after a sleep exit with a WCK frequency change: tSLXFC more (Table 150 note 83: tSLX + tSLXFC + tCSP_PRE + tCSP_POST).
    pub fn set_aon_slx(&mut self, nom_ps: i64, lim_ps: i64) {
        self.nom.aon_slx = nom_ps;
        self.lim.aon_slx = lim_ps;
    }

    /// New clock rate: the limits of the new tCK4.
    pub fn set_limits(&mut self, nom: RckLim, lim: RckLim) {
        self.nom = nom;
        self.lim = lim;
    }

    /// The findings of the host-side checks since the last call.
    pub fn take_findings(&mut self) -> Vec<(Rule, String)> {
        std::mem::take(&mut self.findings)
    }

    fn defect_of(&self, d: RckDefect) -> Option<i64> {
        self.defect.filter(|x| x.0 == d).map(|x| x.1)
    }

    fn find(&mut self, r: Rule, msg: String) {
        self.findings.push((r, msg));
    }

    /// Is a run active (started, not yet High-Z)?
    pub fn active(&self) -> bool {
        !self.runs.is_empty()
    }

    fn hz_len(&self) -> i64 {
        self.nom.hz + self.defect_of(RckDefect::Hz).unwrap_or(0)
    }

    // ------------------------------------------------------------------------------------------------------------------ starts

    /// A Read (mode 01B) or RCKSTRT (mode 10B). `open_t` / `open_ridx`: the time and rising-edge index of the opening edge of the command's CK4
    /// cycle; `tog_ridx` the rising edge that opens cycle c + RCKEN; `ls_edges` RCK_LS in rising edges; `flag_st` / `flag_hs`: the command-time rules
    /// tRCK_ST / tRCK_HS fired for this start.
    pub fn start_cmd(&mut self, open_t: u64, open_ridx: i64, tog_ridx: i64, ls_edges: i64, flag_st: bool, flag_hs: bool) {
        let (lim, nom) = (self.lim, self.nom);
        let drive = open_t as i64 + nom.lz + self.defect_of(RckDefect::Lz).unwrap_or(0);
        let mut tog = tog_ridx;
        if let Some(d) = self.defect_of(RckDefect::StaticPre) {
            // the toggling starts `4 nCK4 + d` edges after the drive (ceil of the drive offset in edges)
            let twck = (nom.tck4 / 4).max(1);
            let lz_edges = (nom.lz + twck - 1) / twck;
            tog = open_ridx + lz_edges + 16 + d;
        }
        let ls = ls_edges + self.defect_of(RckDefect::LsLen).unwrap_or(0);
        // a run that has not been stopped is replaced; one in its postamble stays (Figure 87)
        self.runs.retain(|r| r.kind == Kind::Cmd && r.stop_ridx.is_some());
        self.runs.push(Run {
            kind: Kind::Cmd,
            t0: open_t,
            ls_checked: false,
            drive_t: drive.max(0) as u64,
            start_deadline: Some((open_t as i64 + lim.lz, Rule::tRCK2LZ)),
            start_flagged: false,
            drive_seen: false,
            tog_ridx: tog,
            tog_t: None,
            ls_edges: ls,
            exp_ls: ls_edges,
            hs_logged: false,
            stop_ridx: None,
            stop_t: None,
            first_data: None,
            last_end: None,
            flag_st,
            flag_hs,
            flag_pst: false,
            ends: None,
            end_deadline: None,
            end_flagged: false,
            hz_t: None,
        });
    }

    /// A Read while a command run is active: the first data opens at rising edge `open`, the burst (with the DQE tail) ends at `end`. The
    /// tRCK_HS(min) check of the generated waveform runs here (the preamble is complete in the plan).
    pub fn read(&mut self, open: i64, end: i64, flag_hs: bool) {
        let hs_def = self.defect_of(RckDefect::HsPre);
        let (hs_min, hs_nom) = (self.lim.hs_min, self.nom.hs_min);
        let mut msg = None;
        if let Some(r) = self.runs.iter_mut().rev().find(|r| r.kind == Kind::Cmd && r.stop_ridx.is_none()) {
            if r.first_data.is_none() {
                r.first_data = Some(open);
                r.flag_hs |= flag_hs;
                if let Some(d) = hs_def {
                    r.tog_ridx = open - (hs_nom * 4 + d) - r.ls_edges;
                }
                let hs = open - (r.tog_ridx + r.ls_edges);
                if hs < hs_min * 4 && !r.flag_hs {
                    msg = Some(format!("high-speed preamble of {hs} WCK edges before the first data, tRCK_HS(min) = {} nCK4 = {} edges", hs_min, hs_min * 4));
                }
            }
            r.last_end = Some(r.last_end.map_or(end, |e| e.max(end)));
        }
        if let Some(m) = msg {
            self.find(Rule::tRCK_HS, m);
        }
    }

    /// RCKSTOP: `stop_ridx` is the rising edge at which RCKSTOP_LAT expires; `flag_pst`: the command-time rule tRD2RCKSTOP fired.
    pub fn stop_cmd(&mut self, stop_ridx: i64, flag_pst: bool) {
        let d = self.defect_of(RckDefect::Postamble);
        if let Some(r) = self.runs.iter_mut().rev().find(|r| r.kind == Kind::Cmd && r.stop_ridx.is_none()) {
            let mut s = stop_ridx;
            if let (Some(d), Some(end)) = (d, r.last_end) {
                s = end + 8 + d;
            }
            r.stop_ridx = Some(s);
            r.flag_pst = flag_pst;
        }
    }

    /// An asynchronous start (always-on, CA training). The nominal device toggles `tRCK2LZ` after the event; the limit of the rule is the one of the
    /// trigger (Table 150 notes 82 / 83, Figures 24 / 25).
    pub fn async_start(&mut self, cat: bool, t0: u64, trig: Trig) {
        let (lim, nom) = (self.lim, self.nom);
        let (limit, chk, def, rule) = match trig {
            Trig::Mode => (i64::MAX / 4, i64::MAX / 4, RckDefect::Lz, None),
            Trig::Catx => (nom.aon_catx, lim.aon_catx, RckDefect::AonCatx, Some(Rule::tRCK_AON_CATX)),
            Trig::Slx => (nom.aon_slx, lim.aon_slx, RckDefect::AonSlx, Some(Rule::tRCK_AON_SLX)),
            Trig::Cate => (nom.cate2rck, lim.cate2rck, RckDefect::Cate2Rck, Some(Rule::tCATE2RCK)),
            Trig::SlxCat => (nom.slxcat2rck, lim.slxcat2rck, RckDefect::SlxCat2Rck, Some(Rule::tSLXCAT2RCK)),
        };
        let on = match (rule, self.defect_of(def)) {
            (Some(_), Some(d)) => limit + d,
            _ => nom.lz,
        };
        self.runs.clear();
        self.runs.push(Run {
            kind: if cat { Kind::Cat } else { Kind::Aon },
            t0,
            ls_checked: true,
            drive_t: (t0 as i64 + on).max(0) as u64,
            start_deadline: rule.map(|r| (t0 as i64 + chk, r)),
            start_flagged: false,
            drive_seen: false,
            tog_ridx: 0,
            tog_t: None,
            ls_edges: 0,
            exp_ls: 0,
            hs_logged: true,
            stop_ridx: None,
            stop_t: None,
            first_data: None,
            last_end: None,
            flag_st: true,
            flag_hs: true,
            flag_pst: true,
            ends: None,
            end_deadline: None,
            end_flagged: false,
            hz_t: None,
        });
    }

    /// An asynchronous end of the running run: static from `t0` (nominal) and High-Z `tRCK2HZ` later; `rule` and its limits (`nom_limit` the true one
    /// the defect is built from, `chk_limit` the one the check uses) belong to the event (tCPDED after SLE / SRSE, tCATX after CATX); `None` = no
    /// rule (MR9 11B -> 00B).
    pub fn async_stop(&mut self, t0: u64, rule: Option<Rule>, nom_limit: i64, chk_limit: i64) {
        let def = match rule {
            Some(Rule::RCK_sleep) => self.defect_of(RckDefect::SleepStop),
            Some(Rule::RCK_catx_stop) => self.defect_of(RckDefect::CatxStop),
            _ => None,
        };
        let hz = self.hz_len();
        if let Some(r) = self.runs.last_mut() {
            let stop = match def {
                Some(d) => t0 as i64 + nom_limit + d,
                None => t0 as i64,
            };
            let s = stop.max(0) as u64;
            r.ends = Some((s, (s as i64 + hz).max(0) as u64));
            r.end_deadline = rule.map(|x| (t0 as i64 + chk_limit, x));
            r.t0 = t0;
        }
    }

    /// Forget the run (reset).
    pub fn clear(&mut self) {
        self.runs.clear();
    }

    // ------------------------------------------------------------------------------------------------------------------ time

    /// A rising WCK edge `ridx` at time `t`.
    pub fn on_rising(&mut self, t: u64, ridx: i64) {
        let lim = self.lim;
        let hz = self.hz_len();
        let mut found: Vec<(Rule, String)> = Vec::new();
        let mut segs: Vec<RckSeg> = Vec::new();
        for r in self.runs.iter_mut().filter(|r| r.kind == Kind::Cmd) {
            if r.tog_t.is_none() && ridx >= r.tog_ridx && r.stop_t.is_none() {
                r.tog_t = Some(t);
                segs.push(RckSeg { t_ps: t, phase: if r.ls_edges > 0 { RckPhase::Half } else { RckPhase::Full } });
                let st = t as i64 - r.drive_t as i64;
                let min = lit("tRCK_ST_nck4", 4) * lim.tck4;
                if st < min && !r.flag_st {
                    found.push((Rule::tRCK_ST, format!("static preamble of {st} ps (RCK driven at {} ps, toggling at {t} ps), tRCK_ST = 4 nCK4 = {min} ps", r.drive_t)));
                }
                if r.ls_edges == 0 {
                    r.hs_logged = true;
                }
            }
            if r.tog_t.is_some() && !r.hs_logged && ridx >= r.tog_ridx + r.ls_edges {
                r.hs_logged = true;
                segs.push(RckSeg { t_ps: t, phase: RckPhase::Full });
            }
            if r.tog_t.is_some() && !r.ls_checked && ridx >= r.tog_ridx + r.ls_edges.max(r.exp_ls) {
                r.ls_checked = true;
                if r.ls_edges != r.exp_ls {
                    found.push((Rule::RCK_ls, format!("half-rate preamble of {} rising WCK edges ({} RCK cycles), RCK_LS = {} edges", r.ls_edges, r.ls_edges / 2, r.exp_ls)));
                }
            }
            if r.stop_ridx == Some(ridx) && r.stop_t.is_none() {
                r.stop_t = Some(t);
                r.hz_t = Some((t as i64 + hz).max(0) as u64);
                segs.push(RckSeg { t_ps: t, phase: RckPhase::Static });
                if let Some(end) = r.last_end {
                    let post = ridx - end;
                    let min = lit("tRCKPST_nck4", 2) * 4;
                    if post < min && !r.flag_pst {
                        found.push((Rule::tRCKPST, format!("high-speed postamble of {post} WCK edges after the last data, tRCKPST(min) = 2 nCK4 = {min} edges")));
                    }
                }
                let st = r.hz_t.unwrap() as i64 - t as i64;
                if st != lim.hz {
                    found.push((Rule::tRCK2HZ, format!("static postamble of {st} ps before High-Z, tRCK2HZ = {} ps (at least, §6.9 item 4; at most, Table 150)", lim.hz)));
                }
            }
        }
        for s in segs {
            self.log.push(s);
        }
        for (r, m) in found {
            self.find(r, m);
        }
    }

    /// Advance the time-based transitions and deadlines to `t` (any eval).
    pub fn poll(&mut self, t: u64) {
        let lim = self.lim;
        let mut found: Vec<(Rule, String)> = Vec::new();
        let mut segs: Vec<RckSeg> = Vec::new();
        let mut finished = vec![false; self.runs.len()];
        let mut hiz: Vec<u64> = Vec::new();
        for (ri, r) in self.runs.iter_mut().enumerate() {
            // the start
            if let Some((dl, rule)) = r.start_deadline {
                if !r.start_flagged && r.drive_t as i64 > dl && (t as i64) > dl {
                    r.start_flagged = true;
                    found.push((rule, format!("RCK starts {} ps after the event at {} ps, limit {} ps", r.drive_t as i64 - r.t0 as i64, r.t0, dl - r.t0 as i64)));
                }
            }
            if !r.drive_seen && t >= r.drive_t {
                r.drive_seen = true;
                let ph = match r.kind {
                    Kind::Cmd => RckPhase::Static,
                    Kind::Aon => RckPhase::Full,
                    Kind::Cat => RckPhase::Ck4,
                };
                segs.push(RckSeg { t_ps: r.drive_t, phase: ph });
            }
            // the asynchronous end
            if let Some((s, hz)) = r.ends {
                if let Some((dl, rule)) = r.end_deadline {
                    if !r.end_flagged && s as i64 > dl && (t as i64) > dl {
                        r.end_flagged = true;
                        found.push((rule, format!("RCK still toggling {} ps after the event at {} ps, limit {} ps", s as i64 - r.t0 as i64, r.t0, dl - r.t0 as i64)));
                    }
                }
                if t >= s && r.stop_t.is_none() {
                    r.stop_t = Some(s);
                    segs.push(RckSeg { t_ps: s, phase: RckPhase::Static });
                    let st = hz as i64 - s as i64;
                    if st != lim.hz {
                        found.push((Rule::tRCK2HZ, format!("static postamble of {st} ps before High-Z, tRCK2HZ = {} ps (at least, §6.9 item 4; at most, Table 150)", lim.hz)));
                    }
                }
                if t >= hz {
                    hiz.push(hz);
                    finished[ri] = true;
                }
            }
            if let Some(hz) = r.hz_t {
                if t >= hz {
                    hiz.push(hz);
                    finished[ri] = true;
                }
            }
        }
        for s in segs {
            self.log.push(s);
        }
        for (r, m) in found {
            self.find(r, m);
        }
        let mut i = 0;
        self.runs.retain(|_| {
            i += 1;
            !finished[i - 1]
        });
        // the pins go High-Z only when no other run (a restart overlapping the static postamble, Figure 87) drives them
        for h in hiz {
            if self.driving(h, 0).0 == RckPhase::HiZ {
                self.log.push(RckSeg { t_ps: h, phase: RckPhase::HiZ });
            }
        }
    }

    // ------------------------------------------------------------------------------------------------------------------ pins

    /// The phase of one run at time `t`.
    fn run_phase(r: &Run, t: u64, ridx: i64) -> RckPhase {
        if t < r.drive_t {
            return RckPhase::HiZ;
        }
        if let Some((_, hz)) = r.ends {
            if t >= hz {
                return RckPhase::HiZ;
            }
        }
        if let Some(hz) = r.hz_t {
            if t >= hz {
                return RckPhase::HiZ;
            }
        }
        if r.stop_t.is_some() || r.ends.is_some_and(|(s, _)| t >= s) {
            return RckPhase::Static;
        }
        match r.kind {
            Kind::Aon => RckPhase::Full,
            Kind::Cat => RckPhase::Ck4,
            Kind::Cmd => {
                if r.tog_t.is_none() {
                    RckPhase::Static
                } else if ridx < r.tog_ridx + r.ls_edges {
                    RckPhase::Half
                } else {
                    RckPhase::Full
                }
            }
        }
    }

    /// The phase at time `t` (`ridx`: the last rising edge seen) and the run that drives it: the newest run that has started; an older run still in its
    /// static postamble carries the pins until then.
    pub fn phase(&self, t: u64, ridx: i64) -> RckPhase {
        self.driving(t, ridx).0
    }

    fn driving(&self, t: u64, ridx: i64) -> (RckPhase, Option<&Run>) {
        for r in self.runs.iter().rev() {
            let ph = Self::run_phase(r, t, ridx);
            if ph != RckPhase::HiZ {
                return (ph, Some(r));
            }
        }
        (RckPhase::HiZ, None)
    }

    /// The pin levels: (RCK_t, RCK_c) as `Some(level)` when driven. `single_ended`: RCK_c is High-Z (MR12 OP10 = 0B, command / always-on runs
    /// only: CA training is always differential full swing); `half_swing`: PAM3 RCKLEVEL = 1B, low = 0 (MR12 OP11).
    pub fn pins(&self, t: u64, ridx: i64, wck_high: Option<bool>, single_ended: bool, half_swing: bool) -> (Option<Level>, Option<Level>) {
        let (ph, run) = self.driving(t, ridx);
        let cat = run.is_some_and(|r| r.kind == Kind::Cat);
        let (lo, hi) = if half_swing && !cat { (Level::Z0, Level::P1) } else { (Level::M1, Level::P1) };
        let high = match ph {
            RckPhase::HiZ => return (None, None),
            RckPhase::Static => false,
            RckPhase::Half => {
                let tg = run.map_or(0, |r| r.tog_ridx);
                (ridx - tg) % 2 == 0
            }
            RckPhase::Full => wck_high.unwrap_or(false),
            RckPhase::Ck4 => (ridx >> 1) & 1 == 0,
        };
        let (a, b) = if high { (hi, lo) } else { (lo, hi) };
        (Some(a), if single_ended && !cat { None } else { Some(b) })
    }
}
