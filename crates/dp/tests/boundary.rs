// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The numeric limits of the rule checker, each tested at the exact boundary (the last good value reports nothing, the first bad value reports the rule): these are the tests that
//! kill the +1 / -1 mutants of `dp::mutation::lim` (tools/dp/mutate.sh).

use dp::Rule;
use dp::aux::{Burst, Rep, Req, Side, UI_PS};
use dp::chk::Checker;
use dp::link::Link;
use dp::lt::SrcCfg;
use dp::ml::{Mode, SstCfg};
use dp::mst;
use dp::sink::SinkCfg;

const MS: u64 = 1_000_000_000;
const US: u64 = 1_000_000;

struct T {
    c: Checker,
    t: u64,
}

impl T {
    fn new() -> T {
        let mut c = Checker::new(4);
        c.hpd(0, false);
        c.hpd(100 * MS, true);
        T { c, t: 100 * MS }
    }

    /// A request at `start` and its reply 60 us after the request; returns the end of the reply.
    fn xact_at(&mut self, start: u64, req: &Req, rep: &Rep) -> u64 {
        let rb = Burst::new(Side::Source, start, &req.to_bytes(), 28, UI_PS);
        self.c.burst(&rb);
        let pb = Burst::new(Side::Sink, rb.end + 60 * US, &rep.to_bytes(), 28, UI_PS);
        self.c.burst(&pb);
        self.t = pb.end;
        pb.end
    }

    fn xact(&mut self, req: &Req, rep: &Rep) -> u64 {
        self.xact_at(self.t + 20 * US, req, rep)
    }

    fn caps(&mut self, rd_iv: u8) {
        let mut d = [0u8; 16];
        d[..4].copy_from_slice(&[0x14, 0x1e, 0x84, 0x80]);
        d[14] = rd_iv;
        self.xact(&Req::native_read(0, 16), &Rep::ack(&d));
    }

    fn cfg(&mut self) {
        self.xact(&Req::native_write(0x100, &[0x1e, 0x84]), &Rep::ack(&[]));
        self.xact(&Req::native_write(0x108, &[1]), &Rep::ack(&[]));
    }

    /// Select a pattern; returns the end of the write.
    fn tps(&mut self, b: u8) -> u64 {
        self.xact(&Req::native_write(0x102, &[b, 0, 0, 0, 0]), &Rep::ack(&[]))
    }

    fn status_at(&mut self, start: u64) {
        self.xact_at(start, &Req::native_read(0x202, 6), &Rep::ack(&[0; 6]));
    }

    fn has(&self, r: Rule) -> bool {
        self.c.viol.iter().any(|v| v.rule == r)
    }
}

/// `f(value)` must report `rule` exactly for the values in `bad` and not for those in `good`.
fn edge(rule: Rule, good: &[u64], bad: &[u64], f: &dyn Fn(u64) -> bool) {
    for &g in good {
        assert!(!f(g), "{} {:?}: {g} must be accepted", rule.id(), rule);
    }
    for &b in bad {
        assert!(f(b), "{} {:?}: {b} must be reported", rule.id(), rule);
    }
}

// ---- AUX line --------------------------------------------------------------------------------------------------------------------

fn aux_line(ui: u64, zeros: usize) -> Checker {
    let mut c = Checker::new(4);
    c.hpd(0, false);
    c.hpd(100 * MS, true);
    c.burst(&Burst::new(Side::Source, 200 * MS, &Req::native_read(0, 1).to_bytes(), zeros, ui));
    c
}

#[test]
fn ui_bounds() {
    // the half bit time is 0.4 .. 0.6 us (Table 3-5): ui = twice that
    let f = |half: u64| aux_line(half * 2, 28).viol.iter().any(|v| v.rule == Rule::UiBounds);
    edge(Rule::UiBounds, &[400_000, 400_001, 599_999, 600_000], &[399_999, 600_001], &f);
}

#[test]
fn preamble_zeros() {
    let f = |z: u64| aux_line(UI_PS, z as usize).viol.iter().any(|v| v.rule == Rule::PreSync);
    edge(Rule::PreSync, &[26, 27, 31, 32], &[25, 33], &f);
}

#[test]
fn bus_park() {
    let f = |gap: u64| {
        let mut t = T::new();
        let a = Burst::new(Side::Source, 200 * MS, &Req::native_read(0, 1).to_bytes(), 28, UI_PS);
        t.c.burst(&a);
        t.c.burst(&Burst::new(Side::Sink, a.end + gap, &Rep::ack(&[0]).to_bytes(), 28, UI_PS));
        t.has(Rule::BusPark)
    };
    edge(Rule::BusPark, &[10_000, 10_001], &[9_999], &f);
}

#[test]
fn reply_latency() {
    let f = |d: u64| {
        let mut t = T::new();
        let a = Burst::new(Side::Source, 200 * MS, &Req::native_read(0, 1).to_bytes(), 28, UI_PS);
        t.c.burst(&a);
        t.c.burst(&Burst::new(Side::Sink, a.end + d, &Rep::ack(&[0]).to_bytes(), 28, UI_PS));
        t.has(Rule::ReplyLatency)
    };
    edge(Rule::ReplyLatency, &[299 * US, 300 * US], &[300 * US + 1], &f);
}

/// A checker that has read the LTTPR capability field of `n` repeaters (PHY_REPEATER_CNT = 80h >> (n - 1)).
fn with_lttpr(n: usize) -> T {
    let mut t = T::new();
    t.caps(0);
    let cap = [0x14, 0x1e, 0x80u8 >> (n - 1), 0x55, 4];
    t.xact(&Req::native_read(0xf0000, 5), &Rep::ack(&cap));
    t
}

#[test]
fn reply_latency_with_lttprs_is_300_us_plus_350_us_per_repeater() {
    for n in [1usize, 2, 8] {
        let f = |d: u64| {
            let mut t = with_lttpr(n);
            let a = Burst::new(Side::Source, t.t + 20 * US, &Req::native_read(0, 1).to_bytes(), 28, UI_PS);
            t.c.burst(&a);
            t.c.burst(&Burst::new(Side::Sink, a.end + d, &Rep::ack(&[0]).to_bytes(), 28, UI_PS));
            t.has(Rule::ReplyLatency)
        };
        let lim = (300 + 350 * n as u64) * US;
        edge(Rule::ReplyLatency, &[300 * US, lim - 1, lim], &[lim + 1], &f);
    }
}

#[test]
fn request_spacing_with_lttprs_is_3_2_ms_not_400_us() {
    let f = |gap: u64| {
        let mut t = with_lttpr(2);
        let a = Burst::new(Side::Source, t.t + 20 * US, &Req::native_read(0, 1).to_bytes(), 28, UI_PS);
        t.c.burst(&a);
        t.c.burst(&Burst::new(Side::Source, a.end + gap, &Req::native_read(0, 1).to_bytes(), 28, UI_PS));
        t.has(Rule::RequestSpacing)
    };
    edge(Rule::RequestSpacing, &[3200 * US, 3200 * US + 1], &[400 * US, 3200 * US - 1], &f);
}

#[test]
fn request_spacing() {
    // an unanswered request, the next one `gap` later; after a hot plug the limit is 3.2 ms, afterwards 400 us
    let f = |gap: u64, hot: bool| {
        let mut t = T::new();
        if !hot {
            t.caps(0);
        }
        let a = Burst::new(Side::Source, t.t + 20 * US, &Req::native_read(0, 1).to_bytes(), 28, UI_PS);
        t.c.burst(&a);
        t.c.burst(&Burst::new(Side::Source, a.end + gap, &Req::native_read(0, 1).to_bytes(), 28, UI_PS));
        t.has(Rule::RequestSpacing)
    };
    edge(Rule::RequestSpacing, &[400 * US, 400 * US + 1], &[400 * US - 1], &|g| f(g, false));
    edge(Rule::RequestSpacing, &[3200 * US, 3200 * US + 1], &[3200 * US - 1], &|g| f(g, true));
}

// ---- HPD -------------------------------------------------------------------------------------------------------------------------

fn hpd_low(w: u64) -> Checker {
    let mut c = Checker::new(4);
    c.hpd(0, false);
    c.hpd(100 * MS, true);
    c.hpd(200 * MS, false);
    c.hpd(200 * MS + w, true);
    c
}

#[test]
fn hpd_pulse_widths() {
    let f = |w: u64| hpd_low(w).viol.iter().any(|v| v.rule == Rule::HpdPulse);
    edge(Rule::HpdPulse, &[MS / 2, MS / 2 + 1, MS - 1, MS, 2 * MS + 1, 3 * MS], &[MS / 2 - 1, MS + 1, 2 * MS], &f);
}

#[test]
fn irq_spacing() {
    let f = |gap: u64| {
        let mut c = hpd_low(600 * US);
        let rise = 200 * MS + 600 * US;
        c.hpd(rise + gap, false);
        c.hpd(rise + gap + 600 * US, true);
        c.viol.iter().any(|v| v.rule == Rule::IrqSpacing)
    };
    edge(Rule::IrqSpacing, &[2 * MS, 2 * MS + 1], &[2 * MS - 1], &f);
}

// ---- link training ---------------------------------------------------------------------------------------------------------------

#[test]
fn cr_wait() {
    let f = |w: u64| {
        let mut t = T::new();
        t.caps(0);
        t.cfg();
        let e = t.tps(0x21);
        t.status_at(e + w);
        t.has(Rule::CrWait)
    };
    edge(Rule::CrWait, &[100 * US, 100 * US + 1], &[100 * US - 1], &f);
}

#[test]
fn eq_wait() {
    let f = |w: u64, iv: u8| {
        let mut t = T::new();
        t.caps(iv);
        t.cfg();
        let e = t.tps(0x27 & 0x7);
        t.status_at(e + w);
        t.has(Rule::EqWait)
    };
    edge(Rule::EqWait, &[400 * US, 400 * US + 1], &[400 * US - 1], &|w| f(w, 0));
    edge(Rule::EqWait, &[4 * MS, 4 * MS + 1], &[4 * MS - 1], &|w| f(w, 1));
    edge(Rule::EqWait, &[12 * MS], &[12 * MS - 1], &|w| f(w, 3));
}

#[test]
fn defer_limit() {
    let f = |n: u64| {
        let mut t = T::new();
        t.caps(0);
        t.cfg();
        t.tps(0x21);
        for _ in 0..n {
            t.xact(&Req::native_read(0x202, 6), &Rep::defer());
        }
        t.xact(&Req::native_read(0x202, 6), &Rep::ack(&[0; 6]));
        t.has(Rule::DeferLimit)
    };
    edge(Rule::DeferLimit, &[6, 7], &[8, 9], &f);
}


/// Clock recovery loop: `n` status reads without lock, then a lane setting write; the loop limit (five reads with the same adjust request, ten reads in all) is reported by that write.
fn cr_reads(n: u64, same: bool) -> bool {
    let mut t = T::new();
    t.caps(0);
    t.cfg();
    t.tps(0x21);
    for i in 0..n {
        let a = if same { 0x01 } else { (i + 1) as u8 };
        let at = t.t + 150 * US;
        t.xact_at(at, &Req::native_read(0x202, 6), &Rep::ack(&[0, 0, 0, 0, a, a]));
    }
    let at = t.t + 150 * US;
    t.xact_at(at, &Req::native_write(0x103, &[0, 0, 0, 0]), &Rep::ack(&[]));
    t.has(Rule::CrLoopLimit)
}

#[test]
fn cr_loop_limit_same_request() {
    edge(Rule::CrLoopLimit, &[1, 4], &[5, 6], &|n| cr_reads(n, true));
}

#[test]
fn cr_loop_limit_total_reads() {
    edge(Rule::CrLoopLimit, &[1, 9], &[10, 11], &|n| cr_reads(n, false));
}

#[test]
fn eq_loop_limit() {
    let f = |n: u64| {
        let mut t = T::new();
        t.caps(0);
        t.cfg();
        t.tps(0x22);
        for _ in 0..n {
            let at = t.t + 500 * US;
            t.xact_at(at, &Req::native_read(0x202, 6), &Rep::ack(&[0x03, 0x03, 0, 0, 0, 0]));
        }
        let at = t.t + 500 * US;
        t.xact_at(at, &Req::native_write(0x103, &[0, 0, 0, 0]), &Rep::ack(&[]));
        t.has(Rule::EqLoopLimit)
    };
    edge(Rule::EqLoopLimit, &[1, 5], &[6, 7], &f);
}

// ---- main link -------------------------------------------------------------------------------------------------------------------

fn video(cfg: SstCfg, ms: u64) -> Link {
    let lanes = cfg.lanes;
    let mut l = Link::new(SinkCfg::default(), cfg);
    l.plug(100 * MS);
    let r = l.train(SrcCfg { max_lanes: lanes, ..Default::default() });
    assert!(r.ok, "{:?}", r.log);
    l.enc.set_mode(Mode::Video);
    l.run_to(l.now + ms * MS);
    l.finish();
    l
}

fn rules_of(l: &Link) -> Vec<Rule> {
    l.chk.viol.iter().map(|v| v.rule).collect()
}

#[test]
fn transfer_unit_length() {
    let f = |tu: u64| rules_of(&video(SstCfg { tu: tu as usize, ..Default::default() }, 30)).contains(&Rule::TuStuffing);
    edge(Rule::TuStuffing, &[32, 33, 63, 64], &[31, 65], &f);
}

#[test]
fn idle_pattern_interval() {
    let f = |p: u64| {
        let mut l = Link::new(SinkCfg::default(), SstCfg { idle_period: p as usize, ..Default::default() });
        l.plug(100 * MS);
        let _ = l.train(SrcCfg::default());
        l.run_to(l.now + 60 * MS);
        l.finish();
        rules_of(&l).contains(&Rule::IdlePattern)
    };
    edge(Rule::IdlePattern, &[8192], &[8191, 8193], &f);
}

#[test]
fn scrambler_reset_interval() {
    let f = |p: u64| rules_of(&video(SstCfg { sr_period: p, ..Default::default() }, 200)).contains(&Rule::ScramblerReset);
    edge(Rule::ScramblerReset, &[512], &[511, 513], &f);
}

// ---- MST -------------------------------------------------------------------------------------------------------------------------

#[test]
fn act_keepout_positions() {
    // the ACT sequence occupies four MTPH positions; legal starts are 35 ..= 984 and 1020
    let f = |p: u64| !mst::act_start_ok(p);
    edge(Rule::ActKeepout, &[35, 36, 983, 984, 1020], &[0, 1, 34, 985, 988, 1019, 1021, 1023], &f);
}

#[test]
fn sr_interval_in_mtps() {
    let f = |n: u64| {
        let mut c = Checker::new(4);
        let mut e = mst::MstEnc::new();
        e.sr_interval = n;
        let mut src = |_: u8, _: usize| mst::Slot::Data(0);
        for i in 0..(3 * n + 10) {
            let m = e.next_mtp(&mut src);
            c.mtp(i, &m);
        }
        c.viol.iter().any(|v| v.rule == Rule::SrInterval)
    };
    edge(Rule::SrInterval, &[1024], &[1023, 1025], &f);
}

#[test]
fn sideband_length() {
    let h = mst::SbHeader { lct: 1, lcr: 1, rad: vec![], broadcast: false, path: false, smt: true, emt: true, msn: false };
    // a packet of at most 48 bytes: header 3 bytes + data + CRC
    let f = |n: u64| {
        let p = mst::encode(&h, &vec![7u8; n as usize], 0);
        mst::check(&p).iter().any(|v| v.0 == Rule::SidebandFraming)
    };
    edge(Rule::SidebandFraming, &[43, 44], &[45, 46], &f);
}

#[test]
fn payload_slots() {
    // allocations may end at slot 63
    let f = |n: u64| {
        let mut c = mst::MstChk::new();
        c.table_write(1, 1, n as u8);
        let mut e = mst::MstEnc::new();
        e.stage(&[(1, 1, n as u8)]);
        e.request_act();
        let mut src = |_: u8, _: usize| mst::Slot::Data(0x11);
        for _ in 0..200 {
            let m = e.next_mtp(&mut src);
            c.mtp(&m);
        }
        c.viol.iter().any(|v| v.0 == Rule::PayloadCompact)
    };
    edge(Rule::PayloadCompact, &[62, 63], &[64], &f);
}

// ---- 128b/132b -------------------------------------------------------------------------------------------------------------------

#[test]
fn phy_frame_length() {
    let f = |frame: u64| {
        let mut l = Link::new128(SinkCfg::default(), 4);
        l.enc128.frame = frame;
        l.plug(100 * MS);
        let _ = l.train(SrcCfg::default());
        l.run_to(l.now + 30 * MS);
        l.finish();
        rules_of(&l).contains(&Rule::SyncInterval)
    };
    edge(Rule::SyncInterval, &[384], &[380, 388], &f);
}
