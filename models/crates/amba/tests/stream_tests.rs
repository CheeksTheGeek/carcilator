// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! AXI4-Stream: positive streams from the source/sink models, one negative scenario per `StreamRule`, and the AXI4-Lite subset.

#![allow(clippy::type_complexity, clippy::needless_range_loop)]

use amba::lite::*;
use amba::stream::*;
use amba::*;

fn packets(cfg: &StreamCfg, seed: u64, n: usize, sparse: bool) -> Vec<Packet> {
    random_packets(cfg, seed, n, sparse)
}

fn run(cfg: StreamCfg, seed: u64, n: usize, sparse: bool, vp: u32, rp: u32) -> StreamPair {
    let mut p = StreamPair::new(cfg.clone(), seed, vp, rp);
    for pk in packets(&cfg, seed, n, sparse) {
        p.send(&pk);
    }
    assert!(p.run(2_000_000), "did not finish");
    assert!(p.ck.violations.is_empty(), "{}", p.ck.violations.iter().take(5).map(|v| v.to_string()).collect::<Vec<_>>().join("\n"));
    assert!(p.sink.sb.errors.is_empty(), "scoreboard: {:?}", &p.sink.sb.errors[..p.sink.sb.errors.len().min(5)]);
    p
}

#[test]
fn widths_with_backpressure_and_interleaving() {
    for bytes in [1usize, 2, 3, 4, 8, 16, 32, 64] {
        let mut cfg = StreamCfg::new(bytes);
        cfg.user_per_byte = if bytes <= 16 { 3 } else { 1 };
        let p = run(cfg, bytes as u64, 120, true, 60, 55);
        assert!(p.ck.stats.stalls > 0 && p.ck.stats.ready_idle > 0 && p.ck.stats.idle > 0, "backpressure and gaps exercised: {:?}", p.ck.stats);
        assert!(p.sink.sb.packets == 120);
    }
}

#[test]
fn optional_signals_absent() {
    for (strb, keep) in [(false, false), (true, false), (false, true), (true, true)] {
        let mut cfg = StreamCfg::new(8);
        cfg.has_strb = strb;
        cfg.has_keep = keep;
        run(cfg, 5, 80, true, 80, 70);
    }
}

#[test]
fn continuous_packets() {
    let mut cfg = StreamCfg::new(8);
    cfg.continuous = true;
    cfg.has_strb = false;
    let p = run(cfg, 9, 100, false, 70, 60);
    assert!(p.ck.violations.is_empty());
}

#[test]
fn axi5_stream_wakeup() {
    let mut cfg = StreamCfg::new(4);
    cfg.wakeup = true;
    run(cfg, 12, 60, true, 50, 50);
}

#[test]
fn streams_interleave_per_transfer() {
    let cfg = StreamCfg::new(4);
    let mut p = StreamPair::new(cfg.clone(), 3, 100, 100);
    for k in 0..6u32 {
        p.send(&Packet::data(k % 3, k % 2, &[k as u8; 40]));
    }
    assert!(p.run(100_000));
    // observe interleaving: count switches of (id,dest) before TLAST
    let mut p2 = StreamPair::new(cfg, 3, 100, 100);
    for k in 0..6u32 {
        p2.send(&Packet::data(k % 3, k % 2, &[k as u8; 40]));
    }
    for _ in 0..3 {
        p2.step(false);
    }
    let mut open: Option<(u32, u32)> = None;
    let mut interleaved = false;
    for _ in 0..2000 {
        let tx = p2.src.sig.clone();
        let rdy = p2.sink.tready;
        if tx.tvalid && rdy {
            let k = (tx.beat.id, tx.beat.dest);
            if open.is_some_and(|o| o != k) {
                interleaved = true;
            }
            open = if tx.beat.last { None } else { Some(k) };
        }
        p2.step(true);
    }
    assert!(interleaved, "transfers of different streams interleaved");
    assert!(p2.ck.violations.is_empty());
}

#[test]
fn scoreboard_detects_corruption_and_loss() {
    let cfg = StreamCfg::new(4);
    let mut sb = StreamScoreboard::default();
    let pk = Packet::data(1, 2, &[1, 2, 3, 4, 5]);
    sb.expect(&pk);
    let mut beats = StreamSource::beats_of(&cfg, &pk);
    beats[1].data[0] ^= 0x10;
    for b in &beats {
        sb.transfer(&cfg, b);
    }
    assert!(!sb.errors.is_empty(), "a flipped byte is caught");
    let mut sb = StreamScoreboard::default();
    sb.expect(&pk);
    sb.finish();
    assert!(!sb.errors.is_empty(), "a lost packet is caught");
    let mut sb = StreamScoreboard::default();
    sb.expect(&pk);
    let beats = StreamSource::beats_of(&cfg, &pk);
    // TLAST dropped from the end: the packet merges into the next / never ends
    for b in &beats[..beats.len() - 1] {
        sb.transfer(&cfg, b);
    }
    sb.finish();
    assert!(!sb.errors.is_empty(), "a missing TLAST is caught");
}

// ---- one negative scenario per rule

struct Sc {
    ck: StreamChecker,
    tx: StreamTx,
    rdy: bool,
}

fn beat(cfg: &StreamCfg, last: bool) -> Beat {
    Beat { data: vec![0xa5; cfg.data_bytes], strb: cfg.keep_mask(), keep: cfg.keep_mask(), last, id: 1, dest: 2, user: 0 }
}

impl Sc {
    fn new(cfg: StreamCfg) -> Sc {
        let mut s = Sc { ck: StreamChecker::new(cfg), tx: StreamTx::default(), rdy: false };
        s.ck.sample(false, &s.tx, false, &XStream::default());
        s.ck.sample(false, &s.tx, false, &XStream::default());
        s.tick();
        s
    }
    fn tick(&mut self) {
        self.ck.sample(true, &self.tx, self.rdy, &XStream::default());
    }
    fn xtick(&mut self, x: XStream) {
        self.ck.sample(true, &self.tx, self.rdy, &x);
    }
    fn xfer(&mut self, b: Beat) {
        self.tx.tvalid = true;
        self.tx.beat = b;
        self.rdy = true;
        self.tick();
        self.tx.tvalid = false;
        self.rdy = false;
    }
}

fn base() -> StreamCfg {
    StreamCfg::new(4)
}

fn stream_scenarios() -> Vec<(StreamRule, fn(bool) -> StreamChecker)> {
    use StreamRule::*;
    let mut v: Vec<(StreamRule, fn(bool) -> StreamChecker)> = Vec::new();
    v.push((TvalidLowInReset, |m| {
        let mut ck = StreamChecker::new(base());
        let tx = StreamTx { tvalid: m, ..Default::default() };
        ck.sample(false, &tx, false, &XStream::default());
        ck
    }));
    v.push((TvalidAfterResetEdge, |m| {
        let mut ck = StreamChecker::new(base());
        ck.sample(false, &StreamTx::default(), false, &XStream::default());
        let tx = StreamTx { tvalid: m, ..Default::default() };
        ck.sample(true, &tx, true, &XStream::default());
        ck
    }));
    v.push((TvalidDrop, |m| {
        let mut s = Sc::new(base());
        s.tx.tvalid = true;
        s.tx.beat = beat(&base(), true);
        s.tick();
        if m {
            s.tx.tvalid = false;
        } else {
            s.rdy = true;
        }
        s.tick();
        s.ck
    }));
    v.push((StreamStable, |m| {
        let mut s = Sc::new(base());
        s.tx.tvalid = true;
        s.tx.beat = beat(&base(), true);
        s.tick();
        if m {
            s.tx.beat.dest = 3;
        }
        s.rdy = true;
        s.tick();
        s.ck
    }));
    v.push((KeepStrbReserved, |m| {
        let mut s = Sc::new(base());
        let mut b = beat(&base(), true);
        b.keep = 0b0111;
        b.strb = if m { 0b1111 } else { 0b0111 };
        s.xfer(b);
        s.ck
    }));
    v.push((ContinuousInterleave, |m| {
        let mut cfg = base();
        cfg.continuous = true;
        cfg.has_strb = false;
        let mut s = Sc::new(cfg.clone());
        s.xfer(beat(&cfg, false));
        let mut b = beat(&cfg, true);
        if m {
            b.id = 9;
        }
        s.xfer(b);
        s.ck
    }));
    v.push((ContinuousNull, |m| {
        let mut cfg = base();
        cfg.continuous = true;
        cfg.has_strb = false;
        let mut s = Sc::new(cfg.clone());
        let mut b = beat(&cfg, false);
        if m {
            b.keep = 0b0111;
        }
        s.xfer(b);
        s.xfer(beat(&cfg, true));
        s.ck
    }));
    v.push((XTvalid, |m| {
        let mut s = Sc::new(base());
        s.xtick(XStream { tvalid: m, ..Default::default() });
        s.ck
    }));
    v.push((XTready, |m| {
        let mut s = Sc::new(base());
        s.tx.tvalid = true;
        s.tx.beat = beat(&base(), true);
        s.xtick(XStream { tready: m, ..Default::default() });
        s.ck
    }));
    v.push((XStreamPayload, |m| {
        let mut s = Sc::new(base());
        s.tx.tvalid = true;
        s.tx.beat = beat(&base(), true);
        s.xtick(XStream { data: m, ..Default::default() });
        s.ck
    }));
    v.push((WakeupDrop, |m| {
        let mut cfg = base();
        cfg.wakeup = true;
        let mut s = Sc::new(cfg.clone());
        s.tx.tvalid = true;
        s.tx.twakeup = true;
        s.tx.beat = beat(&cfg, true);
        s.tick();
        if m {
            s.tx.twakeup = false;
        }
        s.rdy = true;
        s.tick();
        s.ck
    }));
    v
}

#[test]
fn every_stream_rule_has_a_clean_trace_and_a_triggering_mutation() {
    let sc = stream_scenarios();
    let mut seen = std::collections::HashSet::new();
    for (rule, f) in &sc {
        assert!(seen.insert(*rule));
        let clean = f(false);
        assert!(clean.violations.is_empty(), "{rule:?}: clean trace: {}", clean.violations.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(" | "));
        assert!(f(true).fired(*rule), "{rule:?} not triggered by its mutation");
    }
    for r in StreamRule::all() {
        assert!(seen.contains(&r), "{r:?} has no scenario");
    }
}

// ---- AXI4-Lite / AXI5-Lite

fn lite_run(cfg: Cfg, seed: u64, vp: u32, rp: u32, max_out: usize) {
    let bus = cfg.data_bytes;
    let mut ck = amba::check::Checker::new({
        let mut c = cfg.clone();
        c.timeout = 2000;
        c
    });
    let mut m = LiteManager::new(cfg.clone(), seed);
    m.valid_pct = vp;
    m.ready_pct = rp;
    m.max_out = max_out;
    let mut s = LiteRegs::new(cfg.clone(), 0x4000, 16, seed ^ 7);
    s.ready_pct = rp;
    s.ro_regs = 2;
    // script: write every register with byte strobes, read back, errors: RO write, out of range
    let mut shadow = vec![vec![0u8; bus]; 16];
    let mut expect: Vec<LiteResult> = Vec::new();
    let mut rng = Rng::new(seed);
    // ops are issued in order but writes and reads are separate channels: only one kind per register at a time
    for round in 0..40 {
        let i = (round % 18) as usize;
        let addr = 0x4000 + (i * bus) as u64;
        let data: Vec<u8> = (0..bus).map(|_| rng.next_u64() as u8).collect();
        let strb = if rng.pct(50) { cfg.strb_mask() } else { rng.next_u64() as u128 & cfg.strb_mask() };
        m.push(LiteOp::Write { addr, data: data.clone(), strb });
        let resp = if i >= 16 { DECERR } else if i < 2 { SLVERR } else { OKAY };
        expect.push(LiteResult::Write { addr, resp });
        if resp == OKAY {
            for l in 0..bus {
                if strb >> l & 1 != 0 {
                    shadow[i][l] = data[l];
                }
            }
        }
    }
    let mut cyc = 0u64;
    let mut reads_pushed = false;
    for _ in 0..3 {
        ck.sample(false, &m.sig, &s.sig, &Xf::default());
        m.clock(false, &s.sig);
        s.clock(false, &MgrSig::default());
    }
    while cyc < 200_000 {
        let (ms, ss) = (m.sig.clone(), s.sig.clone());
        ck.sample(true, &ms, &ss, &Xf::default());
        m.clock(true, &ss);
        s.clock(true, &ms);
        cyc += 1;
        if m.done() && s.idle() {
            if !reads_pushed {
                reads_pushed = true;
                for i in 0..18usize {
                    let addr = 0x4000 + (i * bus) as u64;
                    m.push(LiteOp::Read { addr });
                    let (data, resp) = if i >= 16 { (vec![0; bus], DECERR) } else { (shadow[i].clone(), OKAY) };
                    expect.push(LiteResult::Read { addr, data, resp });
                }
            } else {
                break;
            }
        }
    }
    ck.finish();
    assert!(ck.violations.is_empty(), "{}", ck.violations.iter().take(4).map(|v| v.to_string()).collect::<Vec<_>>().join("\n"));
    // writes complete in order among themselves, reads among themselves
    let w_got: Vec<_> = m.results.iter().filter(|r| matches!(r, LiteResult::Write { .. })).cloned().collect();
    let r_got: Vec<_> = m.results.iter().filter(|r| matches!(r, LiteResult::Read { .. })).cloned().collect();
    let w_exp: Vec<_> = expect.iter().filter(|r| matches!(r, LiteResult::Write { .. })).cloned().collect();
    let r_exp: Vec<_> = expect.iter().filter(|r| matches!(r, LiteResult::Read { .. })).cloned().collect();
    assert_eq!(w_got, w_exp);
    assert_eq!(r_got, r_exp);
}

#[test]
fn axi4_lite_registers() {
    for bus in [4usize, 8] {
        for (vp, rp, out) in [(100, 100, 1), (60, 50, 4), (100, 30, 8)] {
            lite_run(Cfg::lite(bus), 1 + bus as u64, vp, rp, out);
        }
    }
}

#[test]
fn axi5_lite_registers_any_width_and_ids() {
    for bus in [4usize, 8, 16, 64] {
        let mut cfg = Cfg::new(Proto::Axi5Lite, bus);
        cfg.id_bits = 4;
        lite_run(cfg, 40 + bus as u64, 70, 60, 4);
    }
}

#[test]
fn lite_driver_against_register_block() {
    for (proto, bus) in [(Proto::Axi4Lite, 4usize), (Proto::Axi4Lite, 8), (Proto::Axi5Lite, 16)] {
        let mut cfg = Cfg::new(proto, bus);
        if proto == Proto::Axi5Lite {
            cfg.id_bits = 3;
        }
        let mut drv = LiteDriver::new(cfg.clone(), 17, 0x100, 16, 3, 60);
        drv.mgr.valid_pct = 60;
        drv.mgr.ready_pct = 50;
        let mut regs = LiteRegs::new(cfg.clone(), 0x100, 16, 5);
        regs.ro_regs = 3;
        regs.ready_pct = 70;
        let mut ck = amba::check::Checker::new(cfg);
        for _ in 0..3 {
            ck.sample(false, &drv.mgr.sig, &regs.sig, &Xf::default());
            drv.clock(false, &regs.sig);
            regs.clock(false, &MgrSig::default());
        }
        for _ in 0..50_000 {
            let (m, s) = (drv.mgr.sig.clone(), regs.sig.clone());
            ck.sample(true, &m, &s, &Xf::default());
            drv.clock(true, &s);
            regs.clock(true, &m);
            if drv.done() {
                break;
            }
        }
        ck.finish();
        assert!(drv.done());
        assert!(ck.violations.is_empty(), "{:?}", ck.violations.first().map(|v| v.to_string()));
        assert!(drv.errors().is_empty(), "{:?}", drv.errors());
    }
}

/// Report-site test (site-level mutation run, tools/mutate/run.sh): the continuous-packet rule is also reported on the last beat (null bytes below data bytes).
#[test]
fn site_continuous_last_beat_null_below_data() {
    let mut cfg = base();
    cfg.continuous = true;
    cfg.has_strb = false;
    let mut s = Sc::new(cfg.clone());
    s.xfer(beat(&cfg, false));
    let mut b = beat(&cfg, true);
    b.keep = 0b1011;
    s.xfer(b);
    assert!(s.ck.violations.iter().any(|v| v.rule == StreamRule::ContinuousNull && v.msg.contains("null bytes below data bytes")), "{:?}", s.ck.violations);
}
