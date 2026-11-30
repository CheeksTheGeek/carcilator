// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Limit pairs for the R-tile Avalon-ST checker: the Root Port bus and Memory Base / Limit window rules, each constant pinned from both sides. Written after a
//! mutation run (tools/mutate, docs/ref/pcie-tl/mutation-report.md) showed that `rules_gate.rs` (one negative per rule) left every constant of a rule free.

mod common;
use common::*;
use rtile_axis::Tlp;

/// A Type 0 configuration request is for the Secondary Bus Number; a memory request lies in the Memory Base / Limit window (1 MB granularity, the low four bits
/// of the registers are not address bits).
#[test]
fn root_port_bus_and_memory_window() {
    let bus = |sec: u8, req: u32| {
        let (mut s, mut cfg) = baseline();
        cfg.rp = true;
        for x in s.iter_mut() {
            x.rp_sec_bus = sec;
        }
        let t = Tlp { hdr: vec![0b00100 << 24 | 1, 0x0000_000f, req << 24], ..Default::default() };
        place_tx(&mut s, 100, &t);
        fired(&run(&s, cfg), "RT-RP-02")
    };
    assert!(!bus(1, 1) && bus(1, 0) && bus(1, 2) && !bus(0, 0) && bus(0, 1) && !bus(255, 255) && bus(255, 254));
    let mem = |base: u16, limit: u16, addr: u64| {
        let (mut s, mut cfg) = baseline();
        cfg.rp = true;
        for x in s.iter_mut() {
            x.rp_mem_base = base;
            x.rp_mem_limit = limit;
        }
        place_tx(&mut s, 100, &mwr(addr, 1));
        let c = run(&s, cfg);
        let me = format!("a memory request for {addr:#x} ");
        c.violations().iter().any(|v| v.rule == "RT-RP-03" && v.msg.starts_with(&me))
    };
    // window 0x8000_0000 ..= 0x800f_ffff
    assert!(mem(0x8000, 0x8000, 0x7fff_fffc) && !mem(0x8000, 0x8000, 0x8000_0000) && !mem(0x8000, 0x8000, 0x800f_fffc) && mem(0x8000, 0x8000, 0x8010_0000));
    // the low four bits of the registers are flags, not address bits
    assert!(!mem(0x800f, 0x800f, 0x8000_0000) && !mem(0x800f, 0x800f, 0x800f_fffc) && mem(0x800f, 0x800f, 0x8010_0000));
    // a wider window
    assert!(!mem(0x1230, 0x1250, 0x1230_0000) && !mem(0x1230, 0x1250, 0x125f_fffc) && mem(0x1230, 0x1250, 0x1260_0000) && mem(0x1230, 0x1250, 0x122f_fffc));
    // the top of the 4 GB space (32-bit registers) and an address above 4 GB
    assert!(!mem(0xfff0, 0xfff0, 0xffff_fffc) && mem(0xfff0, 0xfff0, 0x1_0000_0000));
}
