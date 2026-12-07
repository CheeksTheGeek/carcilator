// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Line-mode specific limits of the USB 3 checker that the model benches cannot place: the silence after LPMA of the Gen 1x2 and Gen 2x2 lines (a symbol put at a
//! chosen tick after the bench's own LPMA), the two copies of the data length of a Gen 2 data packet header (each alone wrong), and the SDS ordered set of a stream
//! that went Active without one. Written after the second mutation run (tools/mutate, docs/ref/usb3/mutation-report.md).

mod common;
mod gen2neg;

use gen2neg::W2;
use usb3::Rule;
use usb3::bench::Bench;
use usb3::checker::{CheckCfg, Checker};
use usb3::code::crc32;
use usb3::hdr::*;
use usb3::mac::*;
use usb3::proto::Job;
use usb3::sim::Tap;

/// A bench run of two ports that ends at the LPMA of a host-requested U1 entry (the line goes electrically idle there); `tick` is the checker's tick in ps.
fn u1_bench(gen2: bool) -> (Bench, u64) {
    let timing = if gen2 { Timing { x2: true, rxdetect_quiet: 50, tseq_sets: 40, ..Timing::gen2() } } else { Timing { x2: true, rxdetect_quiet: 50, tseq_sets: 40, ..Timing::default() } };
    let mut b = Bench::new(timing.clone(), timing);
    b.host.enumerate_and_loopback(&[1, 64], 5, 7);
    b.host.jobs.push_back(Job::GoUx(Ux::U1));
    assert!(b.run_to_done(8_000_000), "{:?}", b.host.stats.failed);
    (b, if gen2 { G2_TICK_PS } else { TICK_PS / 2 })
}

/// Does a symbol `off` ticks after the last symbol of the run (the LPMA's) on direction `dir` raise U3-P7?
fn silence_broken(b: &Bench, tick: u64, gen2: bool, dir: usize, off: u64) -> bool {
    let last = |tap: &Tap| tap.items.iter().rposition(|(_, it)| matches!(it, Item::Sym2(..) | Item::Sym(_) | Item::Sym2One(..))).expect("symbols");
    let (td, tu) = (b.down.items[last(&b.down)], b.up.items[last(&b.up)]);
    let tmax = td.0.max(tu.0);
    let mut down = Tap { items: b.down.items.clone(), periods: b.down.periods.clone() };
    let mut up = Tap { items: b.up.items.clone(), periods: b.up.periods.clone() };
    let t = tmax + off * tick;
    if dir == 0 {
        down.push(t, td.1, tick);
    } else {
        up.push(t, tu.1, tick);
    }
    let cfg = if gen2 { CheckCfg { tseq_sets: 40, ..CheckCfg::gen2x2() } } else { CheckCfg { tseq_sets: 40, ..CheckCfg::gen1x2() } };
    let mut c = Checker::new(cfg);
    c.feed_taps(&down, &up, t + 10 * tick);
    c.v.iter().any(|x| x.rule == Rule::UxSilence)
}

/// Gen 1x2 (1000 ps ticks): a symbol more than k(50) = 100 ticks (the ~100 ns allowance of Gen 1 x1, owner decision 2026-11-30) after the LPMA breaks the silence; the first flagged tick is the 102nd after the last symbol of the run (the checker
/// counts from the end of the LPMA word, one tick after its last symbol). Gen 2x2 (825 ps ticks): 75 Gen 1 ticks = 181 ticks; the first flagged is the 182nd.
#[test]
fn silence_after_lpma_at_gen1x2_and_gen2x2() {
    for (gen2, first) in [(false, 102u64), (true, 182)] {
        let (b, tick) = u1_bench(gen2);
        for dir in 0..2 {
            assert!(!silence_broken(&b, tick, gen2, dir, first - 1), "gen2 {gen2} dir {dir}: {} ticks after the LPMA", first - 1);
            assert!(silence_broken(&b, tick, gen2, dir, first), "gen2 {gen2} dir {dir}: {first} ticks after the LPMA");
            assert!(silence_broken(&b, tick, gen2, dir, first + 1), "gen2 {gen2} dir {dir}: {} ticks after the LPMA", first + 1);
        }
        // and well inside the window nothing is said
        assert!(!silence_broken(&b, tick, gen2, 0, 5));
    }
}

// ---------------------------------------------------------------- Gen 2 data packet header, SDS

fn msgs(c: &Checker, r: Rule) -> Vec<String> {
    c.v.iter().filter(|x| x.rule == r).map(|x| x.msg.clone()).collect()
}

fn any(m: &[String], s: &str) -> bool {
    m.iter().any(|x| x.contains(s))
}

/// A non-deferred data packet header carries its length twice: either copy that disagrees with the length field is a violation on its own.
#[test]
fn each_copy_of_the_length_alone() {
    let case = |flip: Option<usize>| {
        let mut w = W2::new();
        w.to_u0();
        w.flush();
        let b = hp_bytes_ssp(Pkt::Dp(Dph { addr: 1, ep: 1, seq: 0, len: 4, tt: TT_BULK, ..Default::default() }).to_dw(), Lcw { seq: 0, ..Default::default() });
        w.tx[0].dph(&b, 4);
        // the symbols of the header, as they would go on the line; one data symbol of the length copies is changed (the scrambler is additive: the bit flips in the descrambled byte)
        let mut syms = Vec::new();
        while let Some(s) = w.tx[0].pop() {
            syms.push(s);
        }
        let n = syms.len();
        if let Some(k) = flip {
            syms[n - k].d ^= 1;
        }
        w.inj[0].extend(syms);
        w.tx[0].dpp(&[1, 2, 3, 4], crc32(&[1, 2, 3, 4]), false);
        w.flush();
        w.run(40);
        msgs(&w.c, Rule::DphReplica)
    };
    // 1: the last byte (the second copy's high byte), 2: the second copy's low byte, 3: the first copy's high byte, 4: its low byte
    assert!(case(None).is_empty(), "{:?}", case(None));
    for k in 1..=4 {
        let m = case(Some(k));
        assert!(any(&m, "data length 4 but copies"), "symbol {k} from the end changed: {m:?}");
    }
}

/// Bring-up of a Gen 2 stream that goes Active (idle symbols) without an SDS ordered set.
fn no_sds_to_idle(w: &mut W2) {
    for _ in 0..18 {
        for d in 0..2 {
            w.burst(d, 1212);
        }
        w.t += 12121;
    }
    for d in 0..2 {
        w.tx[d].sync();
        for _ in 0..gen2neg::TSEQ_SETS {
            w.tx[d].tseq();
        }
        for i in 0..36 {
            if i % 32 == 0 {
                w.tx[d].sync();
            }
            w.tx[d].ts(i >= 12, 0);
        }
        for _ in 0..24 {
            w.tx[d].idle();
        }
    }
    w.flush();
    w.fill = [true; 2];
}

/// An SDS ordered set in a stream that is Active is a violation only when the stream already had one since the last training set; the first SDS of an Active stream
/// that skipped it is not "a second", and an SDS repeated during training is the ordering rule's other report.
#[test]
fn sds_in_a_running_stream() {
    // Active without ever having had an SDS: the first one is not flagged as a running-stream SDS
    let mut w = W2::new();
    no_sds_to_idle(&mut w);
    w.run(40);
    w.tx[0].sds();
    w.flush();
    w.run(40);
    assert!(!any(&msgs(&w.c, Rule::SdsOrder), "in a running data stream"), "{:?}", msgs(&w.c, Rule::SdsOrder));
    // a second one in the same stream is
    w.tx[0].sds();
    w.flush();
    w.run(40);
    assert!(any(&msgs(&w.c, Rule::SdsOrder), "in a running data stream"), "{:?}", msgs(&w.c, Rule::SdsOrder));
    // an SDS repeated while still training (no idle between) is not "running"
    let mut w = W2::new();
    w.tx[0].sync();
    w.tx[0].ts(false, 0);
    w.tx[0].sds();
    w.tx[0].sds();
    w.flush();
    assert!(!any(&msgs(&w.c, Rule::SdsOrder), "in a running data stream"), "{:?}", msgs(&w.c, Rule::SdsOrder));
}
