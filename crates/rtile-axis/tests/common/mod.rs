// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Test helpers: TLP builders and a clean baseline scenario every negative test mutates.
#![allow(dead_code)]

use rtile_axis::check::{CheckCfg, Checker, Sample};
use rtile_axis::{tlp_slots, Mode, RxPacker, Tlp};

pub const M: Mode = Mode::X16W;

pub fn dw0(fmt: u8, ty: u8, len: usize) -> u32 {
    (u32::from(fmt) << 29) | (u32::from(ty) << 24) | (len as u32 & 0x3ff)
}

/// First/Last DW BE of an n-DW request: 1111 / 0000 for one DW, 1111 / 1111 for more (PCIe Base 2.2.5.1).
fn be_of(n: usize) -> u32 {
    if n == 1 { 0x0f } else { 0xff }
}

pub fn mwr(addr: u64, n: usize) -> Tlp {
    let data: Vec<u32> = (0..n as u32).map(|i| 0x1000_0000 + i).collect();
    if addr >> 32 != 0 {
        Tlp { hdr: vec![dw0(3, 0, n), be_of(n), (addr >> 32) as u32, addr as u32 & !3], data, ..Default::default() }
    } else {
        Tlp { hdr: vec![dw0(2, 0, n), be_of(n), addr as u32 & !3], data, ..Default::default() }
    }
}

pub fn mrd(addr: u64, n: usize, tag: u8) -> Tlp {
    Tlp { hdr: vec![dw0(0, 0, n), u32::from(tag) << 8 | be_of(n), addr as u32 & !3], ..Default::default() }
}

pub fn cpld(tag: u8, n: usize) -> Tlp {
    Tlp {
        hdr: vec![dw0(2, 0b01010, n), (4 * n as u32) & 0xfff, u32::from(tag) << 8],
        data: (0..n as u32).map(|i| 0x2000_0000 + i).collect(),
        ..Default::default()
    }
}

/// TX: the TLP's slots one after the other in segments 0, 1, ... of the cycles from `at` (a TLP starts in segment 0). Returns the next free cycle.
pub fn place_tx(s: &mut [Sample], at: usize, t: &Tlp) -> usize {
    let n = M.segs();
    for (k, sl) in tlp_slots(t).into_iter().enumerate() {
        s[at + k / n].tx.0[k % n] = sl;
    }
    at + tlp_slots(t).len().div_ceil(n)
}

/// RX: TLPs packed back to back from `at`.
pub fn place_rx(s: &mut [Sample], at: usize, tlps: &[Tlp]) {
    let mut p = RxPacker::new(M);
    for t in tlps {
        p.push(t.clone());
    }
    let mut i = at;
    while !p.is_empty() {
        s[i].rx = p.pop(&mut |_| true);
        i += 1;
    }
}

/// A clean 400-cycle scenario: link up at 10; RX credit init 5..23 (the application grants 36 header and 180 data credits per counter),
/// TX credit init 10..29 (the IP reports 36 / 180); a TX read, a one-DW write and a 16-DW write; the read's completion on RX.
pub fn baseline() -> (Vec<Sample>, CheckCfg) {
    let mut s: Vec<Sample> = (0..400).map(|_| Sample::idle(M)).collect();
    for (i, x) in s.iter_mut().enumerate() {
        x.link_up = i >= 10;
        x.tx_ready = i >= 12;
        // RX: init_i 5..=22, updates 8..=19, ack_o one cycle behind init_i
        x.rx_init = [(5..23).contains(&i); 6];
        x.rx_ack = [(6..24).contains(&i); 6];
        if (8..20).contains(&i) {
            x.rx_update = [true; 6];
            x.rx_cnt = [3, 3, 3, 15, 15, 15];
        }
        // TX: init_o 10..=28, ack_i from 12, updates 14..=25
        x.tx_init = [(10..29).contains(&i); 6];
        x.tx_ack = [(12..29).contains(&i); 6];
        if (14..26).contains(&i) {
            x.tx_update = [true; 6];
            x.tx_cnt = [3, 3, 3, 15, 15, 15];
        }
    }
    let cfg = CheckCfg::new(M);
    place_tx(&mut s, 100, &mrd(0x1000, 16, 5));
    place_tx(&mut s, 110, &mwr(0x2000, 1));
    place_tx(&mut s, 120, &mwr(0x3000, 16));
    place_rx(&mut s, 200, &[cpld(5, 16)]);
    (s, cfg)
}

pub fn run(s: &[Sample], cfg: CheckCfg) -> Checker {
    let mut c = Checker::new(cfg);
    for x in s {
        c.edge(x);
    }
    c.finish();
    c
}

pub fn fired(c: &Checker, rule: &str) -> bool {
    c.violations().iter().any(|v| v.rule == rule)
}
