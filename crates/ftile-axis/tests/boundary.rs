// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Limit pairs for the F-tile Avalon-ST checker: the constants of the status, tag and Root Port window rules, each pinned from both sides. Written after a mutation
//! run (tools/mutate, docs/ref/pcie-tl/mutation-report.md) showed that `rules_gate.rs` (one negative per rule) left every constant of a rule free.

mod common;
use common::*;
use ftile_axis::Mode;
use ftile_axis::Tlp;

const M: Mode = Mode::X16;

/// FT-ST-01: link_up_o is high only in the LTSSM states L0 (0x11 region: 0x0d..=0x12) and the equalization / recovery states 0x20..=0x23.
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
        assert_eq!(fired(&run(&s, cfg), "FT-ST-01"), bad, "ltssm {st:#04x}");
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
        (fired(&c, "FT-MP-01"), fired(&c, "FT-ID-06"), fired(&c, "FT-ID-02"))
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
        fired(&run(&s, cfg), "FT-RP-02")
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
        c.violations().iter().any(|v| v.rule == "FT-RP-03" && v.msg.starts_with(&me))
    };
    assert!(mem(0x8000, 0x8000, 0x7fff_fffc) && !mem(0x8000, 0x8000, 0x8000_0000) && !mem(0x8000, 0x8000, 0x800f_fffc) && mem(0x8000, 0x8000, 0x8010_0000));
    // the low four bits of the registers are flags, not address bits
    assert!(!mem(0x800f, 0x800f, 0x8000_0000) && !mem(0x800f, 0x800f, 0x800f_fffc) && mem(0x800f, 0x800f, 0x8010_0000));
    // a wider window
    assert!(!mem(0x1230, 0x1250, 0x1230_0000) && !mem(0x1230, 0x1250, 0x125f_fffc) && mem(0x1230, 0x1250, 0x1260_0000) && mem(0x1230, 0x1250, 0x122f_fffc));
    // the top of the 4 GB space (32-bit registers) and an address above 4 GB
    assert!(!mem(0xfff0, 0xfff0, 0xffff_fffc) && mem(0xfff0, 0xfff0, 0x1_0000_0000));
}

/// The tl_cfg values the checker validates: the link speed is one-hot Gen1..4, the negotiated width one of x1..x16 within the port's lanes, Max Payload / Max Read
/// Request encodings at most 101b.
#[test]
fn tl_cfg_value_encodings() {
    let one = |add: u8, ctl: u16, lanes: u8| {
        let (mut s, mut cfg) = baseline(M);
        cfg.lanes = lanes;
        s[100].tl_add = add;
        s[100].tl_ctl = ctl;
        let c = run(&s, cfg);
        let at = |rule: &str| c.violations().iter().any(|v| v.rule == rule && v.cycle == 101);
        (at("FT-CF-02"), at("FT-MP-02"))
    };
    for sp in 0..16u16 {
        assert_eq!(one(0x05, sp << 12, 0).0, !matches!(sp, 1 | 2 | 4 | 8), "link speed field {sp:#x}");
    }
    for w in 0..64u16 {
        assert_eq!(one(0x1c, w, 0).0, !matches!(w, 1 | 2 | 4 | 8 | 16), "negotiated width {w}");
        assert_eq!(one(0x1c, w, 8).1, w > 8, "width {w} on an x8 port");
        assert_eq!(one(0x1c, w, 4).1, w > 4, "width {w} on an x4 port");
    }
    for v in 0..64u16 {
        assert_eq!(one(0x00, v, 0).0, v & 7 > 5 || (v >> 3) & 7 > 5, "Max Payload / Max Read Request {v:#04x}");
    }
}

/// The configuration sweep visits (function, address) in order: the next address, the next function after address 0x1d, function 0 again with a single function.
#[test]
fn tl_cfg_sweep_order() {
    for nf in [1u8, 2, 3] {
        let prevs = [(0u8, 0u8), (0, 1), (0, 0x1c), (0, 0x1d), (nf - 1, 0x1d), (nf - 1, 5)];
        for prev in prevs {
            for f in 0..nf {
                for a in [0u8, 1, 2, 5, 0x1c, 0x1d, 0x1e, 0x1f] {
                    let next = (f, a);
                    let wrap = prev.1 + 1 == 0x1e;
                    let ok = next == prev || (next == (prev.0, (prev.1 + 1) % 0x1e) && !wrap) || (wrap && next == ((prev.0 + 1) % nf, 0)) || (wrap && nf == 1 && next == (0, 0));
                    let (mut s, mut cfg) = baseline(M);
                    cfg.funcs = nf;
                    s[100].tl_func = prev.0;
                    s[100].tl_add = prev.1;
                    s[101].tl_func = next.0;
                    s[101].tl_add = next.1;
                    let c = run(&s, cfg);
                    let text = format!("from function {} address {:#04x} to function {} address {:#04x}", prev.0, prev.1, next.0, next.1);
                    let bad = c.violations().iter().any(|v| v.rule == "FT-CF-01" && v.msg.contains(&text));
                    assert_eq!(bad, !ok, "{nf} function(s): {prev:?} -> {next:?}");
                }
            }
        }
    }
    // a function number beyond the enabled functions
    for (f, nf) in [(0u8, 1u8), (1, 1), (1, 2), (2, 2), (7, 8)] {
        let (mut s, mut cfg) = baseline(M);
        cfg.funcs = nf;
        s[100].tl_func = f;
        let c = run(&s, cfg);
        let bad = c.violations().iter().any(|v| v.rule == "FT-CF-01" && v.msg.starts_with(&format!("tl_cfg_func_o = {f} ")));
        assert_eq!(bad, f >= nf, "function {f} of {nf}");
    }
}

/// FT-FL-09 (Tbl 5-24): consecutive `flr_completed_vf_i` pulses 3 clocks apart are one clock too close, 4 clocks apart are the guide's minimum.
#[test]
fn vf_flr_completion_pulses_need_four_clocks() {
    for (gap, bad) in [(3usize, true), (4, false), (5, false)] {
        let (mut s, mut cfg) = baseline(M);
        cfg.sriov = true;
        cfg.vfs[0] = 4;
        for x in s.iter_mut() {
            x.vf_enabled[0] = 2;
        }
        for (at, vf) in [(98usize, 0u16), (100, 1)] {
            s[at].flr_rcvd_vf = true;
            s[at].flr_rcvd_vf_num = vf;
        }
        for (at, vf) in [(110usize, 0u16), (110 + gap, 1)] {
            s[at].flr_completed_vf = true;
            s[at].flr_completed_vf_num = vf;
        }
        assert_eq!(fired(&run(&s, cfg), "FT-FL-09"), bad, "pulses {gap} clocks apart");
    }
}

/// FT-FR-11: only bit 127 of the header bus (DW0 bit 31) is looked at, and only on the TX side.
#[test]
fn tx_header_bit_127() {
    for (bit, bad) in [(31u32, true), (30, false)] {
        let (mut s, cfg) = baseline(M);
        let mut t = mwr(0x4000, 1);
        t.hdr[0] ^= 1 << bit; // bit 30 is Fmt[1]: 3-DW header with data -> a write with 4 DW header would change the length; the baseline check below only looks at FT-FR-11
        place(&mut s, 100, false, &[t], M);
        assert_eq!(fired(&run(&s, cfg), "FT-FR-11"), bad, "DW0 bit {bit}");
    }
}

// ---- TLP Bypass (written after the mutation run: sites the negatives of rules_gate.rs leave free)

fn bp_arr(t: &Tlp) -> pcie4_axis::bypass::Arrival {
    pcie4_axis::bypass::Arrival { hdr: t.hdr.clone(), body: t.data.clone(), mism: pcie4_axis::bypass::Corr::None, en: 0x000f_ff01 }
}

/// An Upstream Bypass port whose baseline RX TLPs (cycle 80..) arrived from the link one cycle before they appear.
fn bp_up_baseline() -> (Vec<ftile_axis::check::Sample>, ftile_axis::check::CheckCfg) {
    let (mut s, mut cfg) = baseline(M);
    cfg.bp = true;
    cfg.rp = true;
    cfg.bp_role = Some(pcie4_axis::bypass::Role::Up);
    cfg.bp_windows = (60, 120);
    cfg.wb_limit = 50;
    for t in [cpld(5, 16), mwr(0xA000, 3), mwr(0xB000, 4)] {
        s[79].bp_arrivals.push(bp_arr(&t));
    }
    (s, cfg)
}

/// FT-BP-09 (Tbl 4-29, "Configuration TLP"): the Power State of PMCSR (0x44 [1:0]: D1, D2, D3hot) written back through the User Avalon-MM interface before the Completion of the
/// Configuration write that set it has been sent is a violation; D0, the bits above [1:0], another byte, and a write-back after the Completion are not.
#[test]
fn power_state_write_back_before_the_completion() {
    let cfg_wr = Tlp { hdr: vec![dw0(2, 0b00100, 1), 0x0200_0000 | 0x07 << 8 | 0x3, 1 << 24 | 0x44], data: vec![0x0000_0003], ..Default::default() };
    let cpl = Tlp { hdr: vec![dw0(0, 0b01010, 0), 4, 0x0200 << 16 | 0x07 << 8], ..Default::default() };
    // (address, data written back, the Completion was sent first, a violation expected)
    for (addr, d, completed, bad) in [(0x44u32, 1u32, false, true), (0x44, 2, false, true), (0x44, 3, false, true), (0x44, 0, false, false), (0x44, 4, false, false), (0x44, 8, false, false), (0x45, 3, false, false), (0x48, 3, false, false), (0x44, 3, true, false)] {
        let (mut s, cfg) = bp_up_baseline();
        s[250].bp_arrivals.push(bp_arr(&cfg_wr));
        place(&mut s, 252, true, std::slice::from_ref(&cfg_wr), M);
        if completed {
            place(&mut s, 270, false, std::slice::from_ref(&cpl), M);
        }
        s[300].rc_wr = Some((addr, d as u8));
        assert_eq!(fired(&run(&s, cfg), "FT-BP-09"), bad, "write-back {addr:#x} = {d:#x}, completion first {completed}");
    }
}

/// FT-FR-10: an undefined Fmt / Type on the TX interface is a violation in TLP Bypass mode too (the interface does not carry it), while on the RX interface of a Bypass port it is the
/// receive filter's business (FT-BP-02), not FT-FR-10's.
#[test]
fn undefined_type_in_bypass_mode() {
    let mut t = mwr(0x4000, 1);
    t.hdr[0] = dw0(0, 0b11111, 1);
    let (mut s, cfg) = bp_up_baseline();
    place(&mut s, 200, false, &[t.clone()], M);
    assert!(fired(&run(&s, cfg), "FT-FR-10"), "TX");
    let (mut s, cfg) = bp_up_baseline();
    s[199].bp_arrivals.push(bp_arr(&t));
    t.bar = 0;
    place(&mut s, 200, true, &[t], M);
    assert!(!fired(&run(&s, cfg), "FT-FR-10"), "RX of a Bypass port");
}
