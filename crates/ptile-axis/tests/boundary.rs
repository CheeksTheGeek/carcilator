// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Limit pairs for the P-tile Avalon-ST checker: the constants of the status, tag and Root Port window rules, each pinned from both sides. Written after a mutation
//! run (tools/mutate, docs/ref/pcie-tl/mutation-report.md) showed that `rules_gate.rs` (one negative per rule) left every constant of a rule free.

mod common;
use common::*;
use ptile_axis::Mode;
use ptile_axis::Tlp;

const M: Mode = Mode::X16;

/// PT-ST-01: link_up_o is high only in the LTSSM states L0 (0x11 region: 0x0d..=0x12) and the equalization / recovery states 0x20..=0x23.
#[test]
fn link_up_is_legal_in_exactly_the_documented_ltssm_states() {
    for st in 0..=255u8 {
        let (mut s, cfg) = baseline(M);
        for x in s[100..104].iter_mut() {
            x.link_up = true;
            x.dl_up = true;
            x.ltssm = st;
        }
        let bad = !matches!(st, 0x0d..=0x12 | 0x20..=0x23);
        assert_eq!(fired(&run(&s, cfg), "PT-ST-01"), bad, "ltssm {st:#04x}");
    }
}

fn mrd_tag10(t10: u16, tag_hi_split: bool) -> Tlp {
    let mut t = mrd(0x4000, 1, (t10 & 0xff) as u8);
    // T9 = DW0 bit 23, T8 = DW0 bit 19
    if t10 & 0x200 != 0 {
        t.hdr[0] |= 1 << 23;
    }
    if t10 & 0x100 != 0 {
        t.hdr[0] |= 1 << 19;
    }
    let _ = tag_hi_split;
    t
}

/// The tag space: 8-bit tags always, 10-bit tags only when p0_10bits_tag_req_en_o is high (port 0 only), and 0..767 at most.
#[test]
fn tag_ranges_per_port_and_enable() {
    let run_tag = |t10: u16, port: u8, en: bool| {
        let (mut s, mut cfg) = baseline(M);
        cfg.port = port;
        for x in s.iter_mut() {
            x.tag10_en = en;
        }
        place(&mut s, 100, false, &[mrd_tag10(t10, false)], M);
        let c = run(&s, cfg);
        (fired(&c, "PT-MP-01"), fired(&c, "PT-ID-06"), fired(&c, "PT-ID-02"))
    };
    assert_eq!(run_tag(255, 0, false), (false, false, false));
    assert_eq!(run_tag(256, 0, false), (false, true, false));
    assert_eq!(run_tag(767, 0, false), (false, true, false));
    assert_eq!(run_tag(768, 0, false), (false, true, true));
    assert_eq!(run_tag(256, 0, true), (false, false, false));
    assert_eq!(run_tag(767, 0, true), (false, false, false));
    assert_eq!(run_tag(768, 0, true), (false, false, true));
    assert_eq!(run_tag(1023, 0, true), (false, false, true));
    // ports 1..3 have no 10-bit tag requester
    assert_eq!(run_tag(255, 1, false), (false, false, false));
    assert_eq!(run_tag(256, 1, true), (true, false, false));
    assert_eq!(run_tag(256, 3, false), (true, false, false));
    assert_eq!(run_tag(768, 2, true), (true, false, true));
}

/// Root Port: a Type 0 configuration request is for the Secondary Bus Number; a memory request lies in the Memory Base / Limit window (1 MB granularity, the low
/// four bits of the registers are not address bits).
#[test]
fn root_port_bus_and_memory_window() {
    let bus = |sec: u8, req: u32| {
        let (mut s, mut cfg) = baseline(M);
        cfg.rp = true;
        for x in s.iter_mut() {
            x.rp_sec_bus = sec;
        }
        let t = Tlp { hdr: vec![0b00100 << 24 | 1, 0x0000_000f, req << 24], ..Default::default() };
        place(&mut s, 100, false, &[t], M);
        fired(&run(&s, cfg), "PT-RP-02")
    };
    assert!(!bus(1, 1) && bus(1, 0) && bus(1, 2) && !bus(0, 0) && bus(0, 1) && !bus(255, 255) && bus(255, 254));
    let mem = |base: u16, limit: u16, addr: u64| {
        let (mut s, mut cfg) = baseline(M);
        cfg.rp = true;
        for x in s.iter_mut() {
            x.rp_mem_base = base;
            x.rp_mem_limit = limit;
        }
        place(&mut s, 100, false, &[mwr(addr, 1)], M);
        let c = run(&s, cfg);
        let me = format!("a memory request for {addr:#x} ");
        c.violations().iter().any(|v| v.rule == "PT-RP-03" && v.msg.starts_with(&me))
    };
    assert!(mem(0x8000, 0x8000, 0x7fff_fffc) && !mem(0x8000, 0x8000, 0x8000_0000) && !mem(0x8000, 0x8000, 0x800f_fffc) && mem(0x8000, 0x8000, 0x8010_0000));
    // the low four bits of the registers are flags, not address bits
    assert!(!mem(0x800f, 0x800f, 0x8000_0000) && !mem(0x800f, 0x800f, 0x800f_fffc) && mem(0x800f, 0x800f, 0x8010_0000));
    // a wider window
    assert!(!mem(0x1230, 0x1250, 0x1230_0000) && !mem(0x1230, 0x1250, 0x125f_fffc) && mem(0x1230, 0x1250, 0x1260_0000) && mem(0x1230, 0x1250, 0x122f_fffc));
    // the top of the 4 GB space (32-bit registers) and an address above 4 GB
    assert!(!mem(0xfff0, 0xfff0, 0xffff_fffc) && mem(0xfff0, 0xfff0, 0x1_0000_0000));
}
