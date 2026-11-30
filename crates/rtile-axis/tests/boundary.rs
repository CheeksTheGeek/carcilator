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

/// RT-MP-01: the negotiated width of a port of `lanes` lanes cannot exceed them (0 = not reported).
#[test]
fn negotiated_width_against_the_port_lanes() {
    for lanes in [0u8, 4, 8, 16] {
        for w in 0..=20u8 {
            let (mut s, mut cfg) = baseline();
            cfg.lanes = lanes;
            for x in s[100..].iter_mut() {
                x.cfg.neg_width = w;
            }
            assert_eq!(fired(&run(&s, cfg), "RT-MP-01"), lanes != 0 && w != 0 && w > lanes, "x{w} on {lanes} lanes");
        }
    }
}

/// 10-bit tags: T9 / T8 are DW0 bits 23 / 19 and need the Device Control 2 enable; a tag in flight may not be reused, nor may its low 8 bits be shared with a tag of
/// the other kind (8-bit against 10-bit).
#[test]
fn tag_bits_enable_and_reuse() {
    let rd = |tag: u8, t9: bool, t8: bool| {
        let mut t = mrd(0x1000, 4, tag);
        if t9 {
            t.hdr[0] |= 1 << 23;
        }
        if t8 {
            t.hdr[0] |= 1 << 19;
        }
        t
    };
    for (t9, t8, en, bad) in [(false, false, false, false), (true, false, false, true), (false, true, false, true), (true, true, false, true), (true, false, true, false), (false, true, true, false), (true, true, true, false)] {
        let (mut s, cfg) = baseline();
        for x in s.iter_mut() {
            x.cfg.ten_bit_tag_en = en;
        }
        place_tx(&mut s, 150, &rd(0x40, t9, t8));
        assert_eq!(fired(&run(&s, cfg), "RT-ID-04"), bad, "T9 {t9} T8 {t8} enabled {en}");
    }
    let two = |a: (u8, bool, bool), b: (u8, bool, bool)| {
        let (mut s, cfg) = baseline();
        for x in s.iter_mut() {
            x.cfg.ten_bit_tag_en = true;
        }
        place_tx(&mut s, 150, &rd(a.0, a.1, a.2));
        place_tx(&mut s, 160, &rd(b.0, b.1, b.2));
        let c = run(&s, cfg);
        let me = |m: &str| c.violations().iter().any(|v| v.rule == "RT-ID-02" && v.msg.contains(m));
        (me("reused while"), me("shares its low 8 bits"))
    };
    // the same tag twice
    assert_eq!(two((0x40, false, false), (0x40, false, false)), (true, false));
    assert_eq!(two((0x40, true, false), (0x40, true, false)), (true, false));
    // 8-bit and 10-bit tags with the same low byte
    assert_eq!(two((0x40, false, false), (0x40, true, false)), (false, true));
    assert_eq!(two((0x40, false, true), (0x40, false, false)), (false, true));
    // two 10-bit tags with the same low byte are distinct
    assert_eq!(two((0x40, true, false), (0x40, false, true)), (false, false));
    assert_eq!(two((0x40, true, false), (0x41, true, false)), (false, false));
}
