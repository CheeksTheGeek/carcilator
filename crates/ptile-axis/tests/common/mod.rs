// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Test helpers: TLP builders and a clean baseline scenario every negative test mutates.
#![allow(dead_code)]

use ptile_axis::check::{CheckCfg, Checker, Sample};
use ptile_axis::{Cycle, Mode, Packer, Tlp};

pub fn dw0(fmt: u8, ty: u8, len: usize) -> u32 {
    (u32::from(fmt) << 29) | (u32::from(ty) << 24) | (len as u32 & 0x3ff)
}

/// First/Last DW BE of an n-DW request: 1111 / 0000 for one DW, 1111 / 1111 for more (PCIe Base 2.2.5.1).
fn be_of(n: usize) -> u32 {
    if n == 1 { 0x0f } else { 0xff }
}

fn id_field(func: u32) -> u32 {
    func << 16
}

/// Memory write to `addr` with `n` DWs of data (3-DW header below 4 GB), requester field = function 0.
pub fn mwr(addr: u64, n: usize) -> Tlp {
    let data: Vec<u32> = (0..n as u32).map(|i| 0x1000_0000 + i).collect();
    if addr >> 32 != 0 {
        Tlp { hdr: vec![dw0(3, 0, n), id_field(0) | be_of(n), (addr >> 32) as u32, addr as u32 & !3], data, ..Default::default() }
    } else {
        Tlp { hdr: vec![dw0(2, 0, n), id_field(0) | be_of(n), addr as u32 & !3], data, ..Default::default() }
    }
}

pub fn mrd(addr: u64, n: usize, tag: u8) -> Tlp {
    Tlp { hdr: vec![dw0(0, 0, n), id_field(0) | u32::from(tag) << 8 | be_of(n), addr as u32 & !3], ..Default::default() }
}

/// Completion with data for `tag`, `n` DWs, byte count `4n`.
pub fn cpld(tag: u8, n: usize) -> Tlp {
    Tlp {
        hdr: vec![dw0(2, 0b01010, n), (4 * n as u32) & 0xfff, u32::from(tag) << 8],
        data: (0..n as u32).map(|i| 0x2000_0000 + i).collect(),
        ..Default::default()
    }
}

pub fn cfg0_rd() -> Tlp {
    Tlp { hdr: vec![dw0(0, 0b00100, 1), 0xf, 0], ..Default::default() }
}

/// Write the cycles of `tlps` (packed back to back) into `s` from index `at`.
pub fn place(s: &mut [Sample], at: usize, rx: bool, tlps: &[Tlp], mode: Mode) {
    let mut p = Packer::new(mode);
    for t in tlps {
        p.push(t);
    }
    let mut i = at;
    while !p.is_empty() {
        let c = p.pop(mode.segs());
        if rx {
            s[i].rx = c;
        } else {
            s[i].tx = c;
        }
        i += 1;
    }
}

/// tl_cfg values of the baseline: (function 0, address) -> ctl. MPS 256 B, MRRS 512 B, Gen4, x16, MSI disabled with address 0xFEE00000.
pub fn tl_value(add: u8) -> u16 {
    match add {
        0x00 => 0x0011 | 1 << 15 | 1 << 7,
        0x05 => 0x8000,
        0x07 => 0xFEE0,
        0x0d => 0x0001,
        0x1c => 0x0010,
        _ => 0,
    }
}

/// A clean 400-cycle scenario: link up, TDM credit stream, tl_cfg sweep, a few TX and RX TLPs.
pub fn baseline(mode: Mode) -> (Vec<Sample>, CheckCfg) {
    let mut s: Vec<Sample> = (0..400).map(|_| Sample::idle(mode)).collect();
    let limits = [0x80u16, 0x80, 0xfff, 0x400, 0x100, 0xffff];
    let idx = [0b000u8, 0b001, 0b010, 0b100, 0b101, 0b110];
    for (i, x) in s.iter_mut().enumerate() {
        x.cdts_idx = idx[i % 6];
        x.cdts_limit = limits[i % 6];
        x.tl_add = (i % 0x1e) as u8;
        x.tl_ctl = tl_value(x.tl_add);
        x.rx_buf_idx = 0;
        x.rx_buf_limit = 16;
    }
    let mut cfg = CheckCfg::new(mode);
    cfg.bars = 0x01;
    // TX: a read, a one-DW write, a 16-DW write; RX: its completion, then two short TLPs sharing a cycle (x16: seg0 + seg1)
    place(&mut s, 20, false, &[mrd(0x1000, 16, 5)], mode);
    place(&mut s, 30, false, &[mwr(0x2000, 1)], mode);
    place(&mut s, 40, false, &[mwr(0x3000, 16)], mode);
    let mut r = cpld(5, 16);
    r.bar = 0;
    let mut w1 = mwr(0xA000, 3);
    w1.bar = 0;
    let mut w2 = mwr(0xB000, 4);
    w2.bar = 0;
    place(&mut s, 80, true, &[r, w1, w2], mode);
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

pub fn idle(mode: Mode) -> Cycle {
    Cycle::idle(mode)
}
