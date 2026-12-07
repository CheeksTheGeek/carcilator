// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Test helpers: TLP builders and a clean baseline scenario every negative test mutates.
#![allow(dead_code)]

use gts_axis::check::{Axi, CheckCfg, Checker, Sample};
use gts_axis::{pack, Beat, Side, Tlp};

/// Bytes per beat of the baseline (PCIe 4.0 x8: 512 bit).
pub const A: usize = 64;

pub fn dw0(fmt: u8, ty: u8, len: usize) -> u32 {
    (u32::from(fmt) << 29) | (u32::from(ty) << 24) | (len as u32 & 0x3ff)
}

fn be_of(n: usize) -> u32 {
    if n == 1 { 0x0f } else { 0xff }
}

pub fn mwr(addr: u64, n: usize) -> Tlp {
    let data: Vec<u32> = (0..n as u32).map(|i| 0x1000_0000 + i).collect();
    Tlp { hdr: vec![dw0(2, 0, n), be_of(n), addr as u32 & !3], data, ..Default::default() }
}

pub fn mrd(addr: u64, n: usize, tag: u8) -> Tlp {
    Tlp { hdr: vec![dw0(0, 0, n), u32::from(tag) << 8 | be_of(n), addr as u32 & !3], ..Default::default() }
}

pub fn cpld(tag: u8, n: usize) -> Tlp {
    Tlp { hdr: vec![dw0(2, 0b01010, n), (4 * n as u32) & 0xfff, u32::from(tag) << 8], data: (0..n as u32).map(|i| 0x2000_0000 + i).collect(), ..Default::default() }
}

pub fn idle_axi() -> Axi {
    Axi { valid: false, ready: true, beat: Beat { tdata: vec![0; A], tkeep: 0, tlast: false } }
}

pub fn idle() -> Sample {
    Sample {
        rx: idle_axi(),
        tx: idle_axi(),
        link_up: true,
        dl_up: true,
        ltssm: 0x11,
        reset_status_n: true,
        perst_n: true,
        cold_rst_n: true,
        cold_ack_n: true,
        warm_rst_n: true,
        warm_ack_n: true,
        syspll_locked: true,
        mps: Some(256),
        mrrs: Some(512),
        ..Default::default()
    }
}

/// The beats of `t` into `s` from index `at`; `side` is the header's function / BAR information.
pub fn place(s: &mut [Sample], at: usize, rx: bool, t: &Tlp, side: &Side) {
    for (i, b) in pack(t, side, A).into_iter().enumerate() {
        let ch = Axi { valid: true, ready: true, beat: b };
        if rx {
            s[at + i].rx = ch;
        } else {
            s[at + i].tx = ch;
        }
    }
}

pub fn bar0() -> Side {
    Side { bar: 0, ..Default::default() }
}

/// A clean 400-cycle scenario: link up, the six initial credit limits, a TX read answered by an RX completion, TX and RX writes, a CSR read inside the register map.
pub fn baseline() -> (Vec<Sample>, CheckCfg) {
    let mut s: Vec<Sample> = (0..400).map(|_| idle()).collect();
    // credit updates (type << 16 | limit): PH NPH CPLH PD NPD CPLD
    for (i, (ty, lim)) in [(0u32, 0x100u32), (1, 0x100), (2, 0x100), (4, 0x400), (5, 0x400), (6, 0x400)].into_iter().enumerate() {
        s[2 + i].crdt_valid = true;
        s[2 + i].crdt_data = ty << 16 | lim;
    }
    let mut cfg = CheckCfg::new(A);
    cfg.bars = 0b1;
    place(&mut s, 20, false, &mrd(0x1000, 16, 5), &Side::default());
    place(&mut s, 30, false, &mwr(0x2000, 1), &Side::default());
    place(&mut s, 40, false, &mwr(0x3000, 40), &Side::default());
    place(&mut s, 80, true, &cpld(5, 16), &bar0());
    place(&mut s, 90, true, &mwr(0xA000, 3), &bar0());
    place(&mut s, 100, true, &mwr(0xB000, 30), &bar0());
    // a CSR read of PF0's Vendor ID / Device ID (0x8_0000): accepted at 150, answered at 152
    s[150].csr.arvalid = true;
    s[150].csr.arready = true;
    s[150].csr.araddr = 0x8_0000;
    s[152].csr.rvalid = true;
    s[152].csr.rready = true;
    s[152].csr.rdata = 0xe001_1172;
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
