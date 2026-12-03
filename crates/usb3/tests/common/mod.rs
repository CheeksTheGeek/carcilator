// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(dead_code, clippy::wrong_self_convention, clippy::collapsible_if)]
//! A symbol-stream writer for the checker's negative tests: it builds a healthy Gen 1x1 link bring-up (Polling.LFPS bursts, TSEQ, TS1, TS2, idle, LGOOD / LCRD
//! advertisement) in both directions and then lets a test append packets, link commands or deliberate defects, one tick at a time.

use usb3::checker::*;
use usb3::code::*;
use usb3::hdr::*;
use usb3::sym::*;
use usb3::{Rule, mac::Item};

pub struct W {
    pub c: Checker,
    pub t: u64,
    pub tx: [SymTx; 2],
    enc: [Encoder; 2],
    /// Keep the direction in logical idle (push idle symbols) when its queue runs dry.
    pub fill: [bool; 2],
    /// Insert a SKP ordered set every 354 symbols while filling.
    pub auto_skp: bool,
    y: [u32; 2],
    pub seq: [u8; 2],
    pub rx_seq: [u8; 2],
    pub cred: [u8; 2],
    /// Replace the next code group sent on a direction by this one (an invalid group).
    pub corrupt: [Option<u16>; 2],
    /// Send LFPS on a direction instead of symbols (a Warm Reset burst while the other direction runs).
    pub force_lfps: [bool; 2],
    /// Gen 1 Disable Scrambling: the link function of each direction's TS2, and whether the direction really sends its data symbols unscrambled.
    pub lf1: [u8; 2],
    pub scr1: [bool; 2],
}

pub const TSEQ_SETS: u32 = 3;

/// A Gen 1x1 model-to-model run: the host enumerates a device (`fw`: it supports the FWStatus capability, `fault`: its GET_FW_STATUS answers an invalid state) and issues the control
/// requests `reqs` (8-byte SETUP packets); the IDs a checker of revision `rev` reports. A STALLed request ends the host program (the host treats a control STALL as a failure), which is
/// the answer under test.
pub fn fw_run(fw: bool, fault: bool, reqs: &[[u8; 8]], rev: usb3::rev::Rev) -> Vec<&'static str> {
    let t = usb3::mac::Timing { rxdetect_quiet: 50, tseq_sets: 40, ..usb3::mac::Timing::default() };
    let mut b = usb3::bench::Bench::new(t.clone(), t);
    b.dev.fw_status = fw;
    b.dev.fw_fault = fault;
    b.host.enumerate_and_loopback(&[], 5, 7);
    for r in reqs {
        b.host.jobs.push_back(usb3::proto::Job::Control { setup: *r, out: Vec::new() });
    }
    b.run_to_done(3_000_000);
    let mut c = Checker::new(CheckCfg { tseq_sets: 40, rev, ..CheckCfg::default() });
    c.feed_taps(&b.down, &b.up, b.t);
    c.rule_set()
}

/// GET_FW_STATUS / SET_FW_STATUS / GET_DESCRIPTOR(BOS) SETUP packets (wValue, wIndex, wLength).
pub fn fw_get(wvalue: u16, wlength: u16) -> [u8; 8] {
    [0x80, 0x1a, wvalue as u8, (wvalue >> 8) as u8, 0, 0, wlength as u8, (wlength >> 8) as u8]
}
pub fn fw_set(wvalue: u16) -> [u8; 8] {
    [0x00, 0x1b, wvalue as u8, (wvalue >> 8) as u8, 0, 0, 0, 0]
}
pub fn bos_get() -> [u8; 8] {
    [0x80, 6, 0, 0x0f, 0, 0, 13, 0]
}

/// A port of `kind` in eSS.Disabled that follows revision `mac_rev` of the exit table (`Mac::go_disabled`, `Mac::ess_event`) is given the events `evs` (tick, event; the tick is 2000 ps) and
/// watched by an `EssChecker` that holds it to `chk_rev`: the IDs reported (`U3-P16`).
pub fn ess_run(kind: usb3::ess::Kind, mac_rev: usb3::rev::Rev, chk_rev: usb3::rev::Rev, evs: &[(u64, usb3::ess::Ev)]) -> Vec<&'static str> {
    use usb3::mac::{Item, Mac, Role, Timing, L};
    let role = if kind == usb3::ess::Kind::Dfp { Role::Down } else { Role::Up };
    let mut m = Mac::new(role, Timing { rev: mac_rev, ..Timing::default() });
    m.go_disabled(kind);
    let mut c = usb3::ess::EssChecker::new(kind, chk_rev);
    c.enter(0);
    let mut was = true;
    for t in 0..2_000u64 {
        for (te, ev) in evs {
            if *te == t {
                m.ess_event(*ev);
                c.ev(t * 2000, *ev);
            }
        }
        m.tick(Item::Idle, false);
        let dis = m.st == L::Disabled;
        if was && !dis {
            c.rx_detect(t * 2000);
        }
        was = dis;
        c.advance(t * 2000);
    }
    c.rule_set()
}

/// A Gen 1x2 model-to-model run (the bench of `tests/x2.rs`) whose ports insert the SKP ordered sets of `sender` re-timers (`Timing::retimers`), held by a checker of revision `rev` to
/// `checker` re-timers in each direction: the IDs it reports.
pub fn x2skp(rev: usb3::rev::Rev, sender: u8, checker: u8) -> Vec<&'static str> {
    let t = usb3::mac::Timing { x2: true, rxdetect_quiet: 50, tseq_sets: 40, retimers: sender, ..usb3::mac::Timing::default() };
    let mut b = usb3::bench::Bench::new(t.clone(), t);
    b.host.enumerate_and_loopback(&[1, 1024, 3000, 0], 5, 7);
    assert!(b.run_to_done(6_000_000), "host program did not finish");
    let mut c = Checker::new(CheckCfg { tseq_sets: 40, rev, retimers: [checker; 2], ..CheckCfg::gen1x2() });
    c.feed_taps(&b.down, &b.up, b.t);
    c.rule_set()
}

impl W {
    /// A writer whose checker holds the link to this revision of the specification (`usb3::rev`).
    pub fn with_rev(rev: usb3::rev::Rev) -> W {
        let mut w = W::new();
        w.c = Checker::new(CheckCfg { tseq_sets: TSEQ_SETS, rev, ..Default::default() });
        w
    }
    pub fn new() -> W {
        W {
            c: Checker::new(CheckCfg { tseq_sets: TSEQ_SETS, ..Default::default() }),
            t: 1,
            tx: [SymTx::default(), SymTx::default()],
            enc: [Encoder::default(), Encoder::default()],
            fill: [false; 2],
            auto_skp: true,
            y: [0; 2],
            seq: [0; 2],
            rx_seq: [0; 2],
            cred: [0; 2],
            corrupt: [None; 2],
            force_lfps: [false; 2],
            lf1: [0; 2],
            scr1: [false; 2],
        }
    }

    /// One tick: every direction sends the next queued symbol (or idle filler, or electrical idle).
    pub fn tick(&mut self) {
        for d in 0..2 {
            let it = match self.tx[d].pop() {
                Some(s) => Item::Sym(s),
                None => {
                    if self.fill[d] {
                        if self.auto_skp && self.y[d] >= 354 {
                            self.tx[d].skp();
                            self.y[d] -= 354;
                        } else {
                            self.tx[d].idle();
                        }
                        Item::Sym(self.tx[d].pop().unwrap())
                    } else {
                        Item::Idle
                    }
                }
            };
            if let Item::Sym(s) = it {
                if !(s.k && s.d == SKP) {
                    self.y[d] += 1;
                }
            }
            let mut li = if self.force_lfps[d] { LineItem::Lfps } else { self.enc[d].enc(it) };
            if let (Some(g), LineItem::Code(_)) = (self.corrupt[d], li) {
                li = LineItem::Code(g);
                self.corrupt[d] = None;
            }
            self.c.feed(d, self.t, li);
        }
        self.t += 1;
    }

    pub fn run(&mut self, n: u64) {
        for _ in 0..n {
            self.tick();
        }
    }

    /// Run until both transmit queues are empty.
    pub fn flush(&mut self) {
        while !self.tx[0].is_empty() || !self.tx[1].is_empty() {
            self.tick();
        }
    }

    /// An LFPS burst of `len` ticks on direction `d`, followed by electrical idle.
    pub fn burst(&mut self, d: usize, len: u64) {
        for i in 0..len {
            let li = LineItem::Lfps;
            self.c.feed(d, self.t + i, li);
            let o = 1 - d;
            let _ = o;
        }
        self.c.feed(d, self.t + len, LineItem::Idle);
    }

    /// The healthy bring-up from Rx.Detect to U0 with the advertisements done in both directions.
    pub fn to_u0(&mut self) {
        self.to_idle();
        self.advertise();
    }

    /// Training up to the first idle symbols (no advertisement yet).
    pub fn to_idle(&mut self) {
        // Polling.LFPS: 18 bursts of 1 us every 10 us in both directions
        for _ in 0..18 {
            for d in 0..2 {
                for i in 0..500 {
                    self.c.feed(d, self.t + i, LineItem::Lfps);
                }
                self.c.feed(d, self.t + 500, LineItem::Idle);
            }
            self.t += 5000;
        }
        for d in 0..2 {
            for _ in 0..TSEQ_SETS {
                self.tx[d].tseq();
            }
            for _ in 0..12 {
                self.tx[d].ts(false, 0);
            }
            for _ in 0..24 {
                self.tx[d].ts(true, self.lf1[d]);
            }
            self.tx[d].set_scr_off(self.scr1[d]);
            for _ in 0..24 {
                self.tx[d].idle();
            }
        }
        self.flush();
        self.fill = [true; 2];
        self.seq = [0; 2];
        self.rx_seq = [0; 2];
    }

    /// The LGOOD / LCRD advertisement of both ports.
    pub fn advertise(&mut self) {
        for d in 0..2 {
            self.lc(d, Lc::Good(7));
            for x in 0..4 {
                self.lc(d, Lc::Lcrd(x));
            }
            self.cred[d] = 0;
        }
        self.flush();
        self.run(10);
    }

    pub fn lc(&mut self, d: usize, c: Lc) {
        self.tx[d].lc(c.word());
    }

    /// A header packet from `d` with the next sequence number; returns the sequence number used.
    pub fn hp(&mut self, d: usize, p: Pkt) -> u8 {
        let s = self.seq[d];
        self.seq[d] = (s + 1) & 7;
        self.tx[d].hp(&hp_bytes(p.to_dw(), Lcw { seq: s, ..Default::default() }));
        s
    }

    pub fn hp_seq(&mut self, d: usize, p: Pkt, seq: u8, dl: bool) {
        self.tx[d].hp(&hp_bytes(p.to_dw(), Lcw { seq, dl, ..Default::default() }));
    }

    /// The partner's LGOOD + LCRD for a header packet sent by `d` (`seq` as sent).
    pub fn ack(&mut self, d: usize, seq: u8) {
        // the acknowledgement follows the packet on the wire: let the packet finish first
        self.flush();
        let o = 1 - d;
        self.lc(o, Lc::Good(seq));
        let x = self.cred[d];
        self.lc(o, Lc::Lcrd(x));
        self.cred[d] = (x + 1) & 3;
    }

    /// A data packet from `d` followed by its payload.
    pub fn dp(&mut self, d: usize, dph: Dph, data: &[u8]) -> u8 {
        let s = self.seq[d];
        self.seq[d] = (s + 1) & 7;
        let b = hp_bytes(Pkt::Dp(dph).to_dw(), Lcw { seq: s, ..Default::default() });
        self.tx[d].hp(&b);
        self.tx[d].dpp(data, crc32(data), false);
        s
    }

    /// Both directions to electrical idle and the end-of-run evaluation.
    pub fn end(&mut self) -> Vec<&'static str> {
        self.flush();
        for d in 0..2 {
            self.c.feed(d, self.t, LineItem::Idle);
        }
        self.c.finish(self.t + 1);
        self.c.rule_set()
    }

    pub fn show(&self) {
        for v in &self.c.v {
            eprintln!("  {} {} t={}", v.rule.id(), v.msg, v.t);
        }
    }
}

/// Run a negative test body and compare the set of reported IDs with the rule's own.
pub fn expect(rule: Rule, ids: Vec<&'static str>, w: &W) {
    if ids != vec![rule.id()] {
        w.show();
    }
    assert_eq!(ids, vec![rule.id()], "{rule:?}: expected exactly its own ID");
}

impl W {
    /// Keep the link alive for `ticks` with an LUP / LDN every 5000 ticks.
    pub fn run_alive(&mut self, ticks: u64) {
        let mut left = ticks;
        while left > 0 {
            let n = left.min(5000);
            self.run(n);
            left -= n;
            self.lc(0, Lc::Ldn);
            self.lc(1, Lc::Lup);
            self.flush();
        }
    }

    /// Push raw (symbol, scramble) pairs on a direction.
    pub fn raw(&mut self, d: usize, syms: &[(Sym, bool)]) {
        for &(s, sc) in syms {
            self.tx[d].push_raw(s, sc);
        }
    }

    /// Enter U1 by a clean LGO_U1 / LAU / LPMA handshake (dir 0 requests) and go electrically idle.
    pub fn enter_u1(&mut self) {
        self.lc(0, Lc::GoU1);
        self.flush();
        self.lc(1, Lc::Lau);
        self.flush();
        self.fill = [false; 2];
        self.lc(0, Lc::Lpma);
        self.flush();
    }
}
