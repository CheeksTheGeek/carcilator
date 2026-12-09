// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Tests that close the survivors of the source mutation of the old checker code (lane ocapi5, `docs/ref/opencapi/mutation-report.md` item 3). Each test names
//! the rule, the DL 2.0 clause and the mutant it kills.
#![allow(clippy::needless_range_loop)]

mod common;
use common::*;
use opencapi::chk::{ChkCfg, Checker};
use opencapi::flit::*;
use opencapi::rules::Rule;
use opencapi::train::*;
use periph::Ps;

fn count(c: &Checker, r: Rule, t: Ps) -> usize {
    c.violations().iter().filter(|v| v.rule == r && v.t == t).count()
}

fn desk_block(cat: Cat) -> Beat {
    Beat::Block(Desk { x8: true, version: 4, ..Default::default() }.block(cat))
}

const S: Ps = SLOT_PS;

// ---- OC-DL-22 PatTime (DL 2.0 section 9.1: pattern A, then B, then sync; "or the remote transmitter has moved on") ----

#[test]
fn pat_time_remote_moved_on_by_b() {
    // direction 0 sends B 10 slots after A while the 100 slot limit has not passed, but the remote already sends B: no violation (kills `b_since || sync` -> `&&`)
    let mut cfg = ChkCfg::new(Cat::Dl40);
    cfg.t_a = 100 * S;
    let mut c = Checker::new(cfg);
    c.beat(0, 0, &Beat::A, false);
    c.beat(1, 0, &Beat::A, false);
    c.beat(1, 2 * S, &Beat::B(32), false);
    c.beat(0, 10 * S, &Beat::B(32), false);
    assert_eq!(count(&c, Rule::PatTime, 10 * S), 0, "{}", dump(&c));
    // and without the remote having moved on it is a violation at that time
    let mut cfg = ChkCfg::new(Cat::Dl40);
    cfg.t_a = 100 * S;
    let mut c = Checker::new(cfg);
    c.beat(0, 0, &Beat::A, false);
    c.beat(1, 0, &Beat::A, false);
    c.beat(0, 10 * S, &Beat::B(32), false);
    assert_eq!(count(&c, Rule::PatTime, 10 * S), 1, "{}", dump(&c));
}

#[test]
fn pat_time_remote_moved_on_by_blocks() {
    // the remote already sends training blocks (it skipped B): the early B is not judged by the time (kills `sync || blocks` -> `&&` in the A -> B check)
    let mut cfg = ChkCfg::new(Cat::Dl40);
    cfg.t_a = 100 * S;
    let mut c = Checker::new(cfg);
    c.beat(0, 0, &Beat::A, false);
    c.beat(1, 0, &Beat::A, false);
    c.beat(1, 2 * S, &desk_block(Cat::Dl40), false);
    c.beat(0, 10 * S, &Beat::B(32), false);
    assert_eq!(count(&c, Rule::PatTime, 10 * S), 0, "{}", dump(&c));
}

#[test]
fn pat_time_sync_after_remote_blocks() {
    // direction 0 sends the sync pattern 10 slots after B (limit 1000 slots) but the remote already sends training blocks: no violation (kills `sync || blocks` -> `&&` in B -> sync)
    let mut cfg = ChkCfg::new(Cat::Dl40);
    cfg.t_b = 1000 * S;
    cfg.t_a = 1000 * S;
    let mut c = Checker::new(cfg);
    c.beat(0, 0, &Beat::A, false);
    c.beat(1, 0, &Beat::A, false);
    c.beat(1, 2 * S, &desk_block(Cat::Dl40), false);
    c.beat(0, 10 * S, &Beat::B(32), false);
    c.beat(0, 20 * S, &Beat::Sync, false);
    assert_eq!(count(&c, Rule::PatTime, 20 * S), 0, "{}", dump(&c));
    // with only the remote B seen 9 slots ago and the limit not passed, the sync is reported at its time
    let mut cfg = ChkCfg::new(Cat::Dl40);
    cfg.t_b = 1000 * S;
    cfg.t_a = 1000 * S;
    let mut c = Checker::new(cfg);
    c.beat(0, 0, &Beat::A, false);
    c.beat(1, 0, &Beat::A, false);
    c.beat(0, 1000 * S, &Beat::B(32), false);
    c.beat(1, 1000 * S, &Beat::B(32), false);
    c.beat(0, 1010 * S, &Beat::Sync, false);
    assert_eq!(count(&c, Rule::PatTime, 1010 * S), 1, "remote B seen 9 slots ago, limit not passed: {}", dump(&c));
}

// ---- OC-DL-20 TrOrder ----

#[test]
fn tr_order_pattern_b_without_a() {
    // pattern B is only legal after pattern A (kills `disable TrOrder` at the pattern B emission)
    for prev in [None, Some(Beat::Zeros)] {
        let mut c = Checker::new(ChkCfg::new(Cat::Dl40));
        if let Some(p) = prev {
            c.beat(0, 500, &p, false);
        }
        c.beat(0, 1_000, &Beat::B(32), false);
        assert_eq!(count(&c, Rule::TrOrder, 1_000), 1, "{}", dump(&c));
    }
}

#[test]
fn tr_order_ts3_without_ts2() {
    // a TS3 block right after the sync pattern (TS1 state) is out of order (kills `disable TrOrder` at the TS3 emission)
    let mut cfg = ChkCfg::new(Cat::Dl40);
    cfg.t_a = 0;
    cfg.t_b = 0;
    let mut c = Checker::new(cfg);
    c.beat(0, 0, &Beat::A, false);
    c.beat(0, S, &Beat::B(32), false);
    c.beat(0, 2 * S, &Beat::Sync, false);
    c.beat(0, 3 * S, &Beat::Block(ts3(0x2C00)), false);
    assert_eq!(count(&c, Rule::TrOrder, 3 * S), 1, "{}", dump(&c));
    // the same block after TS2 is in order
    let mut c = Checker::new(ChkCfg::new(Cat::Dl40));
    c.beat(0, 0, &Beat::Block(ts2(0x2C00)), false);
    let n = count(&c, Rule::TrOrder, 0);
    c.beat(0, S, &Beat::Block(ts3(0x2C00)), false);
    assert!(count(&c, Rule::TrOrder, S) <= n, "{}", dump(&c));
}

// ---- OC-DL-26 DeskewFields (Tables 2-5, 2-6) ----

#[test]
fn deskew_fields_x4ol_capable_in_dl31_and_lane_7() {
    // a DL 3.1 marker that is x4 OL capable and not x8 is legal (kills `cat == Dl31` -> `!=` of the width check); lane 7 is the highest legal lane (kills `lane >= 8` -> `>= 7`)
    let ok = [
        (Cat::Dl31, Desk { x8: false, x4ol: true, version: 4, ..Default::default() }),
        (Cat::Dl31, Desk { x8: true, x4ol: true, version: 4, ..Default::default() }),
        (Cat::Dl31, Desk { x8: true, lane: 7, version: 4, ..Default::default() }),
        (Cat::Dl30, Desk { x8: true, lane: 7, version: 4, ..Default::default() }),
        (Cat::Dl40, Desk { x8: true, lane: 7, version: 4, ..Default::default() }),
    ];
    for (cat, d) in ok {
        let mut c = Checker::new(ChkCfg::new(cat));
        c.beat(0, 1_000, &Beat::Block(d.block(cat)), false);
        assert_eq!(count(&c, Rule::DeskewFields, 1_000), 0, "{cat:?} {d:?}: {}", dump(&c));
    }
    // the neighbours are violations
    let bad = [
        (Cat::Dl31, Desk { x8: false, x4ol: false, version: 4, ..Default::default() }),
        (Cat::Dl40, Desk { x8: false, x4ol: true, version: 4, ..Default::default() }),
        (Cat::Dl31, Desk { x8: true, lane: 8, version: 4, ..Default::default() }),
        (Cat::Dl40, Desk { x8: true, lane: 8, version: 4, ..Default::default() }),
    ];
    for (cat, d) in bad {
        let mut c = Checker::new(ChkCfg::new(cat));
        c.beat(0, 1_000, &Beat::Block(d.block(cat)), false);
        assert_eq!(count(&c, Rule::DeskewFields, 1_000), 1, "{cat:?} {d:?}: {}", dump(&c));
    }
}

// ---- OC-DL-30 GoodLane ----

#[test]
fn good_lane_in_ts3() {
    // the good-lane word of a TS3 block is judged too (kills `disable GoodLane` of the TS3 branch)
    for cat in [Cat::Dl30, Cat::Dl31, Cat::Dl40] {
        let mut c = Checker::new(ChkCfg::new(cat));
        c.beat(0, 1_000, &Beat::Block(ts3(0x3C00)), false);
        assert_eq!(count(&c, Rule::GoodLane, 1_000), 1, "{cat:?}: {}", dump(&c));
        let mut c = Checker::new(ChkCfg::new(cat));
        let w = if cat == Cat::Dl30 { 0x2F00 } else { 0x2C00 };
        c.beat(0, 1_000, &Beat::Block(ts3(w)), false);
        assert_eq!(count(&c, Rule::GoodLane, 1_000), 0, "{cat:?}: {}", dump(&c));
    }
}

// ---- OC-DL-23 Sync ----

#[test]
fn sync_flit_right_after_the_sync_pattern() {
    // the sync pattern must be followed by a training set, a flit is reported as the sync rule at its own time (kills `disable Sync` in `train_flit`)
    let idle = Flit::idle(Cat::Dl40, &Dlc::default(), false);
    let mut cfg = ChkCfg::new(Cat::Dl40);
    cfg.t_a = 0;
    cfg.t_b = 0;
    let mut c = Checker::new(cfg);
    c.beat(0, 0, &Beat::A, false);
    c.beat(0, S, &Beat::B(32), false);
    c.beat(0, 2 * S, &Beat::Sync, false);
    c.beat(0, 3 * S, &Beat::Flit(idle), false);
    assert_eq!(count(&c, Rule::Sync, 3 * S), 1, "{}", dump(&c));
}

// ---- OC-DL-3 Frame, OC-DL-10 PrevRunLen (DL 2.0 3, 4.10: a control flit is followed by its data flits) ----

#[test]
fn frame_short_idle_without_short_flit_next_inside_a_run() {
    // a 16-byte idle flit that no short flit next announced does not chain: with data owed it is a framing error (kills `prev_sfn && len == 16` -> `||`)
    let mut h = H::new(Cat::Dl40);
    h.ctl(0, 2, 1, |_| {});
    let t = h.idle(0, true, |_| {});
    assert!(h.c.violations().iter().any(|v| v.rule == Rule::Frame && v.t == t), "{}", h.dump());
}

#[test]
fn frame_replay_nack_inside_a_data_run() {
    // a replay flit with NACK while data are owed is a framing error at its own time, with 2 and with 1 data flit owed (kills the literals / comparison / disable of the guard)
    for rl in [2u8, 1, 8] {
        let mut h = H::new(Cat::Dl40);
        h.ctl(0, rl, 1, |_| {});
        let a = h.ack_seq(0);
        let t = h.replay(0, true, 0, 0, a);
        assert!(h.c.violations().iter().any(|v| v.rule == Rule::Frame && v.t == t), "rl {rl}: {}", h.dump());
    }
    // a replay flit without NACK inside a run is not this error
    let mut h = H::new(Cat::Dl40);
    h.ctl(0, 2, 1, |_| {});
    let a = h.ack_seq(0);
    let t = h.replay(0, false, 0, 0, a);
    assert!(!h.c.violations().iter().any(|v| v.rule == Rule::Frame && v.t == t), "{}", h.dump());
    // with nothing owed it is none either
    let mut h = H::new(Cat::Dl40);
    h.frame(0, 2, 1);
    let a = h.ack_seq(0);
    let t = h.replay(0, true, 0, 0, a);
    assert!(!h.c.violations().iter().any(|v| v.rule == Rule::Frame && v.t == t), "{}", h.dump());
}

// ---- OC-DL-1 Crc ----

#[test]
fn crc_of_idle_and_replay_flits() {
    for cat in [Cat::Dl30, Cat::Dl31, Cat::Dl40] {
        let mut h = H::new(cat);
        let mut f = Flit::idle(cat, &Dlc::default(), false);
        f.b[63] ^= 0x10;
        let t = h.put(0, f);
        assert!(h.c.violations().iter().any(|v| v.rule == Rule::Crc && v.t == t), "{cat:?} idle: {}", h.dump());
        let mut h = H::new(cat);
        let a = h.ack_seq(0);
        let mut f = Flit::replay(cat, &Dlc { nack: true, ..Default::default() }, 0, a, 0);
        f.b[63] ^= 0x10;
        let t = h.put(0, f);
        assert!(h.c.violations().iter().any(|v| v.rule == Rule::Crc && v.t == t), "{cat:?} replay: {}", h.dump());
    }
}

// ---- OC-DL-4 Stall (stalled data run length of idle flits, DL 2.0 5.1.11) ----

#[test]
fn stall_run_length_9_is_out_of_range_even_when_stalled() {
    // stalled data run length is at most 8 (kills `srl > 8` -> `> 9`): x'9' with the stalled bit set and no stall expected
    let mut h = H::new(Cat::Dl40);
    let t = h.idle(0, false, |d| {
        d.stalled = true;
        d.srl = 9;
    });
    assert!(h.c.violations().iter().any(|v| v.rule == Rule::Stall && v.t == t), "{}", h.dump());
    // 8 is the largest legal value
    let mut h = H::new(Cat::Dl40);
    h.idle(0, false, |d| {
        d.stalled = true;
        d.srl = 8;
    });
    assert!(h.none(), "{}", h.dump());
}

#[test]
fn stall_ends_with_the_owed_run_length() {
    // after a stalled control flit with 3 data flits, an idle flit that is not stalled must carry the 3 owed (kills the inversion of `else if was_expect`)
    let mut h = H::new(Cat::Dl40);
    h.ctl(0, 3, 1, |d| d.stalled = true);
    h.idle(0, false, |d| d.srl = 3);
    for k in 0..3 {
        h.data(0, 10 + k);
    }
    assert!(h.none(), "{}", h.dump());
}

#[test]
fn stall_run_length_without_a_stall() {
    // a stalled data run length that nothing stalled is reported at its time (kills `disable Stall` of that emission)
    let mut h = H::new(Cat::Dl40);
    let t = h.idle(0, false, |d| d.srl = 3);
    assert!(h.c.violations().iter().any(|v| v.rule == Rule::Stall && v.t == t), "{}", h.dump());
}

// ---- OC-DL-15 ReplayLast (DL 2.0 5.2.12, 9: the starting sequence number of the last replay flit equals the one of the others) ----

#[test]
fn replay_last_in_a_two_flit_sequence() {
    // the comparison of the penultimate and the last flit already applies to a sequence of two flits (kills `n >= 2` -> `n > 2`, and `2 -> 3`)
    let mut h = H::new(Cat::Dl40);
    let a = h.ack_seq(0);
    h.replay(1, true, 0, 0, a);
    let t = h.replay(1, true, 1, 0, a);
    h.idle(1, false, |_| {});
    assert!(h.c.violations().iter().any(|v| v.rule == Rule::ReplayLast && v.t == t), "{}", h.dump());
}

// ---- OC-DL-12 AckLate ----

#[test]
fn ack_late_after_a_replay_that_ended_exactly_one_window_ago() {
    // flits accepted before an error are due `ack_window` after their acceptance even when the replay that ended the error ended exactly at `t - window` (kills `t - w >= clear` -> `>`)
    let mut cfg = cfg_loose(Cat::Dl40);
    let w = 100_000;
    cfg.ack_window = w;
    let mut h = H::with(cfg);
    h.at(1, 10_000);
    h.ctl(1, 0, 1, |_| {});
    h.ctl_bad_crc(1, 0, 2);
    h.stream(1, false, 9, 0, 0);
    let clear = h.t[1];
    h.at(0, clear + w);
    let t = h.idle(0, false, |_| {});
    assert!(h.c.violations().iter().any(|v| v.rule == Rule::AckLate && v.t == t), "{}", h.dump());
}

// ---- OC-DL-46 PmRecalExcl: the width-change messages (host 4, 5, 8, 9; device 6, 7, DL 2.0 7.2) ----

#[test]
fn pm_recal_excl_message_codes() {
    let mut cfg = cfg_loose(Cat::Dl31);
    cfg.pm_enabled = true;
    cfg.recal = true;
    let flagged = |host: u8, dev: Option<u8>| {
        let mut h = H::with(cfg.clone());
        if let Some(c) = dev {
            h.at(1, 10_000);
            h.idle(1, false, |d| d.pm = c);
        }
        h.at(0, 20_000);
        h.idle(0, false, |d| {
            d.recal = 1;
            d.pm = 0;
        });
        h.at(0, 20_000 + S);
        let t = h.idle(0, false, |d| {
            d.recal = 2;
            d.pm = host;
        });
        h.c.violations().iter().any(|v| v.rule == Rule::PmRecalExcl && v.t == t)
    };
    for code in 0u8..=9 {
        assert_eq!(flagged(code, None), matches!(code, 4 | 5 | 8 | 9), "host message {code}");
        assert_eq!(flagged(0, Some(code)), matches!(code, 6 | 7), "device message {code}");
    }
}
