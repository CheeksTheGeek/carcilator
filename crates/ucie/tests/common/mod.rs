// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(dead_code)]
//! Shared helpers of the integration tests: scaled timers, a checked run of two modules, and a synthetic sideband / state timeline for the negative tests.

use ucie::chk::Checker;
use ucie::link::Link;
use ucie::phy::*;
use ucie::pins::{Dir, Geometry, Level};
use ucie::sb::SbTx;
use ucie::seq_table::*;

pub const MS: u64 = 20_000;

pub fn cfgs(g: Geometry) -> (PhyCfg, PhyCfg) {
    (PhyCfg::new(g, MS), PhyCfg::new(g, MS))
}

pub struct Run {
    pub reached: bool,
    pub ids: Vec<&'static str>,
    pub text: String,
    pub msgs: u64,
    pub frames: u64,
    pub id_windows: u64,
    pub lfsr_windows: u64,
}

/// Run the link with a checker on every tick until both modules are ACTIVE, then `extra` more ticks; `traffic`: module A sends chunks in ACTIVE.
pub fn run_checked_t(l: &mut Link, max: u64, extra: u64, traffic: bool) -> Run {
    l.a.rdi_req = RDI_ACTIVE;
    l.b.rdi_req = RDI_ACTIVE;
    let mut chk = Checker::new(l.g, l.a.cfg.ms);
    chk.declare_pin_defects(0, l.a_to_b.pins.clone());
    chk.declare_pin_defects(1, l.b_to_a.pins.clone());
    let mut reached = false;
    let mut left = extra;
    let mut pend: std::collections::VecDeque<Vec<u8>> = Default::default();
    for _ in 0..max {
        l.step();
        chk.tick(&l.ta, &l.tb, l.a.st, l.b.st);
        if l.a.st == S_ACTIVE && l.b.st == S_ACTIVE {
            reached = true;
            // traffic: a NOP flit (valid CRC) every 400 ticks
            if traffic {
                if pend.is_empty() && l.t.is_multiple_of(400) {
                    let f = ucie::d2d::build(&[], ucie::d2d::Hdr { pid: 0, stack: false, dlp_kind: false, ftype: 0, an: 0, seq: 0 });
                    let cb = l.a.chunk_bytes();
                    pend.extend(f.chunks(cb).map(|c| c.to_vec()));
                }
                if l.a.tx_ready()
                    && let Some(c) = pend.pop_front()
                {
                    l.a.tx_chunk(c);
                }
            }
            if left == 0 {
                break;
            }
            left -= 1;
        }
    }
    let text = chk.v.iter().map(|v| v.to_string()).collect::<Vec<_>>().join("\n");
    Run { reached, ids: chk.rule_ids(), text, msgs: chk.msgs, frames: chk.frames, id_windows: chk.id_windows, lfsr_windows: chk.lfsr_windows }
}

/// Run two modules with their Die-to-Die Adapters (flits with retry) and the checker until both adapters have sent and received everything.
pub fn run_checked_ad(l: &mut Link, max: u64, total: u64) -> Run {
    l.a.rdi_req = RDI_ACTIVE;
    l.b.rdi_req = RDI_ACTIVE;
    if l.ada.is_none() {
        l.ada = Some(ucie::d2d::Adapter::new(total));
    }
    if l.adb.is_none() {
        l.adb = Some(ucie::d2d::Adapter::new(total));
    }
    let mut chk = Checker::new(l.g, l.a.cfg.ms);
    chk.declare_pin_defects(0, l.a_to_b.pins.clone());
    chk.declare_pin_defects(1, l.b_to_a.pins.clone());
    let mut reached = false;
    for _ in 0..max {
        l.step();
        chk.tick(&l.ta, &l.tb, l.a.st, l.b.st);
        if l.ada.as_ref().is_some_and(|a| a.done()) && l.adb.as_ref().is_some_and(|a| a.done()) {
            reached = true;
            break;
        }
    }
    let text = chk.v.iter().map(|v| v.to_string()).collect::<Vec<_>>().join("\n");
    Run { reached, ids: chk.rule_ids(), text, msgs: chk.msgs, frames: chk.frames, id_windows: chk.id_windows, lfsr_windows: chk.lfsr_windows }
}

pub fn run_checked(l: &mut Link, max: u64, extra: u64) -> Run {
    run_checked_t(l, max, extra, false)
}

type Tweak = Box<dyn Fn(u64, usize, &mut Dir)>;

/// A synthetic timeline: sideband words queued at chosen ticks on either module, LTSM states set at chosen ticks, optional per-tick pin tweaks.
pub struct Syn {
    pub g: Geometry,
    words: Vec<(u64, usize, u64, u32)>,
    states: Vec<(u64, usize, u8, bool)>,
    tweak: Option<Tweak>,
    line_errs: Vec<usize>,
    pm_ad: Vec<(usize, u8)>,
    fins: Vec<(usize, u64)>,
}

impl Syn {
    pub fn new() -> Syn {
        Syn { g: Geometry::STD16, words: Vec::new(), states: Vec::new(), tweak: None, line_errs: Vec::new(), pm_ad: Vec::new(), fins: Vec::new() }
    }

    /// Queue a serial word (and `gap` UI of idle after it) at tick `t` on module `i`.
    pub fn word(&mut self, t: u64, i: usize, w: u64, gap: u32) -> &mut Syn {
        self.words.push((t, i, w, gap));
        self
    }

    /// Queue a packet (header, and data) at tick `t`.
    pub fn pkt(&mut self, t: u64, i: usize, h: u64, d: Option<u64>) -> &mut Syn {
        self.word(t, i, h, 32);
        if let Some(d) = d {
            self.word(t + 960, i, d, 32);
        }
        self
    }

    /// Module `i` is in state `st` from tick `t`; `assume`: the checker is told without a transition check.
    pub fn state(&mut self, t: u64, i: usize, st: u8, assume: bool) -> &mut Syn {
        self.states.push((t, i, st, assume));
        self
    }

    /// The next packet with a wrong parity of module `i` is an error of the line (the checker's `declare_line_error`).
    pub fn line_error(&mut self, i: usize) -> &mut Syn {
        self.line_errs.push(i);
        self
    }

    /// The Adapter LSM PM handshake of state `k` (RDI encoding) is through for module `i` (the checker's `assume_pm_adapter`).
    pub fn pm_adapter(&mut self, i: usize, k: u8) -> &mut Syn {
        self.pm_ad.push((i, k));
        self
    }

    /// The Finalized Configuration of module `i` is `fin` (the checker's `assume_fin`).
    pub fn fin(&mut self, i: usize, fin: u64) -> &mut Syn {
        self.fins.push((i, fin));
        self
    }

    pub fn tweak(&mut self, f: impl Fn(u64, usize, &mut Dir) + 'static) -> &mut Syn {
        self.tweak = Some(Box::new(f));
        self
    }

    pub fn run(&self, ticks: u64) -> Vec<&'static str> {
        let mut chk = Checker::new(self.g, MS);
        for &i in &self.line_errs {
            chk.declare_line_error(i);
        }
        for &(i, k) in &self.pm_ad {
            chk.assume_pm_adapter(i, k);
        }
        for &(i, f) in &self.fins {
            chk.assume_fin(i, f);
        }
        let mut tx = [SbTx::new(), SbTx::new()];
        let mut st = [S_RESET, S_RESET];
        for t in 0..ticks {
            for &(wt, i, w, gap) in &self.words {
                if wt == t {
                    tx[i].push_word(w, gap);
                }
            }
            for &(stt, i, s, assume) in &self.states {
                if stt == t {
                    st[i] = s;
                    if assume {
                        chk.assume_state(i, s);
                    }
                }
            }
            let mut d = [Dir::reset(self.g), Dir::reset(self.g)];
            for i in 0..2 {
                let (dd, ck) = tx[i].tick();
                d[i].sb_d = dd;
                d[i].sb_ck = ck;
                if let Some(f) = &self.tweak {
                    f(t, i, &mut d[i]);
                }
            }
            chk.tick(&d[0], &d[1], st[0], st[1]);
        }
        chk.rule_ids()
    }
}

pub fn hi(l: Level) -> bool {
    l == Level::Hi
}

// ---- Adapter compliance: two Adapters brought up with traffic, then put into a compliance mode ----------------------------------------------------------------------------------

use ucie::d2d::{Adapter, CI_ACM, CI_LSI0, CI_LSI1};

/// Write a 32-bit register of the Test/Compliance Register Block of die `i` (0: A, 1: B): the die's register file and the checker's shadow of it.
pub fn creg(l: &mut Link, chk: &mut Checker, i: usize, off: u32, v: u32) {
    let a = if i == 0 { l.ada.as_mut() } else { l.adb.as_mut() }.unwrap();
    a.regs.write(2, off, v, 0xf);
    chk.local_write(i, off, v);
}

/// Two Adapters with `total` payload flits each, run `ticks` ticks of the link with the checker (the checker knows the harness writes registers itself).
pub fn comp_start(total: u64, ticks: u64) -> (Link, Checker) {
    let (ca, cb) = cfgs(Geometry::STD16);
    let mut l = Link::new(ca, cb, false);
    l.ada = Some(Adapter::new(total));
    l.adb = Some(Adapter::new(total));
    l.a.rdi_req = RDI_ACTIVE;
    l.b.rdi_req = RDI_ACTIVE;
    let mut chk = Checker::new(l.g, MS);
    // up (both LTSMs ACTIVE, both Adapters through the Sequence Number Handshake Phase and sending payload flits), then `ticks` more
    for _ in 0..3_000_000u64 {
        comp_steps(&mut l, &mut chk, 1);
        if l.ada.as_ref().unwrap().cnt.payload_tx >= 12 && l.adb.as_ref().unwrap().cnt.payload_tx >= 12 {
            break;
        }
    }
    comp_steps(&mut l, &mut chk, ticks);
    (l, chk)
}

pub fn comp_steps(l: &mut Link, chk: &mut Checker, ticks: u64) {
    for _ in 0..ticks {
        l.step();
        chk.tick(&l.ta, &l.tb, l.a.st, l.b.st);
    }
}

/// Program Adapter Compliance Control `mode_a` / `mode_b` in the two dies, retrain the Link (die A asks for the RDI Retrain) and run until both Adapters hold the mode and the Link
/// is Active again.
pub fn comp_enter(l: &mut Link, chk: &mut Checker, mode_a: u32, mode_b: u32) {
    creg(l, chk, 0, CI_ACM, mode_a);
    creg(l, chk, 1, CI_ACM, mode_b);
    l.ada.as_mut().unwrap().request_retrain();
    for _ in 0..4_000_000u64 {
        comp_steps(l, chk, 1);
        let (a, b) = (l.ada.as_ref().unwrap(), l.adb.as_ref().unwrap());
        if a.acm == mode_a as u8 && b.acm == mode_b as u8 && l.a.rdi_sts == RDI_ACTIVE && l.b.rdi_sts == RDI_ACTIVE && l.a.st == S_ACTIVE && l.b.st == S_ACTIVE {
            comp_steps(l, chk, 2000);
            return;
        }
    }
    panic!("the compliance mode was not entered (acm {} / {})", l.ada.as_ref().unwrap().acm, l.adb.as_ref().unwrap().acm);
}

/// Link State Injection Control value: enable, Injection Type (0 request, 1 response), Link Request, Link Response.
pub fn lsi_val(en: bool, typ: u32, req: u32, rsp: u32) -> u32 {
    u32::from(en) | typ << 1 | req << 2 | rsp << 6
}

pub const LSI: [u32; 2] = [CI_LSI0, CI_LSI1];

// ---- flit formats without Retry (UC-AD17 .. UC-AD19) ---------------------------------------------------------------------------------

/// An Adapter that advertises Format `fmt` (2 .. 6) and, when `retry` is false, no Retry.
pub fn nr_adapter(total: u64, fmt: u8, retry: bool) -> Adapter {
    let mut a = Adapter::with_format(total, fmt);
    if !retry {
        a.adv &= !ucie::d2d::ADV_RETRY;
    }
    a
}

/// Two Adapters of Format `fmt` with no common Retry (A advertises none), the checker, and a channel that corrupts module A's flits towards B from the first protocol flits on. With
/// `fault` B's Adapter does not treat a CRC error as a UIE (UC-AD18). Returns (rule IDs, TRAINERRORs of B, CRC errors B saw, tick of the first CRC error, tick B entered TRAINERROR).
pub fn nr_crc_run(fmt: u8, fault: bool, max: u64) -> (Vec<&'static str>, u32, u64, Option<u64>, Option<u64>) {
    let (ca, cb) = cfgs(Geometry::STD16);
    let mut l = Link::new(ca, cb, false);
    let mut b = nr_adapter(400, fmt, false);
    b.flt_nr_crc = fault;
    l.ada = Some(nr_adapter(400, fmt, false));
    l.adb = Some(b);
    l.a.rdi_req = RDI_ACTIVE;
    l.b.rdi_req = RDI_ACTIVE;
    let mut chk = Checker::new(l.g, MS);
    let (mut armed, mut seen, mut first, mut te_at) = (false, 0u64, None, None);
    for _ in 0..max {
        l.step();
        chk.tick(&l.ta, &l.tb, l.a.st, l.b.st);
        if !armed && l.ada.as_ref().is_some_and(|a| a.cnt.flits_tx > 20) {
            armed = true;
            let t0 = l.t;
            l.a_to_b.flips = (1..400).map(|k| (t0 + 83 * k, 3)).collect();
        }
        let n = l.adb.as_ref().map_or(0, |a| a.cnt.crc_err);
        if n > seen {
            seen = n;
            first.get_or_insert(l.t);
            chk.declare_flit_error(1);
        }
        if te_at.is_none() && l.b.stats.trainerrors >= 1 {
            te_at = Some(l.t);
        }
        // the defect: the Link stays up, the checker's 8 ms run out
        if (!fault && te_at.is_some_and(|t| l.t > t + 20_000)) || (fault && first.is_some_and(|t| l.t > t + 8 * MS + 40_000)) {
            break;
        }
    }
    (chk.rule_ids(), l.b.stats.trainerrors, seen, first, te_at)
}

/// Two Adapters with no common flit format (A advertises Format `fa`, B Format `fb`), run `max` ticks; with `fault` neither times out (UC-AD19).
/// Returns (rule IDs, [Invalid Parameter Exchanges, Links taken down] of A, of B, flits sent, tick of A's Param entry, tick of A's LinkError request, Uncorrectable Error Status of A).
#[allow(clippy::type_complexity)]
pub fn nofmt_run(fa: u8, fb: u8, fault: bool, max: u64) -> (Vec<&'static str>, [u64; 2], [u64; 2], u64, Option<u64>, Option<u64>, u64) {
    let (ca, cb) = cfgs(Geometry::STD16);
    let mut l = Link::new(ca, cb, false);
    let (mut a, mut b) = (Adapter::with_format(60, fa), Adapter::with_format(60, fb));
    a.flt_nofmt = fault;
    b.flt_nofmt = fault;
    l.ada = Some(a);
    l.adb = Some(b);
    l.a.rdi_req = RDI_ACTIVE;
    l.b.rdi_req = RDI_ACTIVE;
    let mut chk = Checker::new(l.g, MS);
    let (mut param_at, mut down_at, mut ue) = (None, None, 0u64);
    for _ in 0..max {
        l.step();
        chk.tick(&l.ta, &l.tb, l.a.st, l.b.st);
        let ad = l.ada.as_ref().unwrap();
        if param_at.is_none() && ad.lsm == ucie::d2d::Lsm::Param {
            param_at = Some(l.t);
        }
        if down_at.is_none() && ad.cnt.inv_pe_down >= 1 {
            down_at = Some(l.t);
            ue = u64::from(ad.regs.read(1, 0x10)) | u64::from(ad.regs.read(1, 0x2c)) << 32;
        }
        // judged until the Link is down for good and has retrained once more
        if l.b.stats.trainerrors >= 1 && l.a.stats.trainerrors >= 1 && l.t > down_at.unwrap_or(u64::MAX) + 12 * MS && !fault {
            break;
        }
        if fault && l.t > 14 * MS + param_at.unwrap_or(0) + 20_000 {
            break;
        }
    }
    let (a, b) = (l.ada.as_ref().unwrap(), l.adb.as_ref().unwrap());
    (chk.rule_ids(), [a.cnt.inv_pe, a.cnt.inv_pe_down], [b.cnt.inv_pe, b.cnt.inv_pe_down], a.cnt.flits_tx + b.cnt.flits_tx, param_at, down_at, ue)
}

// ---- Runtime Link Testing (UC-RL1 .. UC-RL3) ------------------------------------------------------------------------------------------

pub struct Out {
    pub ids: Vec<&'static str>,
    pub text: String,
    pub l: Link,
}

pub fn run_with(a: Adapter, b: Adapter, ctl: (u32, u32), reads: bool) -> Out {
    let (ca, cb) = cfgs(Geometry::STD16);
    let mut l = Link::new(ca, cb, false);
    l.ada = Some(a);
    l.adb = Some(b);
    l.a.rdi_req = RDI_ACTIVE;
    l.b.rdi_req = RDI_ACTIVE;
    let mut chk = Checker::new(l.g, MS);
    chk.set_rlt_control(0, ctl.0 | 4);
    chk.set_rlt_control(1, ctl.1 | 4);
    let mut asked = false;
    for _ in 0..30_000_000u64 {
        l.step();
        if l.ada.as_mut().is_some_and(|a| std::mem::take(&mut a.rlt_err_pending)) {
            chk.declare_parity_error_at_tx(0);
        }
        if l.adb.as_mut().is_some_and(|a| std::mem::take(&mut a.rlt_err_pending)) {
            chk.declare_parity_error_at_tx(1);
        }
        chk.tick(&l.ta, &l.tb, l.a.st, l.b.st);
        let (a, b) = (l.ada.as_ref().unwrap(), l.adb.as_ref().unwrap());
        let idle = a.done() && b.done() && a.reg_done() && b.reg_done() && a.rlt_phase() >= 4;
        if idle && reads && !asked {
            // read the partner's registers after the inserts: the Parity Log (both dwords), the Correctable Error Status and the Error and Link Testing Control register
            asked = true;
            for addr in [0x34u32, 0x38, 0x1c, 0x30] {
                l.ada.as_mut().unwrap().reg_access(ucie::d2d::RegOp { write: false, cfg: false, addr, data: 0 });
                l.adb.as_mut().unwrap().reg_access(ucie::d2d::RegOp { write: false, cfg: false, addr, data: 0 });
            }
        } else if idle && (asked || !reads) {
            for _ in 0..2000 {
                l.step();
                chk.tick(&l.ta, &l.tb, l.a.st, l.b.st);
            }
            break;
        }
    }
    let text = chk.v.iter().map(|v| v.to_string()).collect::<Vec<_>>().join("\n");
    Out { ids: chk.rule_ids(), text, l }
}

pub fn pair(ctl_a: u32, ctl_b: u32, more: u64) -> (Adapter, Adapter) {
    (Adapter::new(100).with_rlt(ctl_a).with_rlt_plan(more), Adapter::new(100).with_rlt(ctl_b).with_rlt_follow(more))
}

