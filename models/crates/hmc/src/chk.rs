// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The HMC rule checker. It sees both directions of one link as sequences of beats at the transmitter side of each end (before any corruption on the wire), the sideband pins
//! (P_RST_N, LxRXPS, LxTXPS) and, optionally, the vault / bank the cube selected for each request. A beat is `k` (0 idle / pulled, 1 PRBS, 2 TS1, 3 FLIT) with a 128-bit FLIT
//! for `k = 3` (a FLIT of zeros is a NULL FLIT). Direction `H2C` is host to cube (requests), `C2H` cube to host (responses). `wire_hit` tells the checker that the beat at that time
//! was corrupted on the wire (the testbench's ground truth): such a packet is a legal link error, only the recovery is judged.
//! Every violation is reported with the time of the beat or pin event that exposes it, in picoseconds.

use crate::addr::Map;
use crate::cmd::{self, Kind};
use crate::cube::{Cube, CubeCfg};
use crate::mutation::{lim, limu, off};
use crate::phy::LineChk;
use crate::pkt::{CrcState, Flit, Packet, Rev, rtc_tokens};
use crate::rules::Rule;
use crate::timing_gen as tm;
use periph::rules::Violation;
use std::collections::{HashMap, VecDeque};

pub const H2C: usize = 0;
pub const C2H: usize = 1;

#[derive(Clone, Debug)]
pub struct ChkCfg {
    pub rev: Rev,
    pub cube_id: u8,
    /// programmed IRTRY packets per stream of each transmitter (H2C, C2H)
    pub irtry_tx: [u32; 2],
    /// input buffer of the receiver of each direction (tokens it announced; the credit cap of FC2)
    pub rx_cap: [u32; 2],
    /// FLITs of the largest response the host expects (FC3: grant at least this + 6 tokens)
    pub max_resp_flits: u32,
    pub clk_ps: u64,
    /// LK5 / LK8 window in clocks
    pub retry_window: u64,
    /// response watchdog (TX2) in ps
    pub watchdog_ps: u64,
    /// the host deliberately sends invalid requests: PK3 / PK2 / CUB of requests are then judged by the cube's ERRSTAT only
    pub stress_invalid: bool,
    pub open_loop: bool,
    /// the cube memory model of the golden reference
    pub cube: CubeCfg,
    pub functional: bool,
    /// TS1 sequence field increments every this many characters, per direction (1, 2 or 4: the programmable option of the HMC transmitter, HMC 2.1 Training Sequence)
    pub ts1_hold: [u32; 2],
}

impl ChkCfg {
    pub fn new(rev: Rev) -> ChkCfg {
        let cube = CubeCfg::new(rev);
        ChkCfg {
            rev,
            cube_id: cube.cube_id,
            irtry_tx: [6, 6],
            rx_cap: [128, 128],
            max_resp_flits: 9,
            clk_ps: 640,
            retry_window: 64,
            watchdog_ps: 2_000_000,
            stress_invalid: false,
            open_loop: false,
            cube,
            functional: true,
            ts1_hold: [1, 1],
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pin {
    Rst,
    Rxps,
    Txps,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Cond {
    CubeKind(u8),
    TxpsEdge,
    IrtryStart(usize),
    IrtryClear(usize),
}

struct Pend {
    rule: Rule,
    due: u64,
    cond: Cond,
    msg: String,
}

#[derive(Default)]
struct Side {
    asm: Vec<Flit>,
    asm_len: usize,
    asm_t: u64,
    hit_asm: bool,
    hit_next: bool,
    phase: u8,
    nulls: u32,
    seen_packet: bool,
    seq_prev: u8,
    frp_pos: u32,
    saved: VecDeque<Packet>,
    // retry
    irtry_len: u32,
    irtry_kind: u8, // 1 start, 2 clear
    /// the receiver of this direction is in error abort mode (a StartRetry stream was sent / is due and the ClearErrorAbort stream has not ended yet)
    rx_abort: bool,
    irtry_last_rrp: u16,
    /// the RRP of the opposite end's StartRetry stream: what this end's retry buffer retires before it retransmits
    retire_rrp: u16,
    replay: Option<(Vec<Packet>, usize)>,
    // tokens
    consumed: u64,
    granted_by_me: u64,
    // rrp
    frps_seen: Vec<u16>,
    rrp_idx: Option<usize>,
    first_req_seen: bool,
    first_pkt_seen: bool,
    tret_seen: bool,
}

/// tQUIESCE: the quiet time after the last request that makes sleep entry legal although a response is missing. HMC 2.1 Power State Management names it and gives no value:
/// defined here (10 us).
pub const TQUIESCE_PS: u64 = 10_000_000;

pub struct Checker {
    pub cfg: ChkCfg,
    s: [Side; 2],
    pub violations: Vec<Violation<Rule>>,
    pend: Vec<Pend>,
    golden: Cube,
    outstanding: HashMap<u16, VecDeque<(u64, Packet, Option<Packet>)>>,
    mode_out: bool,
    obs_q: VecDeque<(u8, u8)>,
    // training times
    h_null: Option<u64>,
    h_ts1: Option<u64>,
    h_null2: Option<u64>,
    c_null: bool,
    c_ts1: bool,
    c_null2: bool,
    // pins
    rst: bool,
    rst_fall: Option<u64>,
    rxps: bool,
    rxps_edge: Option<u64>,
    rxps_fall: Option<u64>,
    rxps_rise: Option<u64>,
    /// at the last LxRXPS fall: (time, a non-posted request was outstanding, time of the last request): judged by PS1 once the pulse is known to be a sleep
    sleep_snap: Option<(u64, bool, Option<u64>)>,
    last_req_t: Option<u64>,
    /// P_RST_N rose with LxRXPS low: the link is in down mode until LxRXPS rises (PS3); the violation is reported once per down period
    down_init: bool,
    down_reported: bool,
    txps_fall: Option<u64>,
    txps: bool,
    pub stats: Stats,
    /// the line-level judges of the two directions (`beat_line`)
    pub phy: [LineChk; 2],
}

#[derive(Default, Clone, Debug)]
pub struct Stats {
    pub packets: [u64; 2],
    pub requests: u64,
    pub responses: u64,
    pub retries: u64,
    pub replayed: u64,
    pub irtry_streams: u64,
    pub atomics: u64,
    pub reads_checked: u64,
    /// bit n set: a request with CMD n was answered and the answer judged equal to the golden cube's; the same for the response commands
    pub req_codes: u128,
    pub rsp_codes: u128,
}

fn flits_of(d: usize, p: &Packet) -> u32 {
    let _ = d;
    p.flits() as u32
}

impl Checker {
    pub fn new(cfg: ChkCfg) -> Checker {
        let golden = Cube::new(cfg.cube.clone());
        let mut s: [Side; 2] = Default::default();
        s[H2C].phase = 0;
        let mut phy = [LineChk::new(cfg.rev, cfg.clk_ps), LineChk::new(cfg.rev, cfg.clk_ps)];
        for d in 0..2 {
            phy[d].set_hold(cfg.ts1_hold[d]);
        }
        Checker {
            phy,
            cfg,
            s,
            violations: vec![],
            pend: vec![],
            golden,
            outstanding: HashMap::new(),
            mode_out: false,
            obs_q: VecDeque::new(),
            h_null: None,
            h_ts1: None,
            h_null2: None,
            c_null: false,
            c_ts1: false,
            c_null2: false,
            rst: true,
            rst_fall: None,
            rxps: true,
            rxps_edge: None,
            rxps_fall: None,
            rxps_rise: None,
            sleep_snap: None,
            last_req_t: None,
            down_init: false,
            down_reported: false,
            txps_fall: None,
            txps: true,
            stats: Stats::default(),
        }
    }

    fn v(&mut self, rule: Rule, t: u64, msg: String) {
        if off(rule.id()) {
            return;
        }
        self.violations.push(Violation { rule, t, msg });
    }

    /// The set of rule IDs reported, sorted and deduplicated.
    pub fn ids(&self) -> Vec<&'static str> {
        let mut v: Vec<&'static str> = self.violations.iter().map(|x| x.rule.id()).collect();
        v.sort_unstable();
        v.dedup();
        v
    }

    fn pending_check(&mut self, t: u64, ev: Option<Cond>) {
        let mut i = 0;
        while i < self.pend.len() {
            let sat = ev == Some(self.pend[i].cond);
            if sat && t <= self.pend[i].due {
                self.pend.remove(i);
                continue;
            }
            if t > self.pend[i].due {
                let p = self.pend.remove(i);
                self.v(p.rule, t, p.msg);
                continue;
            }
            i += 1;
        }
    }

    fn arm(&mut self, rule: Rule, due: u64, cond: Cond, msg: &str) {
        if !self.pend.iter().any(|p| p.rule == rule && p.cond == cond) {
            self.pend.push(Pend { rule, due, cond, msg: msg.to_string() });
        }
    }

    // ------------------------------------------------------------------ beats
    pub fn wire_hit(&mut self, _t: u64, d: usize) {
        if self.s[d].asm.is_empty() {
            self.s[d].hit_next = true;
        } else {
            self.s[d].hit_asm = true;
        }
    }

    /// One beat as line bits at the receiver pins (HMC 2.1 Link Serialization, Table 3): the PH rules judge the lanes, the descrambled beat goes through `beat`. PRBS beats
    /// and the NULL FLITs of the training (before the first packet, and the first 32 NULL FLITs after TS1) carry zero data by definition.
    pub fn beat_line(&mut self, t: u64, d: usize, k: u8, line: Flit) {
        let known_zero = k == 1 || (k == 3 && (self.s[d].phase != 4 || (self.s[d].nulls < limu("null_hold", 32) as u32 && !self.s[d].first_pkt_seen)));
        let data = self.phy[d].beat(t, k, line, known_zero);
        let fs = std::mem::take(&mut self.phy[d].findings);
        for f in fs {
            self.v(f.rule, f.t, f.msg);
        }
        self.beat(t, d, k, data);
    }

    pub fn beat(&mut self, t: u64, d: usize, k: u8, f: Flit) {
        self.pending_check(t, if d == C2H { Some(Cond::CubeKind(k)) } else { None });
        if d == C2H && k != 0 && self.down_init && !self.rxps && !self.down_reported {
            self.down_reported = true;
            self.v(Rule::PsDownQuiet, t, format!("cube transmits (k={k}) in down mode (LxRXPS low since P_RST_N rose)"));
        }
        if d == C2H {
            if let Some(tf) = self.txps_fall {
                if !self.txps && k != 0 && t > tf + limu("tSME", tm::TSME_MAX) {
                    self.txps_fall = None;
                    self.v(Rule::PwTsme, t, format!("cube still transmits {} ps after LxTXPS fell", t - tf));
                }
            }
        }
        if k != 3 {
            if !self.s[d].asm.is_empty() {
                self.s[d].asm.clear();
                self.s[d].hit_asm = false;
                self.v(Rule::PkContiguous, t, "beat interrupts a packet".into());
            }
            self.end_irtry(t, d);
            self.training(t, d, k, false);
            return;
        }
        if self.s[d].asm.is_empty() {
            if f == 0 {
                self.end_irtry(t, d);
                self.training(t, d, 3, true);
                self.s[d].nulls += 1;
                return;
            }
            let lng = match self.cfg.rev {
                Rev::V2_1 => ((f as u64 >> 7) & 0x1F) as usize,
                Rev::V1_1 => ((f as u64 >> 7) & 0xF) as usize,
            };
            // a header that is not an IRTRY ends an IRTRY stream
            let code = match self.cfg.rev {
                Rev::V2_1 => (f as u64 & 0x7F) as u8,
                Rev::V1_1 => (f as u64 & 0x3F) as u8,
            };
            if code != cmd::IRTRY {
                self.end_irtry(t, d);
            }
            self.s[d].asm_t = t;
            if self.s[d].hit_next {
                self.s[d].hit_next = false;
                self.s[d].hit_asm = true;
            }
            self.s[d].asm_len = lng;
            if lng == 0 || lng > 17 {
                // a header that cannot start a packet: reported, nothing else can be judged
                self.s[d].hit_asm = false;
                self.v(Rule::PkLength, t, format!("LNG = {lng}"));
                return;
            }
        }
        self.s[d].asm.push(f);
        if self.s[d].asm.len() < self.s[d].asm_len {
            return;
        }
        let flits = std::mem::take(&mut self.s[d].asm);
        let hit = std::mem::take(&mut self.s[d].hit_asm);
        let p = Packet::from_flits(self.cfg.rev, &flits);
        self.packet(t, d, p, hit);
    }

    fn training(&mut self, t: u64, d: usize, k: u8, null: bool) {
        // phase: 0 start, 1 PRBS, 2 NULL before TS1, 3 TS1, 4 active
        let ph = self.s[d].phase;
        let mut bad = None;
        match k {
            0 => {
                // pulled / idle: a re-training follows
                if self.s[d].phase == 4 {
                    self.s[d].phase = 0;
                    self.s[d].nulls = 0;
                    self.s[d].seen_packet = false;
                    self.s[d].first_pkt_seen = false;
                    if d == H2C {
                        self.h_null = None;
                        self.h_ts1 = None;
                        self.h_null2 = None;
                    } else {
                        self.c_null = false;
                        self.c_ts1 = false;
                        self.c_null2 = false;
                    }
                }
            }
            1 => {
                if ph > 1 {
                    bad = Some("PRBS after the NULL FLITs");
                } else {
                    self.s[d].phase = 1;
                }
                if d == C2H {
                    self.txps_prbs(t);
                }
            }
            2 => {
                if ph < 2 {
                    bad = Some("TS1 before the NULL FLITs");
                } else if ph == 4 && self.s[d].nulls < u32::MAX {
                    // TS1 inside an active link: only after idle
                    bad = Some("TS1 on an active link");
                } else {
                    if ph != 3 {
                        self.s[d].phase = 3;
                        if d == H2C {
                            self.h_ts1 = Some(t);
                            let due = t + limu("tRESP2", tm::TRESP2_MAX);
                            self.arm(Rule::InTiming, due, Cond::CubeKind(2), "cube TS1 later than tRESP2 after the host's");
                        } else {
                            self.c_ts1 = true;
                            if let Some(h) = self.h_ts1 {
                                if t > h + limu("tRESP2", tm::TRESP2_MAX) {
                                    self.v(Rule::InTiming, t, "cube TS1 later than tRESP2".into());
                                }
                            }
                        }
                    }
                }
            }
            _ => {
                // NULL FLIT
                debug_assert!(null);
                match ph {
                    0 | 1 => {
                        self.s[d].phase = 2;
                        if d == H2C {
                            self.h_null = Some(t);
                            let due = t + limu("tRESP1", tm::TRESP1_MAX);
                            self.arm(Rule::InTiming, due, Cond::CubeKind(3), "cube NULL later than tRESP1 after the host's");
                        } else {
                            self.c_null = true;
                        }
                    }
                    3 => {
                        self.s[d].phase = 4;
                        self.s[d].nulls = 0;
                        if d == H2C {
                            self.h_null2 = Some(t);
                            let due = t + limu("tRESP3", tm::TRESP3_MAX);
                            self.arm(Rule::InTiming, due, Cond::CubeKind(3), "cube NULL after TS1 later than tRESP3 max after the host's");
                        } else {
                            self.c_null2 = true;
                            if let Some(h) = self.h_null2 {
                                if t < h + limu("tRESP3", tm::TRESP3_MIN) {
                                    self.v(Rule::InTiming, t, "cube NULL after TS1 earlier than tRESP3 min after the host's".into());
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        if let Some(m) = bad {
            self.v(Rule::InOrder, t, m.to_string());
        }
    }

    fn txps_prbs(&mut self, _t: u64) {}

    fn end_irtry(&mut self, t: u64, d: usize) {
        let n = self.s[d].irtry_len;
        if n == 0 {
            return;
        }
        let kind = self.s[d].irtry_kind;
        self.s[d].irtry_len = 0;
        self.stats.irtry_streams += 1;
        let want = limu("irtry_tx", self.cfg.irtry_tx[d] as u64) as u32;
        if n != want {
            self.v(Rule::LkIrtryStream, t, format!("IRTRY stream of {n} packets, {want} programmed"));
        }
        if kind == 1 {
            self.s[1 - d].rx_abort = true;
            self.s[1 - d].retire_rrp = self.s[d].irtry_last_rrp;
        } else {
            // the stream is over: the receiver of this direction leaves error abort mode and the replay of the saved packets follows
            self.s[d].rx_abort = false;
            let saved: Vec<Packet> = self.s[d].saved.iter().cloned().collect();
            let rrp = self.s[d].retire_rrp;
            let cut = if rrp == 0 { None } else { saved.iter().position(|p| p.frp() == rrp) };
            let rest: Vec<Packet> = match cut {
                Some(i) => saved[i + 1..].to_vec(),
                None => saved,
            };
            self.s[d].replay = if rest.is_empty() { None } else { Some((rest, 0)) };
        }
    }

    fn packet(&mut self, t: u64, d: usize, p: Packet, hit: bool) {
        self.stats.packets[d] += 1;
        let info = cmd::by_code(p.cmd());
        let is_irtry = p.cmd() == cmd::IRTRY && info.is_some();
        // an IRTRY stream ends at the first other packet
        if !is_irtry {
            self.end_irtry(t, d);
        }
        if hit {
            // a packet corrupted on the wire: the receiver must start a retry. A receiver that is already in error abort mode (HMC 2.1 Error Abort Mode: it discards packets
            // until the retry sequence ends) starts no second one for a packet it discards.
            self.stats.retries += 1;
            let already = self.s[d].rx_abort;
            self.s[d].rx_abort = true;
            let due = t + limu("retry_window", self.cfg.retry_window) * self.cfg.clk_ps;
            if !already {
                self.arm(Rule::LkRetryStart, due, Cond::IrtryStart(1 - d), "no StartRetry stream after a corrupted packet");
            }
        }
        if !self.s[d].first_pkt_seen && p.cmd() != cmd::NULL {
            self.s[d].first_pkt_seen = true;
            if self.s[d].phase == 4 && self.s[d].nulls < limu("null_hold", 32) as u32 {
                let n = self.s[d].nulls;
                self.v(Rule::InNullHold, t, format!("{n} NULL FLITs before the first packet"));
            }
            if self.s[d].phase != 4 {
                self.v(Rule::InOrder, t, "packet before the training finished".into());
            }
            if d == C2H && !self.s[C2H].tret_seen && p.cmd() != cmd::TRET {
                self.v(Rule::InFirstTret, t, format!("first packet is command {:#x}, not a TRET", p.cmd()));
            }
            if d == C2H {
                self.s[C2H].tret_seen = true;
            }
        }
        if d == H2C && !self.rxps && info.is_some_and(|c| c.kind == Kind::Request) {
            self.v(Rule::PsNoRequest, t, format!("request {:#x} while LxRXPS is low", p.cmd()));
        }
        // ---- packet integrity ----
        if p.crc_state() == CrcState::Bad {
            self.v(Rule::PkCrc, t, format!("CRC {:08x}, expected {:08x}", p.crc(), p.compute_crc()));
        }
        let stress = self.cfg.stress_invalid && d == H2C;
        let kind = info.map(|c| c.kind);
        let ok_dir = matches!((d, kind), (H2C, Some(Kind::Request | Kind::Flow)) | (C2H, Some(Kind::Response | Kind::Flow))) && info.is_some_and(|c| c.since <= if self.cfg.rev == Rev::V1_1 { 1 } else { 2 });
        if !ok_dir && !stress {
            self.v(Rule::PkCmdDir, t, format!("command {:#x} in direction {d}", p.cmd()));
        }
        if let Some(info) = info {
            let want = if info.lng == 0 { p.flits() as u8 } else { info.lng };
            if (p.lng() != p.flits() as u8 || p.lng() != want) && !stress {
                self.v(Rule::PkLength, t, format!("LNG {} for {} ({} FLITs, command defines {})", p.lng(), info.name, p.flits(), want));
            }
        }
        if kind == Some(Kind::Flow) {
            self.flow_fields(t, &p);
        }
        // ---- link layer ----
        if is_irtry {
            self.irtry(t, d, &p);
            return;
        }
        if p.cmd() == cmd::PRET {
            self.rrp_check(t, d, &p);
            return;
        }
        // a saved packet: replay or first transmission
        if self.replay_step(t, d, &p) {
            self.rrp_check(t, d, &p);
            return;
        }
        let s = &mut self.s[d];
        let want_seq = (s.seq_prev + 1) & 7;
        if p.seq() != want_seq {
            let m = format!("SEQ {} expected {}", p.seq(), want_seq);
            self.s[d].seq_prev = p.seq();
            self.v(Rule::LkSeq, t, m);
        } else {
            self.s[d].seq_prev = want_seq;
        }
        let fl = flits_of(d, &p);
        let fm = self.cfg.cube.link.frp_mod();
        let want_frp = (self.s[d].frp_pos + fl) % fm;
        if p.frp() as u32 != want_frp {
            let m = format!("FRP {} expected {}", p.frp(), want_frp);
            self.v(Rule::LkFrp, t, m);
        }
        self.s[d].frp_pos = p.frp() as u32 % fm;
        self.s[d].saved.push_back(p.clone());
        while self.s[d].saved.iter().map(|x| x.flits() as u32).sum::<u32>() + 1 >= fm {
            self.s[d].saved.pop_front();
        }
        self.s[d].frps_seen.push(p.frp());
        self.rrp_check(t, d, &p);
        self.tokens(t, d, &p);
        if kind == Some(Kind::Flow) {
            return;
        }
        if d == H2C {
            self.request(t, p);
        } else {
            self.response(t, p);
        }
    }

    fn flow_fields(&mut self, t: u64, p: &Packet) {
        let nz = |name: &str, v: u64| -> Option<String> { (v != 0).then(|| format!("{name} = {v:#x} in {}", cmd::by_code(p.cmd()).map(|c| c.name).unwrap_or("?"))) };
        let mut bad = vec![nz("ADRS", p.adrs()), nz("CUB", p.cub() as u64), nz("TAG", p.tag() as u64)];
        match p.cmd() {
            cmd::PRET => {
                bad.push(nz("SEQ", p.seq() as u64));
                bad.push(nz("FRP", p.frp() as u64));
                bad.push(nz("RTC", p.rtc() as u64));
            }
            cmd::IRTRY => {
                bad.push(nz("SEQ", p.seq() as u64));
                bad.push(nz("RTC", p.rtc() as u64));
            }
            _ => {}
        }
        if let Some(m) = bad.into_iter().flatten().next() {
            self.v(Rule::PkFlowFields, t, m);
        }
    }

    fn irtry(&mut self, t: u64, d: usize, p: &Packet) {
        let kind = match (p.start_retry(), p.clear_error_abort()) {
            (true, false) => 1,
            (false, true) => 2,
            _ => 0,
        };
        if kind == 0 {
            self.v(Rule::LkIrtryStream, t, "IRTRY with neither or both flags".into());
            self.end_irtry(t, d);
            return;
        }
        if self.s[d].irtry_len > 0 && self.s[d].irtry_kind != kind {
            self.end_irtry(t, d);
        }
        if self.s[d].irtry_len == 0 {
            self.s[d].irtry_kind = kind;
            let c = if kind == 1 { Cond::IrtryStart(d) } else { Cond::IrtryClear(d) };
            self.pending_check(t, Some(c));
            if kind == 1 {
                // the opposite master answers with a ClearErrorAbort stream: within the window after the programmed stream length
                let due = t + (self.cfg.irtry_tx[d] as u64 + limu("retry_window", self.cfg.retry_window)) * self.cfg.clk_ps;
                self.arm(Rule::LkClear, due, Cond::IrtryClear(1 - d), "no ClearErrorAbort stream after the StartRetry stream");
            }
        }
        self.s[d].irtry_len += 1;
        self.s[d].irtry_last_rrp = p.rrp();
        self.rrp_check(t, d, p);
    }

    /// Replay judgement. Returns true when `p` was consumed as part of a retransmission.
    fn replay_step(&mut self, t: u64, d: usize, p: &Packet) -> bool {
        let Some((list, idx)) = self.s[d].replay.take() else { return false };
        let want = &list[idx];
        let same = p.hdr == want.hdr && p.data == want.data && ((p.tail >> 9) & 0x7F_FFFF) == ((want.tail >> 9) & 0x7F_FFFF) && p.seq() == want.seq() && p.frp() == want.frp();
        if !same {
            let newer = p.seq() == (self.s[d].seq_prev + 1) & 7 && p.seq() != want.seq();
            if newer {
                self.v(Rule::LkReplayFirst, t, "new packet before the retransmission finished".into());
                // the packet is a new transmission: judge it as one. It enters the retry buffer behind the packets being retransmitted, so the transmitter's pointer
                // (HMC 2.1 Link Layer, retry buffer) carries it as the last packet of this same retransmission: it is expected there, not a second new packet
                let mut list = list;
                list.push(p.clone());
                self.s[d].replay = Some((list, idx));
                return false;
            }
            self.v(Rule::LkReplay, t, format!("retransmitted packet differs (SEQ {} FRP {} expected SEQ {} FRP {})", p.seq(), p.frp(), want.seq(), want.frp()));
        }
        self.stats.replayed += 1;
        if idx + 1 < list.len() {
            self.s[d].replay = Some((list, idx + 1));
        }
        true
    }

    fn rrp_check(&mut self, t: u64, d: usize, p: &Packet) {
        let opp = &self.s[1 - d].frps_seen;
        let from = self.s[d].rrp_idx.unwrap_or(0);
        let r = p.rrp();
        if r == 0 && self.s[d].rrp_idx.is_none() {
            return;
        }
        let found = opp.iter().enumerate().skip(from).find(|(_, v)| **v == r).map(|(i, _)| i);
        match found {
            Some(i) => self.s[d].rrp_idx = Some(i),
            None => {
                let m = format!("RRP {r} is not a FRP the other end sent after the previous RRP");
                self.v(Rule::LkRrp, t, m);
            }
        }
    }

    fn tokens(&mut self, t: u64, d: usize, p: &Packet) {
        let fl = p.flits() as u64;
        let kind = cmd::by_code(p.cmd()).map(|c| c.kind);
        let rtc = match self.cfg.rev {
            Rev::V2_1 => rtc_tokens(p.rtc()) as u64,
            Rev::V1_1 => p.rtc() as u64,
        };
        // tokens this packet returns belong to the credit of the opposite direction
        self.s[1 - d].granted_by_me += rtc;
        let ret = self.s[1 - d].granted_by_me;
        let received = self.s[1 - d].consumed;
        let cap = limu("rx_cap", self.cfg.rx_cap[1 - d] as u64);
        // FC2: the initial grant counts as the buffer: returned tokens up to cap + FLITs received
        if ret > cap + received && !(self.cfg.open_loop && d == H2C) {
            self.v(Rule::FcOverReturn, t, format!("{ret} tokens returned, buffer {cap}, received {received}"));
        }
        if kind != Some(Kind::Flow) {
            if !self.s[d].first_req_seen && d == H2C {
                self.s[d].first_req_seen = true;
                let need = self.cfg.max_resp_flits as u64 + 6;
                // the host's grant is what it returned for the cube's responses
                if self.s[C2H].granted_by_me < limu("fc3_min", need) && !self.cfg.open_loop {
                    let g = self.s[C2H].granted_by_me;
                    self.v(Rule::FcInit, t, format!("host granted {g} tokens before its first request, {need} required"));
                }
            }
            self.s[d].consumed += fl;
            let granted = self.s[d].granted_by_me;
            let open = self.cfg.open_loop && d == C2H;
            if self.s[d].consumed > granted && !open {
                let (c, g) = (self.s[d].consumed, granted);
                self.v(Rule::FcOverdraw, t, format!("{c} FLITs sent, {g} tokens returned"));
            }
        }
        // FC3 upper bound: the credit the host holds the cube to
        if d == H2C {
            let credit = self.s[C2H].granted_by_me as i64 - self.s[C2H].consumed as i64;
            if credit > lim("max_tokens", 1023) {
                self.v(Rule::FcInit, t, format!("host credit {credit} exceeds 1023 tokens"));
            }
        }
    }

    // ------------------------------------------------------------------ transaction layer
    fn request(&mut self, t: u64, p: Packet) {
        self.last_req_t = Some(t);
        self.stats.requests += 1;
        let info = cmd::by_code(p.cmd());
        if self.cfg.stress_invalid || info.is_some() {
            // golden execution
        }
        let is_mode = info.is_some_and(|c| c.name.starts_with("MD_"));
        let posted = info.is_some_and(|c| c.posted);
        if is_mode {
            if self.mode_out {
                self.v(Rule::TxMode, t, "MODE request while one is outstanding".into());
                return;
            }
            self.mode_out = true;
        }
        if !posted && self.outstanding.get(&p.tag()).is_some_and(|q| !q.is_empty()) {
            self.v(Rule::TxTagReuse, t, format!("tag {} reused", p.tag()));
        }
        if !self.cfg.functional {
            if !posted && !self.cfg.stress_invalid {
                self.outstanding.entry(p.tag()).or_default().push_back((t, p, None));
            }
            return;
        }
        let exp = self.golden.execute_golden(p.clone());
        let map: Map = self.golden.map();
        let _ = map;
        // a response or flow command in a request packet is answered with an invalid command ERRSTAT before the address is decoded
        if !p.is_response() && !p.is_flow() {
            self.obs_q.push_back((self.golden.last_vault, self.golden.last_bank));
        }
        let expects_response = exp.is_some() && (!posted || exp.as_ref().is_some_and(|e| e.cmd() == cmd::ERROR));
        if expects_response && exp.as_ref().is_some_and(|e| e.cmd() != cmd::ERROR) {
            self.outstanding.entry(p.tag()).or_default().push_back((t, p, exp));
        }
    }

    fn response(&mut self, t: u64, r: Packet) {
        self.stats.responses += 1;
        if r.dinv() && r.errstat() == 0 {
            self.v(Rule::PkDinv, t, "DINV with ERRSTAT 0".into());
        }
        if r.cmd() == cmd::ERROR {
            if r.cub() != self.cfg.cube_id {
                self.v(Rule::PkResponseMatch, t, format!("CUB {}", r.cub()));
            }
            if r.tag() != self.cfg.cube_id as u16 {
                self.v(Rule::PkErrorTag, t, format!("TAG {:#x} for cube {}", r.tag(), self.cfg.cube_id));
            }
            return;
        }
        if r.cub() != self.cfg.cube_id {
            self.v(Rule::PkResponseMatch, t, format!("CUB {} of cube {}", r.cub(), self.cfg.cube_id));
        }
        let Some((_, req, exp)) = self.outstanding.get_mut(&r.tag()).and_then(|q| q.pop_front()) else {
            self.v(Rule::PkResponseMatch, t, format!("response with tag {} that is not outstanding", r.tag()));
            return;
        };
        if matches!(req.cmd(), c if cmd::by_code(c).is_some_and(|i| i.name.starts_with("MD_"))) {
            self.mode_out = false;
        }
        let Some(exp) = exp else { return };
        if r.cmd() != exp.cmd() || r.flits() != exp.flits() {
            self.v(Rule::TxRespType, t, format!("response {:#x} with {} FLITs, expected {:#x} with {}", r.cmd(), r.flits(), exp.cmd(), exp.flits()));
            return;
        }
        if r.errstat() != exp.errstat() {
            self.v(Rule::TxErrstat, t, format!("ERRSTAT {:#x}, expected {:#x}", r.errstat(), exp.errstat()));
            return;
        }
        self.stats.req_codes |= 1u128 << (req.cmd() & 127);
        self.stats.rsp_codes |= 1u128 << (r.cmd() & 127);
        let info = cmd::by_code(req.cmd());
        let atomic = info.is_some_and(|i| i.atomic);
        let rule = if atomic {
            Rule::TxAtomic
        } else if info.is_some_and(|i| i.name.starts_with("MD_")) {
            Rule::TxMode
        } else {
            Rule::TxReadData
        };
        if atomic {
            self.stats.atomics += 1;
        } else {
            self.stats.reads_checked += 1;
        }
        if r.af() != exp.af() {
            self.v(Rule::TxAtomic, t, format!("AF {} expected {}", r.af(), exp.af()));
            return;
        }
        if r.data != exp.data {
            self.v(rule, t, "response data differs from the memory model".into());
        }
    }

    /// The vault and bank the cube selected for the next request (in request order).
    pub fn obs(&mut self, t: u64, vault: u8, bank: u8) {
        if let Some((v, b)) = self.obs_q.pop_front() {
            if (v, b) != (vault, bank) {
                self.v(Rule::TxAddr, t, format!("cube selected vault {vault} bank {bank}, address map says {v} {b}"));
            }
        }
    }

    // ------------------------------------------------------------------ pins
    pub fn pin(&mut self, t: u64, pin: Pin, level: bool) {
        match pin {
            Pin::Rst => {
                if !level {
                    self.rst = false;
                    self.rst_fall = Some(t);
                } else {
                    if let Some(f) = self.rst_fall {
                        if t - f < limu("tRST", tm::TRST_MIN) {
                            self.v(Rule::PwTrst, t, format!("P_RST_N low {} ps", t - f));
                        }
                    }
                    if let Some(e) = self.rxps_edge {
                        if t - e < limu("tIS", tm::TIS_MIN) {
                            self.v(Rule::PwTis, t, format!("LxRXPS changed {} ps before P_RST_N rose", t - e));
                        }
                    }
                    self.rst = true;
                    self.down_init = !self.rxps;
                    self.down_reported = false;
                    self.phy[H2C].reset();
                    self.phy[C2H].reset();
                    self.reset_link();
                }
            }
            Pin::Rxps => {
                self.pending_check(t, None);
                if level == self.rxps {
                    return;
                }
                self.rxps = level;
                self.rxps_edge = Some(t);
                self.arm(Rule::PwTpst, t + limu("tPST", tm::TPST_MAX), Cond::TxpsEdge, "LxTXPS did not follow LxRXPS within tPST");
                if !level {
                    if let Some(r) = self.rxps_rise {
                        if t - r < limu("tOP", tm::TOP_MIN) {
                            self.v(Rule::PwTop, t, format!("LxRXPS high only {} ps", t - r));
                        }
                    }
                    self.rxps_fall = Some(t);
                    self.sleep_snap = Some((t, self.outstanding() > 0, self.last_req_t));
                } else if let Some(f) = self.rxps_fall.take() {
                    self.down_init = false;
                    let w = t - f;
                    if w < limu("tLRP_min", tm::TLRP_MIN) {
                        self.v(Rule::PwTlrp, t, format!("LxRXPS low pulse {w} ps"));
                    } else if w > limu("tLRP", tm::TLRP_MAX) {
                        if let Some((tf, busy, last)) = self.sleep_snap {
                            if busy && last.is_some_and(|l| tf.saturating_sub(l) < limu("tQUIESCE", TQUIESCE_PS)) {
                                self.v(Rule::PsQuiesce, t, format!("sleep entered at t={tf} with a request outstanding and {} ps since the last request", tf.saturating_sub(last.unwrap_or(0))));
                            }
                        }
                        if w < limu("tSREF", tm::TSREF_MIN) {
                            self.v(Rule::PwTsref, t, format!("sleep of {w} ps"));
                        }
                    }
                    self.rxps_rise = Some(t);
                } else {
                    self.rxps_rise = Some(t);
                }
            }
            Pin::Txps => {
                self.pending_check(t, Some(Cond::TxpsEdge));
                self.txps = level;
                if !level {
                    self.txps_fall = Some(t);
                } else {
                    self.txps_fall = None;
                    self.arm(Rule::PwTtxd, t + limu("tTXD", tm::TTXD_MAX), Cond::CubeKind(1), "no PRBS within tTXD of LxTXPS rising");
                }
            }
        }
    }

    fn reset_link(&mut self) {
        for d in 0..2 {
            let s = &mut self.s[d];
            *s = Side::default();
        }
        self.outstanding.clear();
        self.mode_out = false;
        self.golden = Cube::new(self.cfg.cube.clone());
        self.pend.clear();
        self.h_null = None;
        self.h_ts1 = None;
        self.h_null2 = None;
        self.c_null = false;
        self.c_ts1 = false;
        self.c_null2 = false;
    }

    /// End of the run: deadlines and the watchdog.
    pub fn finish(&mut self, t: u64) {
        self.pending_check(t, None);
        let wd = limu("watchdog", self.cfg.watchdog_ps);
        let late: Vec<(u16, u64)> = self.outstanding.iter().flat_map(|(k, q)| q.iter().map(move |(t0, _, _)| (*k, *t0))).filter(|(_, t0)| t > *t0 + wd).collect();
        for (tag, t0) in late {
            self.v(Rule::TxOnce, t, format!("request tag {tag} of t={t0} has no response"));
        }
    }

    pub fn outstanding(&self) -> usize {
        self.outstanding.values().map(|q| q.len()).sum()
    }
}
