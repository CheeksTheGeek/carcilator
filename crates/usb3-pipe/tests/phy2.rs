// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The two-lane PHY (`Phy2`, Gen 1x2; PIPE 7.1 Table 10-1): two PHY slices with their own power state, status and data, lane 1 following the shared Rate / Reset# / TxDataValid
//! pins of lane 0, LFPS on lane 0 only when only lane 0 asks for it, and each lane's PIPE checker silent on a correct MAC.

use usb3::checker::LineItem;
use usb3::code::*;
use usb3_pipe::checker::PipeChecker;
use usb3_pipe::phy::*;
use usb3_pipe::pipe::*;

struct H {
    phy: Phy2,
    chk: [PipeChecker; 2],
    m: [MacSigs; 2],
    line_in: LineItem,
    out: [PhySigs; 2],
    line_out: LineItem,
}

impl H {
    fn new() -> H {
        H { phy: Phy2::new(PhyTiming::default()), chk: [PipeChecker::default(), PipeChecker::default()], m: [MacSigs::default(); 2], line_in: LineItem::Idle, out: [PhySigs::default(); 2], line_out: LineItem::Idle }
    }
    fn step(&mut self) {
        let (p, lo) = self.phy.tick(&self.m, self.line_in, true);
        let li = split_lanes(self.line_in);
        let lo2 = split_lanes(lo);
        for l in 0..2 {
            self.chk[l].cycle(&self.m[l], &p[l], li[l], lo2[l], true);
        }
        self.out = p;
        self.line_out = lo;
    }
    fn run(&mut self, n: u32) {
        for _ in 0..n {
            self.step();
        }
    }
    fn both(&mut self, f: impl Fn(&mut MacSigs)) {
        for l in 0..2 {
            f(&mut self.m[l]);
        }
    }
    /// Reset, then both lanes to P0 (through P2 as a MAC does after Rx.Detect).
    fn bring_up(&mut self) {
        self.run(5);
        self.both(|m| m.reset_n = true);
        self.run(30);
        self.both(|m| m.power_down = pd::P0);
        self.run(40);
    }
}

#[test]
fn the_lanes_have_their_own_power_state_and_status() {
    let mut h = H::new();
    h.run(5);
    h.both(|m| m.reset_n = true);
    h.run(30);
    // lane 0 goes to P0 while lane 1 stays in P2 (the Configuration Lane is up first)
    h.m[0].power_down = pd::P0;
    let mut pulses = [0u32; 2];
    for _ in 0..60 {
        h.step();
        for (l, p) in pulses.iter_mut().enumerate() {
            *p += u32::from(h.out[l].phy_status);
        }
    }
    assert_eq!(pulses[0], 1, "one PhyStatus pulse on lane 0");
    assert_eq!(pulses[1], 0, "none on lane 1");
    assert_eq!(h.phy.lane[0].power_state(), pd::P0);
    assert_eq!(h.phy.lane[1].power_state(), pd::P2);
    h.m[1].power_down = pd::P0;
    h.run(40);
    assert_eq!(h.phy.lane[1].power_state(), pd::P0);
    for l in 0..2 {
        assert!(h.chk[l].v.is_empty(), "lane {l}: {:?}", h.chk[l].v.iter().map(|v| v.rule.id()).collect::<Vec<_>>());
    }
}

#[test]
fn lfps_goes_out_on_the_lane_that_asks_for_it() {
    let mut h = H::new();
    h.bring_up();
    h.m[0].tx_elec_idle = true;
    h.m[0].tx_detect_rx = true;
    h.run(10);
    assert_eq!(h.line_out, LineItem::Lfps, "LFPS on lane 0 only");
    h.m[1].tx_elec_idle = true;
    h.m[1].tx_detect_rx = true;
    h.run(10);
    assert_eq!(h.line_out, LineItem::LfpsBoth, "both lanes");
    h.m[0].tx_detect_rx = false;
    h.run(10);
    assert_eq!(h.line_out, LineItem::Lfps1, "lane 1 only");
}

#[test]
fn two_lanes_of_symbols_cross_the_line_and_come_out_per_lane() {
    let mut h = H::new();
    h.bring_up();
    h.both(|m| m.tx_elec_idle = false);
    // lane 0 sends COM then D0.0, lane 1 COM then D1.0; 8b/10b per lane, symbol lock per lane on its COM
    let seq = [(0xbcu8, true, 0xbcu8, true), (0, false, 1, false), (0, false, 1, false), (5, false, 6, false)];
    let mut got: Vec<[(u8, bool); 2]> = Vec::new();
    for round in 0..40 {
        let s = seq[round.min(3)];
        h.m[0].tx_data = s.0;
        h.m[0].tx_data_k = s.1;
        h.m[1].tx_data = s.2;
        h.m[1].tx_data_k = s.3;
        h.step();
        h.line_in = h.line_out; // loop the line back into the receivers
        if h.out[0].rx_valid && h.out[1].rx_valid {
            got.push([(h.out[0].rx_data, h.out[0].rx_data_k), (h.out[1].rx_data, h.out[1].rx_data_k)]);
        }
    }
    assert!(got.iter().any(|g| g[0] == (0xbc, true) && g[1] == (0xbc, true)), "COM on both lanes");
    assert!(got.iter().any(|g| g[0] == (5, false) && g[1] == (6, false)), "data of each lane stays on its lane: {got:?}");
    let (c, _) = encode(0xbc, true, Rd::Minus).unwrap();
    assert!(matches!(h.line_out, LineItem::Code2([a, b]) if a != 0 && b != 0 && c != 0), "{:?}", h.line_out);
}
