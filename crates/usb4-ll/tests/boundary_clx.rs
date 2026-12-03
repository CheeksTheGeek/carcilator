// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(clippy::needless_range_loop, clippy::field_reassign_with_default, clippy::type_complexity, clippy::manual_range_contains)]
//! The Gen 3 low power rules (USB4 4.2.1.6.1.2, 4.2.1.6.5.1) at every count and limit: two synthetic directions on lane 0 built with the codecs; one tick is 6600 ps, so every
//! limit is tested at the tick on either side of it.
use std::collections::BTreeSet;
use usb4_ll::checker::{CheckCfg, Checker};
use usb4_ll::enc23::{Os, Ts};
use usb4_ll::lane::LaneTx23;
use usb4_ll::line::*;
use usb4_ll::t::*;

struct Dir {
    tx: LaneTx23,
    w: Vec<Word>,
}

impl Dir {
    fn new() -> Dir {
        let mut d = Dir { tx: LaneTx23::new(Gen::G3), w: Vec::new() };
        d.tx.slos(false);
        d.tx.slos(false);
        d.tx.slos(true);
        d.tx.slos(true);
        for _ in 0..16 {
            d.tx.ts(Ts::new(false, 0, 0));
        }
        for _ in 0..8 {
            d.tx.ts(Ts::new(true, 0, 0));
        }
        d.flush();
        d.data(6);
        d
    }
    fn flush(&mut self) {
        let q: Vec<Word> = self.tx.q.drain(..).collect();
        self.w.extend(q);
    }
    fn data(&mut self, n: usize) {
        for _ in 0..n {
            let b: Vec<u8> = (0..16).map(|i| IDLE_PACKET[i % 4]).collect();
            self.tx.data_sym(&b);
        }
        self.flush();
    }
    fn os(&mut self, o: Os, n: usize) {
        for _ in 0..n {
            self.tx.os(o);
        }
        self.flush();
    }
    fn ei(&mut self, n: usize) {
        for _ in 0..n {
            self.w.push(Word::EI);
        }
    }
    /// Idle until `tick`: Data Symbols (the Port keeps sending Idle Packets until it has something else to send; idle would reset the lane).
    fn pad_to(&mut self, tick: usize) {
        while self.w.len() < tick {
            self.data(1);
        }
    }
    fn pad_ei_to(&mut self, tick: usize) {
        while self.w.len() < tick {
            self.w.push(Word::EI);
        }
    }
    fn lfps(&mut self, cycles: usize) {
        for _ in 0..cycles {
            for k in 0..8 {
                self.w.push(Word::lfps(k < 4));
            }
        }
    }
}

fn check(d0: &Dir, d1: &Dir, a_is_dfp: bool) -> BTreeSet<&'static str> {
    let cfg = CheckCfg { tscale: 1000, a_is_dfp, ..CheckCfg::default() };
    let mut chk = Checker::new(cfg);
    let quiet = Pins { lane: [Word::EI; 3], sb: Some(false), ssc: false };
    let n = d0.w.len().max(d1.w.len()) + 8;
    for i in 0..n {
        let mut a = quiet;
        let mut b = quiet;
        a.lane[0] = *d0.w.get(i).unwrap_or(&Word::EI);
        b.lane[0] = *d1.w.get(i).unwrap_or(&Word::EI);
        chk.feed(i as u64 * TICK_G23_PS, &a, &b);
    }
    chk.rule_ids().into_iter().filter(|r| r.starts_with("U4L-L")).collect()
}

/// A CL1 entry: dir 0 requests, dir 1 answers `d1` ticks after the first request, dir 0 sends CL_OFF `d2` ticks after the first answer; `gap` data symbols follow the last
/// CL_OFF before idle.
struct Entry {
    d1: usize,
    n_ack: usize,
    d2: usize,
    n_off: usize,
    gap: usize,
    ack: Os,
    a_is_dfp: bool,
}

impl Default for Entry {
    fn default() -> Entry {
        Entry { d1: 100, n_ack: 375, d2: 60, n_off: 375, gap: 0, ack: Os::Cl1Ack, a_is_dfp: true }
    }
}

fn entry(e: &Entry) -> BTreeSet<&'static str> {
    let mut d0 = Dir::new();
    let mut d1 = Dir::new();
    let s = d0.w.len();
    // the requester sends CL1_REQ until its CL_OFF start
    d0.os(Os::Cl1Req, e.d1 + e.d2);
    d0.os(Os::ClOff, e.n_off);
    d0.data(e.gap);
    d1.pad_to(s + e.d1);
    d1.os(e.ack, e.n_ack);
    check(&d0, &d1, e.a_is_dfp)
}

#[test]
fn a_clean_entry_is_quiet() {
    let r = entry(&Entry::default());
    assert!(r.is_empty(), "{r:?}");
}

#[test]
fn l4_first_response_within_tclxrequest() {
    // the response of dir 1: a Device Router's limit is 2 us, a Host Router's 14 us
    for (a_is_dfp, lim) in [(true, T_CLX_REQUEST_MAX_DEVICE), (false, T_CLX_REQUEST_MAX_HOST)] {
        let ok = (lim / TICK_G23_PS) as usize;
        for d1 in [ok - 1, ok, ok + 1, ok + 2] {
            let r = entry(&Entry { d1, a_is_dfp, ..Entry::default() });
            assert_eq!(r.contains("U4L-L4"), (d1 as u64) * TICK_G23_PS > lim, "dfp {a_is_dfp}: response after {d1} ticks: {r:?}");
        }
    }
}

#[test]
fn l5_first_cl_off_within_tclxresponse() {
    let ok = (T_CLX_RESPONSE_MAX / TICK_G23_PS) as usize;
    for d2 in [ok - 1, ok, ok + 1] {
        let r = entry(&Entry { d2, ..Entry::default() });
        assert_eq!(r.contains("U4L-L5"), (d2 as u64) * TICK_G23_PS > T_CLX_RESPONSE_MAX, "CL_OFF after {d2} ticks: {r:?}");
    }
}

#[test]
fn l2_l3_375_to_391_acks_and_offs() {
    for n in [374usize, 375, 376, 391, 392] {
        let want = !(375..=391).contains(&n);
        for ack in [Os::Cl1Ack, Os::Cl2Ack] {
            let r = entry(&Entry { n_ack: n, ack, ..Entry::default() });
            assert_eq!(r.contains("U4L-L2"), want, "{ack:?} x {n}: {r:?}");
        }
        let r = entry(&Entry { n_off: n, ..Entry::default() });
        assert_eq!(r.contains("U4L-L3"), want, "CL_OFF x {n}: {r:?}");
    }
}

#[test]
fn l6_the_transmitter_is_off_within_ttxoff_of_the_last_cl_off() {
    // the idle starts `gap + 1` ticks after the last CL_OFF; tTxOff 100 ns + one unit = 16.15 ticks
    for gap in [14usize, 15, 16, 17] {
        let r = entry(&Entry { gap, ..Entry::default() });
        let idle_after = (gap as u64 + 1) * TICK_G23_PS;
        assert_eq!(r.contains("U4L-L6"), idle_after > T_TX_OFF_MAX_G23 + TICK_G23_PS, "{gap} data symbols after the last CL_OFF: {r:?}");
    }
}

#[test]
fn l1_the_request_is_sent_back_to_back() {
    // a data symbol between two request Ordered Sets before any answer
    let mut d0 = Dir::new();
    let mut d1 = Dir::new();
    d0.os(Os::Cl1Req, 20);
    d0.data(1);
    d0.os(Os::Cl1Req, 20);
    d1.pad_to(d0.w.len() + 2);
    let r = check(&d0, &d1, true);
    assert!(r.contains("U4L-L1"), "{r:?}");
    // after the answer, data in the run of requests would be fine: here the answer starts first
    let mut d0 = Dir::new();
    let mut d1 = Dir::new();
    let s = d0.w.len();
    d0.os(Os::Cl1Req, 20);
    d1.pad_to(s + 5);
    d1.os(Os::Cl1Ack, 375);
    d0.data(1);
    d0.os(Os::ClOff, 375);
    let r = check(&d0, &d1, true);
    assert!(!r.contains("U4L-L1"), "{r:?}");
}

#[test]
fn l2_l7_cl_nack_16_times_and_the_retry_time() {
    for n in [15usize, 16, 17] {
        let mut d0 = Dir::new();
        let mut d1 = Dir::new();
        let s = d0.w.len();
        d0.os(Os::Cl1Req, 30);
        d1.pad_to(s + 5);
        d1.os(Os::ClNack, n);
        let r = check(&d0, &d1, true);
        assert_eq!(r.contains("U4L-L2"), n != 16, "CL_NACK x {n}: {r:?}");
    }
    // a new request `gap` ticks after the CL_NACK run ended (tCLxRetry 1.5 us = 227.3 ticks)
    for gap in [226usize, 227, 228, 229] {
        let mut d0 = Dir::new();
        let mut d1 = Dir::new();
        let s = d0.w.len();
        d0.os(Os::Cl1Req, 30);
        d1.pad_to(s + 5);
        d1.os(Os::ClNack, 16);
        let end = d1.w.len();
        d1.ei(1);
        d0.pad_to(end + gap);
        d0.os(Os::Cl1Req, 5);
        let r = check(&d0, &d1, true);
        assert_eq!(r.contains("U4L-L7"), (gap as u64) * TICK_G23_PS < T_CLX_RETRY_MIN, "retry after {gap} ticks: {r:?}");
    }
}

#[test]
fn l9_the_exit_lfps_bursts() {
    // dir 0 starts the exit with `n0` cycles, dir 1 answers with `n1` cycles that start 10 cycles later
    let burst = |n0: usize, n1: usize| {
        let mut d0 = Dir::new();
        let mut d1 = Dir::new();
        d0.ei(10);
        d1.ei(10);
        let u = d0.w.len();
        d0.lfps(n0);
        d0.ei(3);
        d1.pad_ei_to(u + 80);
        d1.lfps(n1);
        d1.ei(3);
        check(&d0, &d1, true)
    };
    for n0 in [14usize, 15, 16, 17, 24] {
        let r = burst(n0, 20);
        assert_eq!(r.contains("U4L-L9"), n0 < 16, "initiator {n0} cycles: {r:?}");
    }
    // the response: at least 5 cycles, and not longer than tLFPSDuration (2.56 us) / 20 ns = 128 cycles
    for n1 in [3usize, 4, 5, 6, 127, 128, 129, 130] {
        let r = burst(30, n1);
        let max = (T_LFPS_DURATION_MAX / LFPS_T_PERIOD_MIN) as usize;
        assert_eq!(r.contains("U4L-L9"), n1 < 5 || n1 > max, "response {n1} cycles: {r:?}");
    }
}

#[test]
fn l6_with_rs_fec_the_transmitter_may_stay_on_for_one_more_block() {
    // RS-FEC: every item of a block of 12 Symbols arrives with the block; tTxOff then counts from the last CL_OFF in a block, 25 units later at the latest
    let flagged = |k: usize| {
        let mut tx = LaneTx23::new(Gen::G3);
        tx.slos(false);
        tx.slos(false);
        tx.slos(true);
        tx.slos(true);
        tx.start_fec();
        for _ in 0..16 {
            tx.ts(Ts::new(false, 0, 0));
        }
        for _ in 0..8 {
            tx.ts(Ts::new(true, 0, 0));
        }
        for _ in 0..375 {
            tx.os(Os::ClOff);
        }
        tx.pad_fec();
        // the next block: its first (k - 25) chunks, then idle
        let mut w: Vec<Word> = tx.q.drain(..).collect();
        for _ in 0..36 {
            let b: Vec<u8> = (0..16).map(|i| IDLE_PACKET[i % 4]).collect();
            tx.data_sym(&b);
        }
        let next: Vec<Word> = tx.q.drain(..).collect();
        // the idle starts k units after the last chunk of the CL_OFF block
        w.extend(next.into_iter().take(k - 1));
        let d0 = Dir { tx: LaneTx23::new(Gen::G3), w };
        let d1 = Dir { tx: LaneTx23::new(Gen::G3), w: Vec::new() };
        check(&d0, &d1, true).contains("U4L-L6")
    };
    // the idle starts k units after the last CL_OFF block; the limit is 100 ns + one unit + 25 units (the block), measured from the last CL_OFF Symbol of the block
    let lim_units = ((T_TX_OFF_MAX_G23 + TICK_G23_PS + 25 * TICK_G23_PS) / TICK_G23_PS) as usize;
    let first_flagged = (lim_units - 3..lim_units + 6).find(|&k| flagged(k)).expect("a late idle is flagged");
    assert!(first_flagged >= lim_units && first_flagged <= lim_units + 2, "first flagged {first_flagged} (nominal {})", lim_units + 1);
    for k in lim_units - 3..first_flagged {
        assert!(!flagged(k), "{k}");
    }
    for k in first_flagged..lim_units + 6 {
        assert!(flagged(k), "{k}");
    }
    // pinned: the threshold of this stream (one unit of the block latency moves it)
    assert_eq!(first_flagged, lim_units + 1, "threshold");
}
