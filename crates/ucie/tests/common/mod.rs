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
}

impl Syn {
    pub fn new() -> Syn {
        Syn { g: Geometry::STD16, words: Vec::new(), states: Vec::new(), tweak: None }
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

    pub fn tweak(&mut self, f: impl Fn(u64, usize, &mut Dir) + 'static) -> &mut Syn {
        self.tweak = Some(Box::new(f));
        self
    }

    pub fn run(&self, ticks: u64) -> Vec<&'static str> {
        let mut chk = Checker::new(self.g, MS);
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
