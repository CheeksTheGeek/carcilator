// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Rules T1 - T15 (transport), C1 - C13 (command protocols) and D1 - D8 (IDENTIFY, SET FEATURES): negative, at-limit and ps-exact tests.
//! A conversation is a list of frames on the cable; a violation of a FIS level rule is stamped with the time of the EOFP of the frame.

mod common;
use common::*;
use sata::checker::*;
use sata::code::*;
use sata::fis::*;

const FLUSH: u8 = 0xEA;

/// Exactly the rules `want` (sorted IDs), the first of them at `at`.
fn expect(r: (Vec<&'static str>, Vec<(&'static str, u64)>), want: &[&str], at: Option<u64>) {
    assert_eq!(r.0, want, "{:?}", r.1);
    if let Some(t) = at {
        assert_eq!(r.1[0].1, t, "{:?}", r.1);
    }
}

fn clean(r: (Vec<&'static str>, Vec<(&'static str, u64)>)) {
    assert!(r.0.is_empty(), "{:?}", r.1);
}

// ---------------------------------------------------------------------------------------------------------------------------------
// T1 - T8: layouts
// ---------------------------------------------------------------------------------------------------------------------------------

#[test]
fn t1_fis_type_defined() {
    for ty in [0xA6u32, 0xB8, 0xBF, 0xD9, 0x00, 0x12, 0xFF] {
        let mut c = Cv::new();
        let at = c.raw(Dir::H2D, &[ty, 0, 0, 0, 0], &Fo::default());
        expect(c.out(), &["SATA-T1"], Some(at));
    }
    // the vendor specific types of Figure 274 and every defined type are no T1
    for ty in [0xC7u32, 0xD4] {
        let mut c = Cv::new();
        c.raw(Dir::H2D, &[ty, 1, 2], &Fo::default());
        clean(c.out());
    }
}

#[test]
fn t2_fis_length() {
    // (type, dir, correct length)
    let types: [(u8, Dir, usize); 7] = [(0x27, Dir::H2D, 5), (0x34, Dir::D2H, 5), (0x39, Dir::D2H, 1), (0x41, Dir::D2H, 7), (0x58, Dir::H2D, 3), (0x5F, Dir::D2H, 5), (0xA1, Dir::D2H, 2)];
    for (ty, dir, n) in types {
        for len in [n - 1, n, n + 1] {
            if len == 0 {
                continue;
            }
            let mut c = Cv::new();
            let mut w = vec![u32::from(ty); 1];
            w.extend(vec![0u32; len - 1]);
            let at = c.raw(dir, &w, &Fo::default());
            let (ids, v) = c.out();
            assert_eq!(ids.contains(&"SATA-T2"), len != n, "type {ty:02X} length {len}: {v:?}");
            if len != n {
                assert_eq!(v.iter().find(|x| x.0 == "SATA-T2").unwrap().1, at, "type {ty:02X}");
            }
        }
    }
}

#[test]
fn t3_reserved_fields_are_zero() {
    // one reserved bit of each layout
    let cases: Vec<(&str, Dir, Vec<u32>)> = vec![
        ("reg h2d", Dir::H2D, { let mut w = Fis::RegH2D(cmd(FLUSH)).dwords(); w[0] |= 0x0000_1000; w }),
        ("reg d2h dword 4", Dir::D2H, { let mut w = regd2h(0x50, 0, true).dwords(); w[4] = 1; w }),
        ("reg d2h dword 2", Dir::D2H, { let mut w = regd2h(0x50, 0, true).dwords(); w[2] |= 0x8000_0000; w }),
        ("reg d2h dword 0 bit 15", Dir::D2H, { let mut w = regd2h(0x50, 0, true).dwords(); w[0] |= 0x0000_8000; w }),
        ("dma activate", Dir::D2H, { let mut w = Fis::DmaActivate { pm: 0 }.dwords(); w[0] |= 0x0100_0000; w }),
        ("sdb status bit 7", Dir::D2H, { let mut w = sdb(0, true, false).dwords(); w[0] |= 0x0080_0000; w }),
        ("sdb status bit 3", Dir::D2H, { let mut w = sdb(0, true, false).dwords(); w[0] |= 0x0008_0000; w }),
        ("pio setup dword 4", Dir::D2H, { let mut w = pio_setup(true, true, 0x58, 0x50, 512).dwords(); w[4] |= 0x0001_0000; w }),
        ("bist byte 3", Dir::H2D, { let mut w = Fis::Bist(Bist { pm: 0, pattern: Bist::T, data1: 0, data2: 0 }).dwords(); w[0] |= 0x0100_0000; w }),
        ("bist pattern R bit", Dir::H2D, { let mut w = Fis::Bist(Bist { pm: 0, pattern: Bist::T, data1: 0, data2: 0 }).dwords(); w[0] |= 0x0002_0000; w }),
    ];
    for (name, dir, w) in cases {
        let mut c = Cv::new();
        let at = c.raw(dir, &w, &Fo::default());
        expect(c.out(), &["SATA-T3"], Some(at));
        let _ = name;
    }
    // zero reserved fields: a clean exchange of each of them
    let mut c = Cv::new();
    c.h(Fis::RegH2D(cmd(FLUSH)));
    c.d(regd2h(0x50, 0, true));
    c.d(Fis::DmaActivate { pm: 0 });
    c.d(sdb(0, true, false));
    c.h(Fis::Bist(Bist { pm: 0, pattern: Bist::T | Bist::A, data1: 1, data2: 2 }));
    clean(c.out());
}

#[test]
fn t4_fis_direction() {
    for (f, dir, bad) in [
        (Fis::RegH2D(cmd(FLUSH)), Dir::D2H, true),
        (regd2h(0x50, 0, true), Dir::H2D, true),
        (Fis::DmaActivate { pm: 0 }, Dir::H2D, true),
        (sdb(0, true, false), Dir::H2D, true),
        (pio_setup(true, true, 0x58, 0x50, 512), Dir::H2D, true),
        (Fis::Bist(Bist { pm: 0, pattern: Bist::F, data1: 0, data2: 0 }), Dir::H2D, false),
        (Fis::Bist(Bist { pm: 0, pattern: Bist::F, data1: 0, data2: 0 }), Dir::D2H, false),
    ] {
        let mut c = Cv::new();
        let at = c.raw(dir, &f.dwords(), &Fo::default());
        let (ids, v) = c.out();
        assert_eq!(ids.contains(&"SATA-T4"), bad, "{f:?} {dir:?}: {v:?}");
        if bad {
            assert_eq!(v.iter().find(|x| x.0 == "SATA-T4").unwrap().1, at);
        }
    }
}

#[test]
fn t5_pm_port_zero_in_device_to_host_fises() {
    for pm in 0..16u8 {
        let mut c = Cv::new();
        let mut w = regd2h(0x50, 0, true).dwords();
        w[0] |= u32::from(pm) << 8;
        let at = c.raw(Dir::D2H, &w, &Fo::default());
        if pm == 0 {
            clean(c.out());
        } else {
            expect(c.out(), &["SATA-T5"], Some(at));
        }
        // the host sets PM Port for the host to device FIS
        let mut c = Cv::new();
        let mut w = Fis::RegH2D(cmd(FLUSH)).dwords();
        w[0] |= u32::from(pm) << 8;
        c.raw(Dir::H2D, &w, &Fo::default());
        clean(c.out());
    }
}

#[test]
fn t6_data_fis_size() {
    for (n, bad) in [(1usize, false), (128, false), (2048, false), (2049, true), (0, true)] {
        let mut c = Cv::new();
        c.h(Fis::RegH2D(cmd(0x25)));
        let w = if n == 0 { vec![0x46u32] } else { data(n).dwords() };
        let at = c.raw(Dir::D2H, &w, &Fo::default());
        c.t.pad(4);
        c.d(regd2h(0x50, 0, true));
        if bad {
            let (ids, v) = c.out();
            assert!(ids.contains(&"SATA-T6"), "{n}: {v:?}");
            assert_eq!(v.iter().find(|x| x.0 == "SATA-T6").unwrap().1, at);
            // a 2 049 Dword payload is no E4 either (2 051 Dwords including type and CRC)
            assert!(!ids.contains(&"SATA-E4"));
        } else {
            clean(c.out());
        }
    }
}

#[test]
fn t7_dma_setup_alignment() {
    for (off, count, bad) in [(0u32, 512u32, false), (4, 1024, false), (1, 512, true), (2, 512, true), (3, 512, true), (0, 513, true), (0, 1, true)] {
        let mut c = Cv::new();
        c.h(setfeat(0x10, 1));
        c.d(regd2h(0x50, 0, true));
        c.h(ncq_cmd(true, 3, 1));
        c.d(ack());
        let at = c.d(dma_setup(3, true, false, off, count));
        if bad {
            expect(c.out(), &["SATA-T7"], Some(at));
        } else {
            clean(c.out());
        }
    }
}

#[test]
fn t8_bist_modes() {
    use sata::fis::Bist as B;
    let ok = [B::F, B::L, B::T, B::T | B::A, B::T | B::S, B::T | B::P, B::T | B::A | B::S, B::T | B::A | B::P, B::V, B::V | B::F | B::L | B::A, 0];
    let bad = [B::F | B::L, B::F | B::T, B::L | B::T, B::F | B::L | B::T, B::A, B::S, B::P, B::F | B::A, B::L | B::S];
    for p in ok {
        let mut c = Cv::new();
        c.h(Fis::Bist(Bist { pm: 0, pattern: p, data1: 0, data2: 0 }));
        clean(c.out());
    }
    for p in bad {
        let mut c = Cv::new();
        let at = c.h(Fis::Bist(Bist { pm: 0, pattern: p, data1: 0, data2: 0 }));
        expect(c.out(), &["SATA-T8"], Some(at));
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// T9 - T15: the conversation of FISes
// ---------------------------------------------------------------------------------------------------------------------------------

#[test]
fn t9_auto_activate_needs_the_feature() {
    for (enabled, bad) in [(false, true), (true, false)] {
        let mut c = Cv::new();
        if enabled {
            c.h(setfeat(0x10, 2));
            c.d(regd2h(0x50, 0, true));
        }
        c.h(ncq_cmd(false, 2, 1));
        c.d(ack());
        let at = c.d(dma_setup(2, false, true, 0, 512));
        c.h(data(128));
        c.d(sdb(1 << 2, true, false));
        if bad {
            expect(c.out(), &["SATA-T9"], Some(at));
        } else {
            clean(c.out());
        }
    }
    // disabling again takes it back
    let mut c = Cv::new();
    c.h(setfeat(0x10, 2));
    c.d(regd2h(0x50, 0, true));
    c.h(setfeat(0x90, 2));
    c.d(regd2h(0x50, 0, true));
    c.h(ncq_cmd(false, 2, 1));
    c.d(ack());
    c.d(dma_setup(2, false, true, 0, 512));
    c.h(data(128));
    c.d(sdb(1 << 2, true, false));
    assert_eq!(c.out().0, vec!["SATA-T9"]);
}

#[test]
fn t10_non_zero_offset_needs_the_feature() {
    for (enabled, bad) in [(false, true), (true, false)] {
        let mut c = Cv::new();
        if enabled {
            c.h(setfeat(0x10, 1));
            c.d(regd2h(0x50, 0, true));
        }
        c.h(ncq_cmd(true, 4, 2));
        c.d(ack());
        let at = c.d(dma_setup(4, true, false, 0x1000, 1024));
        c.d(data(256));
        c.d(sdb(1 << 4, true, false));
        if bad {
            expect(c.out(), &["SATA-T10"], Some(at));
        } else {
            clean(c.out());
        }
    }
}

#[test]
fn t11_data_needs_context() {
    // device to host data without any
    let mut c = Cv::new();
    let at = c.d(data(16));
    expect(c.out(), &["SATA-T11"], Some(at));
    // host to device data without any
    let mut c = Cv::new();
    let at = c.h(data(16));
    expect(c.out(), &["SATA-T11"], Some(at));
    // data after the PIO Setup / DMA Activate / DMA command they belong to
    let mut c = Cv::new();
    c.h(Fis::RegH2D({ let mut r = cmd(0x34); r.count = 1; r }));
    c.d(pio_setup(false, false, 0x58, 0xD0, 512));
    c.h(data(128));
    c.d(regd2h(0x50, 0, true));
    c.h(Fis::RegH2D(cmd(0x35)));
    c.d(Fis::DmaActivate { pm: 0 });
    c.h(data(16));
    c.d(regd2h(0x50, 0, true));
    c.h(Fis::RegH2D(cmd(0x25)));
    c.d(data(16));
    c.d(regd2h(0x50, 0, true));
    clean(c.out());
    // one Data FIS too many after a single DMA Activate
    let mut c = Cv::new();
    c.h(Fis::RegH2D(cmd(0x35)));
    c.d(Fis::DmaActivate { pm: 0 });
    c.h(data(16));
    let at = c.h(data(16));
    expect(c.out(), &["SATA-T11"], Some(at));
}

#[test]
fn t12_pio_data_count() {
    for (n, bad) in [(128usize, false), (127, true), (129, true)] {
        let mut c = Cv::new();
        c.h(Fis::RegH2D({ let mut r = cmd(0x24); r.count = 1; r }));
        c.d(pio_setup(true, true, 0x58, 0x50, 512));
        let at = c.d(data(n));
        if bad {
            expect(c.out(), &["SATA-T12"], Some(at));
        } else {
            clean(c.out());
        }
    }
    // the host's Data FIS to a PIO Setup of D = 0
    let mut c = Cv::new();
    c.h(Fis::RegH2D({ let mut r = cmd(0x34); r.count = 1; r }));
    c.d(pio_setup(false, false, 0x58, 0xD0, 512));
    let at = c.h(data(100));
    expect(c.out(), &["SATA-T12"], Some(at));
}

#[test]
fn t13_nothing_between_dma_setup_and_its_data() {
    // a host frame whose SOFP is `d` slots after the DMA Setup EOFP (negative: d > 0), against one that starts at the very slot (at-limit)
    for (d, bad) in [(-6i64, false), (-1, false), (0, false), (1, true), (2, true), (9, true)] {
        let mut c = Cv::new();
        c.h(ncq_cmd(true, 5, 4));
        c.d(ack());
        c.t.level();
        let base = c.t.h.len();
        let w = dma_setup(5, true, false, 0, 2048).dwords();
        let (s, _) = frame(&w, &Fo::default());
        let eof = s.iter().position(|x| classify(*x) == Rx::Prim(Prim::Eof)).unwrap();
        send(&mut c.t, Dir::D2H, &w, &Fo::default());
        // the host's frame: X_RDYP x 3, SOFP, ... laid over the stream at the wanted slot (the device is not answering: L1 / L2 may speak too)
        let (hs, _) = frame(&Fis::RegH2D(cmd(FLUSH)).dwords(), &Fo::default());
        let sof_in_frame = 3usize;
        let start = (base as i64 + eof as i64 + d - sof_in_frame as i64) as usize;
        let sof_time = c.t.time_of(start + sof_in_frame);
        let eof_time = c.t.time_of(base + eof);
        assert_eq!(sof_time as i64 - eof_time as i64, d * DW as i64, "construction");
        let need = (start + hs.len() + 2).max(c.t.h.len());
        c.t.h.resize(need, sync());
        c.t.level();
        for (k, x) in hs.iter().enumerate() {
            c.t.h[start + k] = *x;
        }
        let (ids, v) = c.out();
        assert_eq!(ids.contains(&"SATA-T13"), bad, "d {d}: {v:?}");
    }
}

#[test]
fn t14_command_while_busy() {
    let mut c = Cv::new();
    c.h(Fis::RegH2D(cmd(FLUSH)));
    let at = c.h(Fis::RegH2D(cmd(FLUSH)));
    expect(c.out(), &["SATA-T14"], Some(at));
    // after the completion it is fine, and DEVICE RESET may be sent while busy
    let mut c = Cv::new();
    c.h(Fis::RegH2D(cmd(FLUSH)));
    c.d(regd2h(0x50, 0, true));
    c.h(Fis::RegH2D(cmd(FLUSH)));
    c.h(Fis::RegH2D(cmd(0x08)));
    clean(c.out());
}

#[test]
fn t15_crc_error_status() {
    let cfg = CheckCfg { inject_crc: true, ..Default::default() };
    for (status, error, bad) in [(0x51u8, 0x84u8, false), (0x51, 0x04, false), (0x50, 0x84, true), (0xD1, 0x84, true), (0x59, 0x84, true), (0x51, 0x80, true), (0x51, 0x00, true)] {
        let mut c = Cv::with(cfg);
        c.h(Fis::RegH2D({ let mut r = cmd(0x35); r.count = 1; r }));
        c.d(Fis::DmaActivate { pm: 0 });
        c.raw(Dir::H2D, &data(128).dwords(), &Fo { crc_xor: 0x10, ..Default::default() });
        c.t.pad(2);
        let at = c.d(regd2h(status, error, true));
        if bad {
            expect(c.out(), &["SATA-T15"], Some(at));
        } else {
            clean(c.out());
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// C1 - C13
// ---------------------------------------------------------------------------------------------------------------------------------

#[test]
fn c1_non_data_status() {
    for (i, status, bad) in [(true, 0x50u8, false), (false, 0x50, true), (true, 0x51, false), (false, 0x51, true)] {
        let mut c = Cv::new();
        c.h(Fis::RegH2D(cmd(FLUSH)));
        let at = c.d(regd2h(status, 0, i));
        if bad {
            expect(c.out(), &["SATA-C1"], Some(at));
        } else {
            clean(c.out());
        }
    }
}

fn pio_in(c: &mut Cv, blocks: u16, fix: impl Fn(usize, &mut PioSetup)) -> Vec<u64> {
    let mut r = cmd(0x24);
    r.count = blocks;
    c.h(Fis::RegH2D(r));
    let mut ats = vec![];
    for b in 0..blocks as usize {
        let last = b + 1 == blocks as usize;
        let mut ps = PioSetup { pm: 0, i: true, d: true, status: 0x58, error: 0, lba: 0, device: 0x40, count: blocks, e_status: if last { 0x50 } else { 0xD0 }, transfer_count: 512 };
        fix(b, &mut ps);
        ats.push(c.d(Fis::PioSetup(ps)));
        c.d(data(128));
    }
    ats
}

#[test]
fn c2_pio_in_sequence() {
    let mut c = Cv::new();
    pio_in(&mut c, 3, |_, _| {});
    clean(c.out());
    type Fix = fn(usize, &mut PioSetup);
    let bad: Vec<(&str, usize, Fix)> = vec![
        ("no interrupt", 1, |b, p| if b == 1 { p.i = false }),
        ("no DRQ", 0, |b, p| if b == 0 { p.status = 0x50 }),
        ("BSY at the start", 2, |b, p| if b == 2 { p.status = 0xD8 }),
        ("last block ends with BSY", 2, |b, p| if b == 2 { p.e_status = 0xD0 }),
        ("last block ends with DRQ", 2, |b, p| if b == 2 { p.e_status = 0x58 }),
        ("block in the middle ends without BSY", 1, |b, p| if b == 1 { p.e_status = 0x50 }),
    ];
    for (name, blk, f) in bad {
        let mut c = Cv::new();
        let ats = pio_in(&mut c, 3, f);
        let (ids, v) = c.out();
        assert_eq!(ids, vec!["SATA-C2"], "{name}: {v:?}");
        assert_eq!(v[0].1, ats[blk], "{name}");
    }
}

#[test]
fn c3_pio_out_sequence() {
    let run = |fix: &dyn Fn(usize, &mut PioSetup), final_i: bool| {
        let mut c = Cv::new();
        c.h(Fis::RegH2D({ let mut r = cmd(0x34); r.count = 2; r }));
        let mut ats = vec![];
        for b in 0..2usize {
            let mut ps = PioSetup { pm: 0, i: b > 0, d: false, status: 0x58, error: 0, lba: 0, device: 0x40, count: 2, e_status: 0xD0, transfer_count: 512 };
            fix(b, &mut ps);
            ats.push(c.d(Fis::PioSetup(ps)));
            c.h(data(128));
        }
        ats.push(c.d(regd2h(0x50, 0, final_i)));
        (c.out(), ats)
    };
    let (r, _) = run(&|_, _| {}, true);
    clean(r);
    type Case = (&'static str, Box<dyn Fn(usize, &mut PioSetup)>, bool, usize);
    let cases: Vec<Case> = vec![
        ("first block with I", Box::new(|b, p| if b == 0 { p.i = true }), true, 0),
        ("later block without I", Box::new(|b, p| if b == 1 { p.i = false }), true, 1),
        ("no DRQ", Box::new(|b, p| if b == 0 { p.status = 0x50 }), true, 0),
        ("end status without BSY", Box::new(|b, p| if b == 1 { p.e_status = 0x50 }), true, 1),
        ("end status with DRQ", Box::new(|b, p| if b == 0 { p.e_status = 0xD8 }), true, 0),
        ("final status without I", Box::new(|_, _| {}), false, 2),
    ];
    for (name, f, fi, idx) in cases {
        let (r, ats) = run(&*f, fi);
        assert_eq!(r.0, vec!["SATA-C3"], "{name}: {:?}", r.1);
        assert_eq!(r.1[0].1, ats[idx], "{name}");
    }
}

#[test]
fn c4_c5_dma_status() {
    for (i, bad) in [(true, false), (false, true)] {
        let mut c = Cv::new();
        c.h(Fis::RegH2D(cmd(0x25)));
        c.d(data(128));
        let at = c.d(regd2h(0x50, 0, i));
        if bad {
            expect(c.out(), &["SATA-C4"], Some(at));
        } else {
            clean(c.out());
        }
        let mut c = Cv::new();
        c.h(Fis::RegH2D({ let mut r = cmd(0x35); r.count = 1; r }));
        c.d(Fis::DmaActivate { pm: 0 });
        c.h(data(128));
        let at = c.d(regd2h(0x50, 0, i));
        if bad {
            expect(c.out(), &["SATA-C5"], Some(at));
        } else {
            clean(c.out());
        }
    }
}

#[test]
fn c6_ncq_issue_ack() {
    for (st, i, bad) in [(0x50u8, false, false), (0x50, true, true), (0xD0, false, true), (0x58, false, true)] {
        let mut c = Cv::new();
        c.h(ncq_cmd(true, 1, 1));
        let at = c.d(regd2h(st, 0, i));
        if bad {
            expect(c.out(), &["SATA-C6"], Some(at));
        } else {
            clean(c.out());
        }
    }
    // the data phase starts without the acknowledgement
    let mut c = Cv::new();
    c.h(ncq_cmd(true, 1, 1));
    let at = c.d(dma_setup(1, true, false, 0, 512));
    c.d(data(128));
    c.d(sdb(2, true, false));
    expect(c.out(), &["SATA-C6"], Some(at));
}

#[test]
fn c7_ncq_tag() {
    // IDENTIFY word 75 = 15: 16 queued commands, tags 0 to 15
    let ident = |depth_word: u16| {
        let mut c = Cv::new();
        c.h(Fis::RegH2D(cmd(0xEC)));
        c.d(pio_setup(true, true, 0x58, 0x50, 512));
        c.d(Fis::Data { pm: 0, data: ident_words(depth_word, 3) });
        c.gap(4);
        c
    };
    for (tag, bad) in [(0u8, false), (15, false), (16, true), (31, true)] {
        let mut c = ident(15);
        c.h(ncq_cmd(true, tag, 1));
        let at = c.d(ack());
        let _ = at;
        let (ids, v) = c.out();
        assert_eq!(ids.contains(&"SATA-C7"), bad, "tag {tag}: {v:?}");
        assert!(ids.iter().all(|i| *i == "SATA-C7"), "{v:?}");
    }
    // a tag in use
    let mut c = Cv::new();
    c.h(ncq_cmd(true, 7, 1));
    c.d(ack());
    let at = c.h(ncq_cmd(true, 7, 1));
    expect(c.out(), &["SATA-C7"], Some(at));
    // a tag that completed can be used again
    let mut c = Cv::new();
    c.h(ncq_cmd(true, 7, 1));
    c.d(ack());
    c.d(dma_setup(7, true, false, 0, 512));
    c.d(data(128));
    c.d(sdb(1 << 7, true, false));
    c.h(ncq_cmd(true, 7, 1));
    c.d(ack());
    clean(c.out());
}

/// IDENTIFY DEVICE words with word 75 = `depth` and negotiated speed `speed` (1..3) in word 77.
fn ident_words(depth: u16, speed: u16) -> Vec<u32> {
    let mut w = [0u16; 256];
    w[75] = depth;
    w[76] = 0b1110 | 1 << 8 | 1 << 9;
    w[77] = speed << 1;
    w[78] = 1 << 1 | 1 << 2 | 1 << 3 | 1 << 4 | 1 << 8;
    w[79] = 1 << 2;
    w[88] = 0x3F;
    w[93] = 0;
    w[222] = 0x1000 | 0x20;
    (0..128).map(|i| u32::from(w[2 * i]) | u32::from(w[2 * i + 1]) << 16).collect()
}

#[test]
fn c8_ncq_setup() {
    type Mk = fn(u64, bool) -> Fis;
    let cases: Vec<(&str, bool, Mk)> = vec![
        ("wrong tag", true, |_, _| dma_setup(4, true, false, 0, 512)),
        ("tag above 31", true, |_, _| dma_setup(35, true, false, 0, 512)),
        ("direction", true, |t, r| dma_setup(t, !r, false, 0, 512)),
        ("interrupt", true, |t, r| Fis::DmaSetup(DmaSetup { pm: 0, a: false, i: true, d: r, buf_id: t, offset: 0, count: 512 })),
        ("right", false, |t, r| dma_setup(t, r, false, 0, 512)),
    ];
    for read in [true, false] {
        for (name, bad, mk) in &cases {
            let mut c = Cv::new();
            c.h(ncq_cmd(read, 3, 1));
            c.d(ack());
            let at = c.d(mk(3, read));
            if !read && !bad {
                c.d(Fis::DmaActivate { pm: 0 });
                c.h(data(128));
            }
            if *bad {
                let (ids, v) = c.out();
                assert!(ids.contains(&"SATA-C8"), "{name} read {read}: {v:?}");
                assert_eq!(v.iter().find(|x| x.0 == "SATA-C8").unwrap().1, at);
            } else {
                clean(c.out());
            }
        }
    }
}

#[test]
fn c14_ncq_read_has_no_auto_activate() {
    // A on a host to device setup is the optimization (T9 needs the feature: it is enabled); A on a device to host setup is never allowed
    for (read, a, bad) in [(true, false, false), (true, true, true), (false, true, false), (false, false, false)] {
        let mut c = Cv::new();
        c.h(setfeat(0x10, 2));
        c.d(regd2h(0x50, 0, true));
        c.h(ncq_cmd(read, 3, 1));
        c.d(ack());
        let at = c.d(dma_setup(3, read, a, 0, 512));
        if !read && !a {
            c.d(Fis::DmaActivate { pm: 0 });
        }
        if !read {
            c.h(data(128));
        } else {
            c.d(data(128));
        }
        c.d(sdb(1 << 3, true, false));
        if bad {
            expect(c.out(), &["SATA-C14"], Some(at));
        } else {
            clean(c.out());
        }
    }
}

#[test]
fn c15_ncq_setup_count_is_not_zero() {
    // the smallest legal count is 2 (bit 0 clear, T7), 0 is the violation; a read and a write
    for (count, bad) in [(0u32, true), (2, false), (512, false)] {
        for read in [true, false] {
            let mut c = Cv::new();
            c.h(ncq_cmd(read, 3, 1));
            c.d(ack());
            let at = c.d(dma_setup(3, read, false, 0, count));
            if !read {
                c.d(Fis::DmaActivate { pm: 0 });
            }
            let dwords = (count as usize / 4).max(1);
            if bad {
                // nothing follows a transfer of no bytes
                c.d(sdb(1 << 3, true, false));
                expect(c.out(), &["SATA-C15"], Some(at));
            } else {
                if read {
                    c.d(data(dwords));
                } else {
                    c.h(data(dwords));
                }
                c.d(sdb(1 << 3, true, false));
                clean(c.out());
            }
        }
    }
}

#[test]
fn c9_ncq_status() {
    // ACT bits of tags that are outstanding, with I
    let mut c = Cv::new();
    c.h(ncq_cmd(true, 2, 1));
    c.d(ack());
    c.h(ncq_cmd(true, 9, 1));
    c.d(ack());
    c.d(dma_setup(2, true, false, 0, 512));
    c.d(data(128));
    c.d(sdb(1 << 2 | 1 << 9, true, false));
    clean(c.out());
    for (act, i) in [(1u32 << 5, true), (1 << 2 | 1 << 31, true), (1 << 2, false)] {
        let mut c = Cv::new();
        c.h(ncq_cmd(true, 2, 1));
        c.d(ack());
        c.d(dma_setup(2, true, false, 0, 512));
        c.d(data(128));
        let at = c.d(sdb(act, i, false));
        expect(c.out(), &["SATA-C9"], Some(at));
    }
}

#[test]
fn c10_ncq_error_flow() {
    // after the error SDB: READ LOG EXT first
    let mut c = Cv::new();
    c.h(ncq_cmd(true, 2, 1));
    c.d(ack());
    c.d(sdb(0, true, true));
    c.h(Fis::RegH2D({ let mut r = cmd(0x2F); r.lba = 0x10; r.count = 1; r }));
    c.d(pio_setup(true, true, 0x58, 0x50, 512));
    c.d(data(128));
    c.h(ncq_cmd(true, 3, 1));
    c.d(ack());
    clean(c.out());
    for command in [0x60u8, 0x25, 0xEA] {
        let mut c = Cv::new();
        c.h(ncq_cmd(true, 2, 1));
        c.d(ack());
        c.d(sdb(0, true, true));
        let at = c.h(Fis::RegH2D(cmd(command)));
        expect(c.out(), &["SATA-C10"], Some(at));
    }
}

fn srst(c: &mut Cv, on: bool) -> u64 {
    c.h(Fis::RegH2D(RegH2D { c: false, control: if on { 4 } else { 0 }, ..Default::default() }))
}

#[test]
fn c11_soft_reset_flow() {
    let mut c = Cv::new();
    srst(&mut c, true);
    srst(&mut c, false);
    c.sig();
    clean(c.out());
    let mut c = Cv::new();
    srst(&mut c, true);
    let at = c.d(Fis::RegD2H(RegD2H { pm: 0, i: false, status: 0, error: 1, lba: 1, device: 0, count: 1 }));
    expect(c.out(), &["SATA-C11"], Some(at));
}

#[test]
fn c12_signature() {
    let sig = |count: u16, lba: u64, error: u8, status: u8| {
        let mut c = Cv::new();
        srst(&mut c, true);
        srst(&mut c, false);
        let at = c.d(Fis::RegD2H(RegD2H { pm: 0, i: false, status, error, lba, device: 0, count }));
        (c.out(), at)
    };
    let (r, _) = sig(1, 1, 1, 0x00);
    clean(r);
    let (r, _) = sig(1, 1, 1, 0x70);
    clean(r);
    let (r, _) = sig(1, 0xEB_1401, 1, 0x00);
    clean(r);
    for (count, lba, error, status) in [(2u16, 1u64, 1u8, 0u8), (0, 1, 1, 0), (1, 0, 1, 0), (1, 2, 1, 0), (1, 0x0001_0001, 1, 0), (1, 0xEB_1400, 1, 0), (1, 1, 0, 0), (1, 1, 2, 0), (1, 1, 1, 0x80), (1, 1, 1, 0x08), (1, 1, 1, 0x01)] {
        let (r, at) = sig(count, lba, error, status);
        expect(r, &["SATA-C12"], Some(at));
    }
}

#[test]
fn c13_packet_sequence() {
    let run = |d: bool, count: u16| {
        let mut c = Cv::new();
        c.h(Fis::RegH2D(cmd(0xA0)));
        let at = c.d(pio_setup(d, false, 0x58, 0xD0, count));
        (c, at)
    };
    for count in [12u16, 16] {
        let (mut c, _) = run(false, count);
        c.raw(Dir::H2D, &data(count as usize / 4).dwords(), &Fo::default());
        c.t.pad(2);
        c.d(regd2h(0x50, 0, true));
        clean(c.out());
    }
    for (d, count) in [(false, 8u16), (false, 0), (false, 13), (false, 24), (true, 12)] {
        let (c, at) = run(d, count);
        let (ids, v) = c.out();
        assert!(ids.contains(&"SATA-C13"), "d {d} count {count}: {v:?}");
        assert_eq!(v.iter().find(|x| x.0 == "SATA-C13").unwrap().1, at);
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// D1 - D8
// ---------------------------------------------------------------------------------------------------------------------------------

fn identify(f: impl Fn(&mut [u16; 256])) -> (Vec<&'static str>, Vec<(&'static str, u64)>, u64) {
    identify_after(&[], f)
}

/// IDENTIFY after SET FEATURES enable (10h) / disable (90h) Device Sleep, each completed with the given Register FIS status (50h ok, 51h aborted).
fn identify_after(pre: &[(u8, u8)], f: impl Fn(&mut [u16; 256])) -> (Vec<&'static str>, Vec<(&'static str, u64)>, u64) {
    let mut w = [0u16; 256];
    let base = ident_words(31, 3);
    for i in 0..128 {
        w[2 * i] = base[i] as u16;
        w[2 * i + 1] = (base[i] >> 16) as u16;
    }
    f(&mut w);
    let words: Vec<u32> = (0..128).map(|i| u32::from(w[2 * i]) | u32::from(w[2 * i + 1]) << 16).collect();
    let mut c = Cv::new();
    for (feat, status) in pre {
        c.h(setfeat(*feat, 9));
        c.d(regd2h(*status, if *status & 1 != 0 { 4 } else { 0 }, true));
    }
    c.h(Fis::RegH2D(cmd(0xEC)));
    c.d(pio_setup(true, true, 0x58, 0x50, 512));
    let at = c.d(Fis::Data { pm: 0, data: words });
    let (ids, v) = c.out();
    (ids, v, at)
}

#[test]
fn d_identify_words() {
    let (ids, v, _) = identify(|_| {});
    assert!(ids.is_empty(), "{v:?}");
    type Fx = fn(&mut [u16; 256]);
    let cases: Vec<(&str, &str, Fx)> = vec![
        ("SATA-D1", "word 76 bit 0", |w| w[76] |= 1),
        ("SATA-D1", "no speed bit", |w| w[76] &= !0xE),
        ("SATA-D1", "word 77 bit 0", |w| w[77] |= 1),
        ("SATA-D1", "word 78 bit 0", |w| w[78] |= 1),
        ("SATA-D1", "word 79 bit 0", |w| w[79] |= 1),
        ("SATA-D2", "word 75 = 32", |w| w[75] = 32),
        ("SATA-D2", "word 75 = 255", |w| w[75] = 255),
        ("SATA-D3", "word 222 = 2xxx", |w| w[222] = 0x2000),
        ("SATA-D3", "word 222 = 0", |w| w[222] = 0),
        ("SATA-D4", "word 88 bit 5", |w| w[88] = 0x1F),
        ("SATA-D4", "word 88 bit 0", |w| w[88] = 0x3E),
        ("SATA-D5", "word 93", |w| w[93] = 1),
        ("SATA-D6", "enabled but not supported", |w| w[79] |= 1 << 6),
        ("SATA-D6", "bit 11", |w| w[79] |= 1 << 11),
        ("SATA-D8", "speed 2 for a Gen3 link", |w| w[77] = 2 << 1),
        ("SATA-D8", "speed 0", |w| w[77] = 0),
    ];
    for (id, name, f) in cases {
        let (ids, v, at) = identify(f);
        assert_eq!(ids, vec![id], "{name}: {v:?}");
        assert_eq!(v[0].1, at, "{name}");
    }
    // words that do not claim compliance are not checked further (13.2.2.17)
    for w76 in [0u16, 0xFFFF] {
        let (ids, v, _) = identify(|w| {
            w[76] = w76;
            w[75] = 99;
            w[93] = 5;
        });
        assert!(ids.is_empty(), "word 76 {w76:04X}: {v:?}");
    }
    // at the limits: word 75 = 31 is fine; word 79 equal to word 78
    let (ids, v, _) = identify(|w| {
        w[75] = 31;
        w[79] = w[78] & !1 & !(1 << 8);
    });
    assert!(ids.is_empty(), "{v:?}");
}

#[test]
fn d7_set_features_codes() {
    for f in [0x10u8, 0x90] {
        for (code, bad) in [(0x00u8, true), (0x01, false), (0x05, false), (0x0A, false), (0x0B, true), (0xFF, true)] {
            let mut c = Cv::new();
            let at = c.h(setfeat(f, code));
            c.d(regd2h(0x50, 0, true));
            if bad {
                expect(c.out(), &["SATA-D7"], Some(at));
            } else {
                clean(c.out());
            }
        }
    }
    // other SET FEATURES subcommands carry other Count values
    let mut c = Cv::new();
    c.h(setfeat(0x02, 0x00));
    c.d(regd2h(0x50, 0, true));
    clean(c.out());
}

/// The reserved bits of every layout, typed from the FIS figures of 10.5 (Dword index, mask): a bit outside the mask must not be reported, a bit inside must.
#[test]
fn t3_every_bit_of_every_layout() {
    type Layout = (u8, usize, Dir, &'static [(usize, u32)]);
    let layouts: [Layout; 8] = [
        (0x27, 5, Dir::H2D, &[(0, 0x0000_7000)]),
        (0x34, 5, Dir::D2H, &[(0, 0x0000_B000), (2, 0xFF00_0000), (3, 0xFFFF_0000), (4, 0xFFFF_FFFF)]),
        (0x39, 1, Dir::D2H, &[(0, 0xFFFF_F000)]),
        (0x41, 7, Dir::D2H, &[(0, 0xFFFF_1000), (3, 0xFFFF_FFFF), (6, 0xFFFF_FFFF)]),
        (0x58, 3, Dir::H2D, &[(0, 0xFF02_F000)]),
        (0x5F, 5, Dir::D2H, &[(0, 0x0000_9000), (2, 0xFF00_0000), (3, 0x00FF_0000), (4, 0xFFFF_0000)]),
        (0xA1, 2, Dir::D2H, &[(0, 0x0088_3000)]),
        (0x46, 2, Dir::D2H, &[(0, 0xFFFF_F000)]),
    ];
    for (ty, n, dir, masks) in layouts {
        for dw in 0..n {
            let mask = masks.iter().find(|m| m.0 == dw).map(|m| m.1).unwrap_or(0);
            for bit in 0..32 {
                if dw == 0 && bit < 8 {
                    continue; // the FIS type
                }
                let mut w = vec![0u32; n];
                w[0] = u32::from(ty);
                w[dw] |= 1 << bit;
                let r = check(&w, dir).contains(&Issue::ReservedNonZero);
                assert_eq!(r, mask >> bit & 1 == 1, "type {ty:02X} Dword {dw} bit {bit}");
            }
        }
    }
}

#[test]
fn d9_devsleep_enabled_word() {
    const ON: u16 = 1 << 8;
    // (SET FEATURES before the IDENTIFY, word 79 bit 8 set, violation)
    type Case = (&'static [(u8, u8)], bool, bool);
    let cases: [Case; 10] = [
        (&[], false, false),
        (&[], true, true),
        (&[(0x10, 0x50)], true, false),
        (&[(0x10, 0x50)], false, true),
        (&[(0x10, 0x50), (0x90, 0x50)], false, false),
        (&[(0x10, 0x50), (0x90, 0x50)], true, true),
        (&[(0x10, 0x51)], true, true),
        (&[(0x10, 0x51)], false, false),
        (&[(0x10, 0x50), (0x90, 0x51)], true, false),
        (&[(0x90, 0x50)], true, true),
    ];
    for (pre, bit, bad) in cases {
        let (ids, v, at) = identify_after(pre, |w| w[79] = (w[79] & !ON) | if bit { ON } else { 0 });
        if bad {
            assert_eq!(ids, vec!["SATA-D9"], "{pre:?} {bit}: {v:?}");
            assert_eq!(v[0].1, at, "{pre:?} {bit}");
        } else {
            assert!(ids.is_empty(), "{pre:?} {bit}: {v:?}");
        }
    }
}

#[test]
fn d10_unsupported_device_sleep_is_aborted() {
    // (word 78 bit 8, status of the SET FEATURES, violation)
    for (sup, status, bad) in [(false, 0x50u8, true), (false, 0x51, false), (true, 0x50, false), (true, 0x51, false)] {
        for feat in [0x10u8, 0x90] {
            let mut w = ident_words(31, 3);
            if !sup {
                w[39] &= !(1 << 8); // word 78 is the low half of Dword 39
                w[39] &= !(1 << 8);
            }
            let mut c = Cv::new();
            c.h(Fis::RegH2D(cmd(0xEC)));
            c.d(pio_setup(true, true, 0x58, 0x50, 512));
            c.d(Fis::Data { pm: 0, data: w });
            c.h(setfeat(feat, 9));
            let at = c.d(regd2h(status, if status & 1 != 0 { 4 } else { 0 }, true));
            let (ids, v) = c.out();
            if bad {
                assert_eq!(ids, vec!["SATA-D10"], "{feat:02X}: {v:?}");
                assert_eq!(v[0].1, at);
            } else {
                assert!(ids.is_empty(), "{sup} {status:02X} {feat:02X}: {v:?}");
            }
        }
    }
    // a SET FEATURES before any IDENTIFY: the support is unknown, nothing to compare
    let mut c = Cv::new();
    c.h(setfeat(0x10, 9));
    c.d(regd2h(0x50, 0, true));
    clean(c.out());
}

#[test]
fn d11_reduced_power_state_needs_device_sleep() {
    // (word 77 bit 7, word 78 bit 8, violation)
    for (red, sup, bad) in [(false, false, false), (false, true, false), (true, true, false), (true, false, true)] {
        let (ids, v, at) = identify(|w| {
            w[77] = (w[77] & !(1 << 7)) | u16::from(red) << 7;
            w[78] = (w[78] & !(1 << 8)) | u16::from(sup) << 8;
        });
        if bad {
            assert_eq!(ids, vec!["SATA-D11"], "{v:?}");
            assert_eq!(v[0].1, at);
        } else {
            assert!(ids.is_empty(), "{red} {sup}: {v:?}");
        }
    }
}
