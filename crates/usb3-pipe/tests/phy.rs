// SPDX-License-Identifier: GPL-3.0-or-later
//! PHY behaviour tests (reset, power states, receiver detect, LFPS, data path, symbol lock, polarity) with the PIPE checker running on every cycle (it must stay
//! silent on a correct MAC) and one negative test per PIPE rule (`neg` is an exhaustive match over `PipeRule`).

use usb3_pipe::line::LineItem;
use usb3_pipe::code::*;
use usb3_pipe::line::Sym;
use usb3_pipe::checker::PipeChecker;
use usb3_pipe::phy::*;
use usb3_pipe::pipe::*;
use usb3_pipe::PipeRule;

struct H {
    phy: Phy,
    chk: PipeChecker,
    m: MacSigs,
    line_in: LineItem,
    far: bool,
    out: PhySigs,
    line_out: LineItem,
}

impl H {
    fn new(fault: PhyFault) -> H {
        let mut phy = Phy::new(PhyTiming::default());
        phy.fault = fault;
        H { phy, chk: PipeChecker::default(), m: MacSigs::default(), line_in: LineItem::Idle, far: true, out: PhySigs::default(), line_out: LineItem::Idle }
    }
    fn step(&mut self) {
        let (p, lo) = self.phy.tick(&self.m, self.line_in, self.far);
        self.chk.cycle(&self.m, &p, self.line_in, lo, self.far);
        self.out = p;
        self.line_out = lo;
    }
    fn run(&mut self, n: u32) {
        for _ in 0..n {
            self.step();
        }
    }
    /// Cycles until PhyStatus is seen (returns the number of cycles it stayed high).
    fn wait_status(&mut self) -> u32 {
        for _ in 0..200 {
            self.step();
            if self.out.phy_status {
                let mut n = 1;
                loop {
                    self.step();
                    if !self.out.phy_status {
                        return n;
                    }
                    n += 1;
                    if n > 300 {
                        return n;
                    }
                }
            }
        }
        panic!("no PhyStatus");
    }
    /// Reset sequence: hold Reset#, release it, wait for PhyStatus to drop.
    fn reset(&mut self) {
        self.m = MacSigs::default();
        self.run(5);
        self.m.reset_n = true;
        self.run(1);
        for _ in 0..100 {
            self.step();
            if !self.out.phy_status {
                return;
            }
        }
        panic!("PhyStatus stuck after reset");
    }
    fn power(&mut self, p: u8) -> u32 {
        self.m.power_down = p;
        self.wait_status()
    }
}

#[test]
fn reset_and_power_states_with_one_phystatus_pulse_each() {
    let mut h = H::new(PhyFault::None);
    h.reset();
    assert_eq!(h.phy.power_state(), pd::P2);
    assert_eq!(h.power(pd::P0), 1);
    assert_eq!(h.phy.power_state(), pd::P0);
    assert_eq!(h.power(pd::P1), 1);
    assert_eq!(h.power(pd::P0), 1);
    assert_eq!(h.power(pd::P2), 1);
    assert_eq!(h.power(pd::P3), 1);
    assert_eq!(h.power(pd::P2), 1);
    assert_eq!(h.power(pd::P0), 1);
    h.run(10);
    assert!(h.chk.v.is_empty(), "{:?}", h.chk.v.iter().map(|v| (v.rule.id(), v.msg.clone())).collect::<Vec<_>>());
}

#[test]
fn receiver_detect_in_p2_and_p3() {
    let mut h = H::new(PhyFault::None);
    h.reset();
    for (state, far) in [(pd::P2, true), (pd::P2, false), (pd::P3, true), (pd::P3, false)] {
        if h.phy.power_state() != state {
            h.m.tx_detect_rx = false;
            h.power(state);
        }
        h.far = far;
        h.m.tx_detect_rx = true;
        h.m.tx_elec_idle = true;
        h.step();
        let mut seen = None;
        for _ in 0..100 {
            if h.out.phy_status {
                seen = Some(h.out.rx_status);
                break;
            }
            h.step();
        }
        assert_eq!(seen, Some(if far { rxs::DETECTED } else { rxs::OK }), "detect in P{state} far {far}");
        if state == pd::P3 {
            // PhyStatus and the result are held until TxDetectRx drops (8.7)
            h.run(10);
            assert!(h.out.phy_status && h.out.rx_status == seen.unwrap());
        } else {
            h.step();
            assert!(!h.out.phy_status, "a single pulse in P2");
        }
        h.m.tx_detect_rx = false;
        h.run(3);
        assert!(!h.out.phy_status);
    }
    assert!(h.chk.v.is_empty(), "{:?}", h.chk.v.iter().map(|v| (v.rule.id(), v.msg.clone())).collect::<Vec<_>>());
}

#[test]
fn lfps_transmit_in_p0_and_p1_and_receive_reflection() {
    let mut h = H::new(PhyFault::None);
    h.reset();
    h.power(pd::P0);
    // P0: TxElecIdle + TxDetectRx = LFPS
    h.m.tx_elec_idle = true;
    h.m.tx_detect_rx = true;
    h.run(PhyTiming::default().tx_latency as u32 + 2);
    assert_eq!(h.line_out, LineItem::Lfps);
    h.run(500);
    assert_eq!(h.line_out, LineItem::Lfps);
    h.m.tx_detect_rx = false;
    h.run(5);
    assert_eq!(h.line_out, LineItem::Idle);
    // P1: TxElecIdle deasserted = LFPS
    h.power(pd::P1);
    h.m.tx_elec_idle = false;
    h.run(5);
    assert_eq!(h.line_out, LineItem::Lfps);
    h.m.tx_elec_idle = true;
    h.run(5);
    assert_eq!(h.line_out, LineItem::Idle);
    // receive: a burst on the line appears on RxElecIdle (delayed, same length)
    h.line_in = LineItem::Lfps;
    let mut low = 0;
    for _ in 0..60 {
        h.step();
        if !h.out.rx_elec_idle {
            low += 1;
        }
    }
    h.line_in = LineItem::Idle;
    for _ in 0..40 {
        h.step();
        if !h.out.rx_elec_idle {
            low += 1;
        }
    }
    assert_eq!(low, 60, "RxElecIdle low for the length of the burst");
    assert!(h.chk.v.is_empty(), "{:?}", h.chk.v.iter().map(|v| (v.rule.id(), v.msg.clone())).collect::<Vec<_>>());
}

/// Run two PHYs back to back (line crossed, one tick), MAC 1 sends `syms`, collect what MAC 2 receives.
fn crossover(syms: &[(u8, bool)], polarity: bool, corrupt_at: Option<usize>) -> Vec<(u8, bool, u8)> {
    let mut a = Phy::new(PhyTiming::default());
    let mut b = Phy::new(PhyTiming::default());
    let mut ma = MacSigs { reset_n: true, power_down: pd::P0, tx_elec_idle: true, rx_termination: true, ..Default::default() };
    let mb = MacSigs { reset_n: true, power_down: pd::P0, tx_elec_idle: true, rx_termination: true, rx_polarity: polarity, ..Default::default() };
    let (mut la, mut lb) = (LineItem::Idle, LineItem::Idle);
    let mut got = Vec::new();
    let mut i = 0;
    let mut n_tx = 0usize;
    for cyc in 0..2000 {
        if cyc == 40 {
            ma.tx_elec_idle = false;
        }
        if cyc >= 40 && i < syms.len() {
            ma.tx_data = syms[i].0;
            ma.tx_data_k = syms[i].1;
            i += 1;
        } else if cyc >= 40 {
            ma.tx_elec_idle = true;
        }
        let (_pa, mut oa) = a.tick(&ma, lb, true);
        let (pb, ob) = b.tick(&mb, la, true);
        if let LineItem::Code(_) = oa {
            if Some(n_tx) == corrupt_at {
                oa = LineItem::Code(0);
            }
            n_tx += 1;
        }
        if pb.rx_valid {
            got.push((pb.rx_data, pb.rx_data_k, pb.rx_status));
        }
        la = oa;
        lb = ob;
    }
    got
}

#[test]
fn data_path_symbol_lock_polarity_and_errors() {
    let mut syms = vec![(0x11u8, false), (0x22, false), (COM, true)];
    syms.extend((0..32u8).map(|i| (i.wrapping_mul(9), false)));
    syms.push((SKP, true));
    syms.push((SHP, true));
    let got = crossover(&syms, false, None);
    // symbols before the first COM are dropped (lock = first COM, defined here), everything after arrives in order with RxStatus OK
    let want: Vec<(u8, bool, u8)> = syms[2..].iter().map(|&(d, k)| (d, k, rxs::OK)).collect();
    assert_eq!(got, want);
    // an inverted receive polarity is corrected by RxPolarity on the receiving side: sending through an inverting channel is modelled by the MAC setting rx_polarity
    // on a stream that was inverted on the line; here both sides agree, so inverting the receive side alone breaks decoding (status decode error or no lock)
    let bad = crossover(&syms, true, None);
    assert_ne!(bad, want);
    // a corrupted code group is reported with RxStatus 100b and the substitute K28.4
    let got = crossover(&syms, false, Some(10));
    assert!(got.iter().any(|&(d, k, s)| d == SUB && k && s == rxs::DECODE_ERR), "{got:?}");
}

/// The MAC sends data blocks (U0 idle) at 10 GT/s while the line delivers data blocks; one received header is XORed with `mask`; the MAC sends a TS1 block (Recovery) after it when `react`.
fn bh_run(mask: u8, react: bool, h: &mut H) {
    h.reset();
    h.power(pd::P0);
    h.m.rate = 1;
    h.wait_status();
    h.m.tx_elec_idle = false;
    let mut blk = 0u32;
    for i in 0..6000u32 {
        let pos = (i % 16) as u8;
        h.line_in = LineItem::Sym2(Sym { d: 0x5a, k: false });
        let ts1_at = if react { 400 } else { u32::MAX };
        let recovery = i / 16 >= ts1_at / 16 && ts1_at != u32::MAX;
        h.m.tx_start_block = pos == 0;
        h.m.tx_sync_header = if recovery { 0b1100 } else { 0b0011 };
        h.m.tx_data = if recovery && pos == 0 { 0x1e } else { 0x5a };
        if pos == 0 {
            blk += 1;
            if blk == 20 {
                h.phy.bh_inject = Some(mask);
            }
        }
        h.step();
    }
}

/// A MAC that ignores an uncorrectable block header (two bits wrong) and enters a low power state `after` bytes after the header block: the rule `U3-PIPE-13` ends the run when
/// that is 64 bytes or later (the header may belong to the LPMA of the entry itself before that, 7.2.4.2.1).
fn bh_leave(after: u32) -> bool {
    let mut h = H::new(PhyFault::None);
    h.reset();
    h.power(pd::P0);
    h.m.rate = 1;
    h.wait_status();
    h.m.tx_elec_idle = false;
    let mut left = None;
    for i in 0..4000u32 {
        let pos = (i % 16) as u8;
        h.line_in = LineItem::Sym2(Sym { d: 0x5a, k: false });
        h.m.tx_start_block = pos == 0;
        h.m.tx_sync_header = 0b0011;
        h.m.tx_data = 0x5a;
        if pos == 0 && i / 16 == 20 {
            h.phy.bh_inject = Some(0b0011);
            left = Some(i + after);
        }
        if left == Some(i) {
            h.m.tx_elec_idle = true;
            h.m.power_down = pd::P1;
        }
        h.step();
    }
    h.chk.rule_set().contains(&"U3-PIPE-13")
}

#[test]
fn an_uncorrectable_header_followed_by_a_low_power_entry_is_a_violation() {
    assert!(!bh_leave(20), "a power state change within 64 bytes of the header is moot");
    assert!(bh_leave(200), "a MAC that carries on into U1 ignored the header error");
}

#[test]
fn block_header_errors_are_handled_by_the_mac_not_the_phy() {
    // one bit wrong: corrected, no Recovery; the MAC that goes to Recovery anyway is wrong (same rule)
    for (mask, react, ok) in [(0b0001, false, true), (0b0001, true, false), (0b0011, true, true), (0b0101, false, false), (0b1010, true, true)] {
        let mut h = H::new(PhyFault::None);
        bh_run(mask, react, &mut h);
        assert_eq!(h.phy.bh_injected, 1);
        assert_eq!(h.chk.rule_set().is_empty(), ok, "mask {mask:04b} react {react}: {:?}", h.chk.v.iter().map(|v| (v.rule.id(), v.msg.clone())).collect::<Vec<_>>());
    }
}

/// The negative for one PIPE rule: the reported rule IDs.
fn neg(rule: PipeRule) -> Vec<&'static str> {
    let mut h = H::new(match rule {
        PipeRule::LfpsLatency => PhyFault::LfpsRxLate,
        PipeRule::DetectResult => PhyFault::DetectAlwaysPresent,
        PipeRule::RxBlock => PhyFault::RxStartEveryByte,
        _ => PhyFault::None,
    });
    match rule {
        PipeRule::PowerMove => {
            h.reset();
            h.power(pd::P1); // P2 -> P1 is not a legal move
        }
        PipeRule::PowerWait => {
            h.reset();
            h.m.power_down = pd::P0;
            h.run(2);
            h.m.power_down = pd::P3; // before PhyStatus of the P2 -> P0 change
            h.run(60);
        }
        PipeRule::IdleOnMove => {
            h.reset();
            h.power(pd::P0);
            h.m.tx_elec_idle = false;
            h.run(3);
            h.m.power_down = pd::P1; // leaving P0 while transmitting
            h.run(40);
        }
        PipeRule::NoDataLowPower => {
            h.reset();
            h.m.tx_elec_idle = false; // in P2
            h.run(5);
        }
        PipeRule::DetectHandshake => {
            h.reset();
            h.m.tx_detect_rx = true;
            h.run(3);
            h.m.tx_detect_rx = false; // dropped before PhyStatus
            h.run(40);
        }
        PipeRule::ResetState => {
            h.m = MacSigs { power_down: pd::P0, ..Default::default() };
            h.run(4);
        }
        PipeRule::LfpsLatency => {
            h.reset();
            h.power(pd::P0);
            h.line_in = LineItem::Lfps;
            h.run(300);
        }
        PipeRule::DetectResult => {
            h.reset();
            h.far = false;
            h.m.tx_detect_rx = true;
            h.run(60);
        }
        PipeRule::BlockStart => {
            h.reset();
            h.power(pd::P0);
            h.m.rate = 1;
            h.wait_status();
            h.m.tx_elec_idle = false;
            // TxStartBlock again after five bytes of a 16-byte block
            for i in 0..12u8 {
                h.m.tx_data = i;
                h.m.tx_start_block = i == 0 || i == 5;
                h.m.tx_sync_header = 0b0011;
                h.step();
            }
        }
        PipeRule::RateChange => {
            h.reset();
            h.power(pd::P0);
            h.power(pd::P1);
            h.m.rate = 1; // in P1: USB allows P0 and P2 only (PIPE 8.4.2)
            h.run(40);
        }
        PipeRule::Polarity => {
            // a swapped pair, RxPolarity never asserted: 100 inverted symbols are delivered (Gen 1, 8b/10b)
            h.reset();
            h.power(pd::P0);
            h.phy.pair_swapped = true;
            h.line_in = LineItem::Code(encode(COM, true, Rd::Minus).unwrap().0);
            h.step();
            for i in 0..120u32 {
                let (g, _) = encode((i * 7) as u8, false, Rd::Minus).unwrap();
                h.line_in = LineItem::Code(g);
                h.step();
            }
        }
        PipeRule::HeaderError => bh_run(0b0011, false, &mut h),
        PipeRule::RxBlock => {
            h.reset();
            h.power(pd::P0);
            h.m.rate = 1;
            h.wait_status();
            for i in 0..20u8 {
                h.line_in = LineItem::Sym2(Sym { d: i, k: false });
                h.step();
            }
        }
    }
    h.chk.rule_set()
}

#[test]
fn every_pipe_rule_has_a_negative_that_reports_exactly_its_own_id() {
    for r in PipeRule::ALL {
        assert_eq!(neg(*r), vec![r.id()], "{r:?}");
    }
}

#[test]
fn catalogue_matches_the_pipe_rule_enum() {
    let mut s = String::from("<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->\n# PIPE USB-mode rule catalogue\n\nGenerated from `usb3_pipe::PipeRule` by `crates/usb3-pipe/tests/phy.rs` (`USB3_WRITE_CATALOGUE=1`). `PIPE n` = PIPE Revision 7.1 section / table. Every row has a negative test in the same file.\n\n| ID | Name | Source | Rule |\n|----|------|--------|------|\n");
    for r in PipeRule::ALL {
        s.push_str(&format!("| {} | {:?} | {} | {} |\n", r.id(), r, r.cite(), r.text()));
    }
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/ref/usb3/pipe_rules.md");
    if std::env::var_os("USB3_WRITE_CATALOGUE").is_some() {
        std::fs::write(path, &s).unwrap();
    }
    assert_eq!(std::fs::read_to_string(path).expect("docs/ref/usb3/pipe_rules.md (USB3_WRITE_CATALOGUE=1)"), s);
}

/// Two PHYs at 10 GT/s back to back (the line carries one block symbol per PCLK): MAC 1 sends a Gen 2 stream (SYNC, TSEQ, TS1, SDS, idle data blocks, a SKP ordered set), MAC 2 receives it
/// with RxStartBlock / RxSyncHeader at every block boundary; both PIPE checkers stay silent.
#[test]
fn block_mode_round_trip_at_10gt() {
    let mut a = Phy::new(PhyTiming::default());
    let mut b = Phy::new(PhyTiming::default());
    let (mut ca, mut cb) = (PipeChecker::default(), PipeChecker::default());
    let mut ma = MacSigs::default();
    let mut mb = MacSigs { rx_termination: true, ..MacSigs::default() };
    ma.rx_termination = true;
    let (mut la, mut lb) = (LineItem::Idle, LineItem::Idle);
    // a hand-built 128b/132b stream (USB 3.2 6.3.2): a SYNC control block, a few more control blocks, data blocks, a SKP ordered set (SKP x 20, SKPEND, three more bytes), data blocks
    let mut tx: std::collections::VecDeque<Sym> = std::collections::VecDeque::new();
    for i in 0..16 {
        tx.push_back(Sym { d: if i % 2 == 0 { 0x00 } else { 0xff }, k: true });
    }
    for b in 0..3u8 {
        for i in 0..16u8 {
            tx.push_back(Sym { d: 0x40 + b * 16 + i, k: true });
        }
    }
    for b in 0..40u8 {
        for i in 0..16u8 {
            tx.push_back(Sym { d: b.wrapping_mul(16).wrapping_add(i) ^ 0x5a, k: false });
        }
    }
    tx.extend(std::iter::repeat_n(Sym { d: 0xcc, k: true }, 20));
    tx.extend([0x33u8, 0x12, 0x34, 0x56].map(|d| Sym { d, k: true }));
    for b in 0..20u8 {
        for i in 0..16u8 {
            tx.push_back(Sym { d: b.wrapping_mul(7).wrapping_add(i), k: false });
        }
    }
    let mut sent: Vec<(u8, bool)> = Vec::new();
    let mut starts_sent = 0usize;
    let mut got: Vec<(u8, bool, bool, u8)> = Vec::new();
    let step = |ma: &MacSigs, mb: &MacSigs, a: &mut Phy, b: &mut Phy, ca: &mut PipeChecker, cb: &mut PipeChecker, la: &mut LineItem, lb: &mut LineItem| -> (PhySigs, PhySigs) {
        let (pa, oa) = a.tick(ma, *lb, true);
        let (pb, ob) = b.tick(mb, *la, true);
        ca.cycle(ma, &pa, *lb, oa, true);
        cb.cycle(mb, &pb, *la, ob, true);
        *la = oa;
        *lb = ob;
        (pa, pb)
    };
    let mut cyc = 0;
    let mut reset_done = false;
    let (mut power_done, mut rate_done) = (false, false);
    let mut blk_pos = 0usize;
    let mut skp = false;
    let mut skp_end: Option<usize> = None;
    let mut out_of_data = false;
    while cyc < 3000 && !(out_of_data && cyc > 0 && got.len() >= sent.len() && !sent.is_empty()) {
        cyc += 1;
        if cyc == 5 {
            ma.reset_n = true;
            mb.reset_n = true;
        }
        let (pa, pb) = step(&ma, &mb, &mut a, &mut b, &mut ca, &mut cb, &mut la, &mut lb);
        if cyc > 6 && !reset_done && !pa.phy_status && !pb.phy_status {
            reset_done = true;
            ma.power_down = pd::P0;
            mb.power_down = pd::P0;
        } else if reset_done && !power_done && a.power_state() == pd::P0 && b.power_state() == pd::P0 {
            power_done = true;
            ma.rate = 1;
            mb.rate = 1;
        } else if power_done && !rate_done && a.rate() == 1 && b.rate() == 1 && !pa.phy_status && !pb.phy_status {
            rate_done = true;
        }
        if pb.rx_valid {
            got.push((pb.rx_data, pb.rx_data_valid, pb.rx_start_block, pb.rx_sync_header));
        }
        if rate_done && !out_of_data {
            match tx.pop_front() {
                Some(s) => {
                    ma.tx_elec_idle = false;
                    ma.tx_data = s.d;
                    ma.tx_data_valid = true;
                    let start = blk_pos == 0;
                    ma.tx_start_block = start;
                    ma.tx_sync_header = if s.k { 0b1100 } else { 0b0011 };
                    if start {
                        skp = s.k && s.d == 0xcc;
                        skp_end = None;
                        starts_sent += 1;
                    }
                    blk_pos += 1;
                    let done = if skp {
                        if skp_end.is_none() && s.d == 0x33 {
                            skp_end = Some(blk_pos + 3);
                        }
                        skp_end.is_some_and(|e| blk_pos >= e)
                    } else {
                        blk_pos == 16
                    };
                    if done {
                        blk_pos = 0;
                    }
                    sent.push((s.d, s.k));
                }
                None => {
                    out_of_data = true;
                    ma.tx_elec_idle = true;
                }
            }
        }
    }
    assert!(rate_done && out_of_data, "rate change / stream did not complete");
    assert_eq!(got.len(), sent.len());
    for (i, (g, s)) in got.iter().zip(&sent).enumerate() {
        assert_eq!((g.0, g.1), (s.0, true), "byte {i}");
    }
    assert_eq!(got.iter().filter(|g| g.2).count(), starts_sent, "one RxStartBlock per block");
    for g in got.iter().filter(|g| g.2) {
        assert!(g.3 == 0b0011 || g.3 == 0b1100);
    }
    assert!(got.iter().any(|g| g.2 && g.3 == 0b1100) && got.iter().any(|g| g.2 && g.3 == 0b0011));
    assert!(ca.v.is_empty() && cb.v.is_empty(), "{:?} {:?}", ca.v.iter().map(|v| (v.rule.id(), v.msg.clone())).collect::<Vec<_>>(), cb.v.iter().map(|v| (v.rule.id(), v.msg.clone())).collect::<Vec<_>>());
}

/// The PHY model with TxOnesZeros set sends alternating runs of ten ones and ten zeros groups and ignores TxData (PIPE 7.1.12).
#[test]
fn the_phy_sends_runs_of_ones_and_zeros_when_tx_ones_zeros_is_set() {
    let mut phy = Phy::new(Default::default());
    let m = MacSigs { reset_n: true, power_down: pd::P0, tx_elec_idle: false, rx_termination: true, tx_ones_zeros: true, tx_data: 0x4a, ..Default::default() };
    let mut line = Vec::new();
    for _ in 0..200 {
        let (_, l) = phy.tick(&m, LineItem::Idle, true);
        line.push(l);
    }
    let ones_zeros: Vec<LineItem> = line.into_iter().filter(|l| matches!(l, LineItem::Code(_))).collect();
    assert!(ones_zeros.len() >= 60, "{}", ones_zeros.len());
    let mut runs: Vec<(u16, usize)> = Vec::new();
    for l in ones_zeros {
        let LineItem::Code(g) = l else { unreachable!() };
        match runs.last_mut() {
            Some((x, n)) if *x == g => *n += 1,
            _ => runs.push((g, 1)),
        }
    }
    assert!(runs.len() >= 4);
    for (g, n) in &runs[1..runs.len() - 1] {
        assert!(*g == usb3_pipe::comp::GROUP_ONES || *g == usb3_pipe::comp::GROUP_ZEROS, "{g:x}");
        assert_eq!(*n, usb3_pipe::comp::ONES_RUN);
    }
    assert_ne!(runs[1].0, runs[2].0);
}

/// A Ping.LFPS reaches the MAC while the transmitter sends symbols in P0 (Compliance Mode): RxElecIdle drops for the burst.
#[test]
fn an_lfps_burst_is_reflected_while_the_transmitter_sends_in_p0() {
    let mut phy = Phy::new(Default::default());
    let m = MacSigs { reset_n: true, power_down: pd::P0, tx_elec_idle: false, rx_termination: true, tx_data: 0x4a, ..Default::default() };
    let mut low = 0;
    for i in 0..400 {
        let li = if (100..160).contains(&i) { LineItem::Lfps } else { LineItem::Idle };
        let (o, _) = phy.tick(&m, li, true);
        if !o.rx_elec_idle && !o.rx_valid {
            low += 1;
        }
    }
    assert!((40..=80).contains(&low), "{low}");
}

/// Gen 2: a swapped pair delivers the complement of every block (header bits included) until RxPolarity is asserted; with it the stream is intact and the checker stays silent.
#[test]
fn gen2_polarity_inversion_is_undone_by_rx_polarity() {
    for corrected in [false, true] {
        let mut h = H::new(PhyFault::None);
        h.reset();
        h.power(pd::P0);
        h.m.rate = 1;
        h.wait_status();
        h.phy.pair_swapped = true;
        h.m.rx_polarity = corrected;
        let mut got = Vec::new();
        for blk in 0..6u8 {
            for i in 0..16u8 {
                // control blocks (k) and data blocks alternate; the SYNC-like pattern 00h / FFh
                h.line_in = LineItem::Sym2(Sym { d: if i % 2 == 0 { 0x00 } else { 0xff }, k: blk % 2 == 0 });
                h.step();
                if h.out.rx_valid {
                    got.push((h.out.rx_start_block, h.out.rx_sync_header, h.out.rx_data));
                }
            }
        }
        let starts: Vec<_> = got.iter().filter(|g| g.0).collect();
        assert!(!starts.is_empty());
        let (hdr_ctl, hdr_data) = if corrected { (0b1100, 0b0011) } else { (0b0011, 0b1100) };
        assert!(starts.iter().any(|g| g.1 == hdr_ctl && g.2 == if corrected { 0x00 } else { 0xff }), "{starts:?}");
        assert!(starts.iter().any(|g| g.1 == hdr_data), "{starts:?}");
        assert_eq!(h.chk.rule_set().is_empty(), corrected, "{:?}", h.chk.rule_set());
    }
}
