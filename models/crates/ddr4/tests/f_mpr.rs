// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! MPR (JESD79-4C §4.10): the four pages, the three read formats, writes, refresh, mode entry/exit and the usage rules.
#![allow(clippy::needless_range_loop)]

mod common;
use common::feat::*;
use common::*;
use ddr4::{Bits, Density, Rule, Width};

/// MR0 burst length code: 0 BL8 fixed, 2 BC4 fixed (MPR reads are BL8 or BC4 fixed only).
fn mpr_h(width: Width, bl: u32) -> Harness {
    let mut h = Harness::with_features(width, Density::Gb8, "DDR4-2400R");
    h.init(&MrSetup {
        bl,
        ..MrSetup::default()
    });
    h
}

fn enter(h: &mut Harness, page: u32, format: u32) {
    h.mrs_set(3, |op| {
        let op = set(op, 3, "MPR Page", page);
        let op = set(op, 3, "MPR Read Format", format);
        op | 1 << 2
    });
}

fn leave(h: &mut Harness) {
    h.mrs_set(3, |op| op & !(1 << 2));
}

fn mrd(loc: u32, col: u32) -> Cmd {
    Cmd::Rd {
        bg: 0,
        ba: loc,
        col,
        ap: false,
        bc4: None,
    }
}

/// Read one burst and return the DQ words.
fn read(h: &mut Harness, loc: u32, col: u32) -> Vec<Bits> {
    h.take_reads();
    let c = h.tick_ex(mrd(loc, col), Ex::default());
    let rl = h.dev.latency().rl() as u64;
    h.until_x(c + rl + 12);
    h.take_reads().iter().map(|x| x.1).collect()
}

fn bit(b: u8, n: u32) -> u32 {
    (b >> n & 1) as u32
}

/// DQ word of UI `ui` for a page whose four locations are `m`, location `loc`, format 0/1/2 (Tables 46-54).
fn expect(width: Width, fmt: u32, m: [u8; 4], loc: usize, ui: u32) -> u32 {
    let mut w = 0;
    for k in 0..width.dq_bits() {
        let v = match fmt {
            0 => bit(m[loc], 7 - ui),
            1 => bit(m[loc], 7 - (k % 8)),
            _ => bit(m[(loc + (k as usize % 4)) % 4], 7 - ui),
        };
        w |= v << k;
    }
    w
}

#[test]
fn page0_defaults_and_all_formats_on_every_width() {
    let m = [0x55u8, 0x33, 0x0f, 0x00];
    for width in [Width::X4, Width::X8, Width::X16] {
        for fmt in 0..3 {
            let mut h = mpr_h(width, 0);
            enter(&mut h, 0, fmt);
            for loc in 0..4 {
                let got = read(&mut h, loc as u32, 0);
                assert_eq!(got.len(), 8, "{width:?} fmt {fmt} loc {loc}");
                for ui in 0..8 {
                    assert_eq!(
                        got[ui as usize],
                        Bits::known(expect(width, fmt, m, loc, ui)),
                        "{width:?} fmt {fmt} loc {loc} UI{ui}"
                    );
                }
            }
            h.assert_clean();
            leave(&mut h);
            h.assert_clean();
        }
    }
    // The spec's literal examples (x8): serial MPR1 = 0011_0011: UI0..7 = 0 0 1 1 0 0 1 1 on every DQ.
    let mut h = mpr_h(Width::X8, 0);
    enter(&mut h, 0, 0);
    let got = read(&mut h, 1, 0);
    let want = [0x00, 0x00, 0xff, 0xff, 0x00, 0x00, 0xff, 0xff];
    for ui in 0..8 {
        assert_eq!(got[ui], Bits::known(want[ui]));
    }
}

#[test]
fn bc4_reads_and_the_a2_half() {
    let mut h = mpr_h(Width::X8, 2);
    enter(&mut h, 0, 0);
    let full = [0x00u32, 0xff, 0x00, 0xff, 0x00, 0xff, 0x00, 0xff]; // MPR0 = 0x55 serial
    let a = read(&mut h, 0, 0);
    assert_eq!(a.len(), 4);
    for i in 0..4 {
        assert_eq!(a[i], Bits::known(full[i]));
    }
    // A2 = 1: UI4-7 first.
    let b = read(&mut h, 3, 4);
    assert_eq!(b.len(), 4);
    let m3 = [0u32; 4];
    for i in 0..4 {
        assert_eq!(b[i], Bits::known(m3[i]));
    }
    let c = read(&mut h, 2, 4);
    // MPR2 = 0x0f: UI4..7 = 1.
    for g in &c {
        assert_eq!(*g, Bits::known(0xff));
    }
    h.assert_clean();
}

#[test]
fn page0_write_then_read_in_every_format_and_read_only_pages_ignore_writes() {
    let mut h = mpr_h(Width::X8, 0);
    enter(&mut h, 0, 0);
    h.tick_ex(
        Cmd::Wr {
            bg: 3,
            ba: 2,
            col: 0xa6,
            ap: false,
            bc4: None,
        },
        Ex::default(),
    );
    let wr_mpr = h.dev.timings().t_lat("tWR_MPR", h.dev.latency()).nck as u64;
    let c = h.dev.cycle();
    h.until_x(c + wr_mpr);
    let g = read(&mut h, 2, 0);
    for (ui, x) in g.iter().enumerate().take(8) {
        assert_eq!(
            *x,
            Bits::known(if 0xa6u8 >> (7 - ui) & 1 == 1 { 0xff } else { 0 })
        );
    }
    h.assert_clean();
    // Writes to pages 1-3 are ignored (page 0 keeps its content).
    leave(&mut h);
    enter(&mut h, 3, 0);
    h.tick_ex(
        Cmd::Wr {
            bg: 0,
            ba: 0,
            col: 0xff,
            ap: false,
            bc4: None,
        },
        Ex::default(),
    );
    let c = h.dev.cycle();
    h.until_x(c + wr_mpr);
    leave(&mut h);
    enter(&mut h, 0, 0);
    let g = read(&mut h, 2, 0);
    assert_eq!(g[0], Bits::known(0xff), "MPR2 still 0xa6: UI0 = 1");
    assert_eq!(h.fs().mpr.page0, [0x55, 0x33, 0xa6, 0x00]);
    h.assert_clean();
    // RESET_n restarts the device as a power-up does: the training pattern is back at its default (4.10.5, 3.3.2)
    let t = h.t + 1_000;
    h.at(t, |p| p.reset_n = Bits::known(0));
    assert_eq!(h.fs().mpr.page0, [0x55, 0x33, 0x0f, 0x00], "page 0 is reset");
}

#[test]
fn page2_mode_register_readout_and_page3_mac() {
    let mut h = mpr_h(Width::X8, 0);
    h.mrs_set(2, |op| op | 1 << 12 | 1 << 9); // CRC enable + RTT_WR RZQ/2 (A9)
    h.mrs_set(1, |op| set(op, 1, "RTT_NOM", 3));
    h.mrs_set(5, |op| set(op, 5, "RTT_PARK", 5));
    enter(&mut h, 2, 0);
    let op = h.dev.mode_registers().op;
    let cl = h.dev.latency().cl as u32;
    let cl_code = code_for(0, "CAS Latency", |m| m == format!("CL {cl}"));
    // MPR0: hPPR sPPR (8 Gb: supported) RTT_WR A11, temperature status (MR3 A5 = 0 -> 0), CRC enable, RTT_WR A10:A9.
    let m0 = word(&mut h, 0);
    assert_eq!(m0, 0b1100_0000 | 1 << 2 | 1, "hPPR/sPPR, CRC, RTT_WR A9");
    // MPR1: VrefDQ range/value (not written: MR6 as stored), gear-down.
    let m1 = word(&mut h, 1);
    assert_eq!(m1 >> 7, (op[6] >> 6 & 1) as u8);
    assert_eq!((m1 >> 1) & 0x3f, (op[6] & 0x3f) as u8);
    // MPR2: CL = MR0 A6,A5,A4,A2 (A12 in [3]); CWL = MR2 A5:A3.
    let m2 = word(&mut h, 2);
    let want_cl = (cl_code >> 3 & 1) << 7
        | (cl_code >> 2 & 1) << 6
        | (cl_code >> 1 & 1) << 5
        | (cl_code & 1) << 4;
    assert_eq!(m2 as u32 & 0xf0, want_cl, "CL {cl}");
    assert_eq!((m2 & 7) as u32, op[2] >> 3 & 7);
    // MPR3: RTT_NOM A10,A9,A8 / RTT_PARK A8:A6 / driver impedance A2:A1.
    let m3 = word(&mut h, 3);
    assert_eq!((m3 >> 5) as u32, op[1] >> 8 & 7);
    assert_eq!((m3 >> 2 & 7) as u32, op[5] >> 6 & 7);
    assert_eq!((m3 & 3) as u32, op[1] >> 1 & 3);
    assert_eq!(m3 >> 5, 3, "RTT_NOM = RZQ/6");
    h.assert_clean();
    // Temperature status with MR3 A5: 1X at <= 85 C.
    leave(&mut h);
    h.mrs_set(3, |op| op | 1 << 5);
    enter(&mut h, 2, 0);
    assert_eq!(word(&mut h, 0) >> 3 & 3, 1);
    // Page 3: MAC (MPR3[3:0]); MPR0-2 are vendor use.
    leave(&mut h);
    h.fs_mut().mpr.mac = 0b0101;
    enter(&mut h, 3, 0);
    assert_eq!(word(&mut h, 3), 0b0101);
    h.assert_clean();
}

fn word(h: &mut Harness, loc: u32) -> u8 {
    read_word(h, loc) as u8
}

/// One location read as a byte (serial UI0 = bit 7).
fn read_word(h: &mut Harness, loc: u32) -> u32 {
    let g = read(h, loc, 0);
    let mut v = 0;
    for (ui, b) in g.iter().enumerate() {
        assert_eq!(b.unk, 0, "UI{ui}");
        v |= (b.val & 1) << (7 - ui);
    }
    v
}

#[test]
fn page1_error_log_and_status() {
    let mut h = Harness::with_features(Width::X8, Density::Gb8, "DDR4-2400R");
    h.init(&MrSetup {
        bl: 0,
        ..MrSetup::default()
    });
    h.mrs_set(5, |op| set(op, 5, "C/A Parity Latency", 2));
    // Before any error the log bytes are unknown, the status bits are defined.
    enter(&mut h, 1, 0);
    let g = read(&mut h, 0, 0);
    assert!(g.iter().all(|b| b.unk == 0xff), "log not yet written: X");
    assert_eq!(read_word(&mut h, 3), (2 << 3), "CRC 0, parity 0, PL code 2");
    leave(&mut h);
    // An errant ACT BG1 BA2 row 0x1a5.
    h.tick_ex(
        Cmd::Act {
            bg: 1,
            ba: 2,
            row: 0x1a5,
        },
        Ex::bad_par(),
    );
    h.des_x(400);
    assert_eq!(h.rules(), [Rule::ca_parity_error].into());
    h.clear();
    enter(&mut h, 1, 0);
    let g = h.fs().parity.log().unwrap();
    assert_eq!(read_word(&mut h, 0), (g.a & 0xff), "MPR0 = A7:A0");
    assert_eq!(read_word(&mut h, 0), 0xa5);
    assert_eq!(read_word(&mut h, 1), 0x01, "A15:A8 of row 0x1a5");
    let m2 = read_word(&mut h, 2);
    assert_eq!(m2 >> 7 & 1, g.par as u32, "PAR");
    assert_eq!(m2 >> 6 & 1, 0, "ACT_n is low for an ACT");
    assert_eq!(m2 >> 4 & 1, 1, "BG0");
    assert_eq!(m2 >> 2 & 3, 2, "BA1:BA0 = 10");
    // MPR3: [6] CA parity error status.
    assert_eq!(read_word(&mut h, 3), 1 << 6 | 2 << 3);
    h.assert_clean();
}

#[test]
fn rules_and_ignored_commands() {
    // Usage rules (MPR(usage)): BC4 on the fly, A1:A0 != 0, BL8 with A2 = 1, parallel/staggered on pages 1-3.
    for (name, col) in [("a1a0", 1u32), ("a2 bl8", 4)] {
        let mut h = mpr_h(Width::X8, 0);
        enter(&mut h, 0, 0);
        h.tick_ex(mrd(0, col), Ex::default());
        h.des_x(30);
        assert_eq!(
            h.rules(),
            [Rule::mpr_usage].into(),
            "{name}\n{}",
            h.fmt_viol()
        );
    }
    let mut h = Harness::with_features(Width::X8, Density::Gb8, "DDR4-2400R");
    h.init(&MrSetup::default()); // BC4/BL8 on the fly
    enter(&mut h, 0, 0);
    h.tick_ex(
        Cmd::Rd {
            bg: 0,
            ba: 0,
            col: 0,
            ap: false,
            bc4: Some(true),
        },
        Ex::default(),
    );
    h.des_x(30);
    assert_eq!(h.rules(), [Rule::mpr_usage].into(), "BC4 on the fly");
    let mut h = mpr_h(Width::X8, 0);
    enter(&mut h, 1, 1);
    h.tick_ex(mrd(0, 0), Ex::default());
    h.des_x(30);
    assert_eq!(
        h.rules(),
        [Rule::mpr_usage].into(),
        "parallel format on page 1"
    );
    // Commands that are not allowed in MPR mode are STATE violations and are ignored.
    let mut h = mpr_h(Width::X8, 0);
    enter(&mut h, 0, 0);
    h.tick_ex(
        Cmd::Act {
            bg: 0,
            ba: 0,
            row: 1,
        },
        Ex::default(),
    );
    h.des_x(4);
    assert_eq!(h.rules(), [Rule::state].into());
    assert_eq!(
        h.dev.bank_state(0, 0),
        ddr4::BankState::Idle,
        "the ACT was ignored"
    );
    // 1x refresh only; 2x is not allowed (fixed 2x refresh via MR3 A8:A6 = 001 first).
    let mut h = mpr_h(Width::X8, 0);
    h.mrs_set(3, |op| set(op, 3, "Fine Granularity", 1));
    enter(&mut h, 0, 0);
    h.tick_ex(Cmd::Ref { bg0: false }, Ex::default());
    h.des_x(4);
    assert!(h.rules().contains(&Rule::mpr_usage), "{}", h.fmt_viol());
    // RDA behaves as RD (no bank is touched), DBI is ignored in MPR mode.
    let mut h = Harness::with_features(Width::X8, Density::Gb8, "DDR4-2400R");
    h.init(&MrSetup {
        bl: 0,
        read_dbi: true,
        cl: Some(19),
        ..MrSetup::default()
    });
    enter(&mut h, 0, 0);
    h.take_reads();
    let c = h.tick_ex(
        Cmd::Rd {
            bg: 0,
            ba: 0,
            col: 0,
            ap: true,
            bc4: None,
        },
        Ex::default(),
    );
    let rl = h.dev.latency().rl() as u64;
    h.until_x(c + rl + 12);
    let r = h.take_reads();
    assert_eq!(r.len(), 8);
    assert!(
        r.iter().all(|x| x.2.val == 0 && x.2.unk == 0),
        "DBI_n is not driven with data in MPR mode"
    );
    assert_eq!(r[0].1, Bits::known(0x00));
    assert_eq!(r[1].1, Bits::known(0xff), "no DBI inversion");
    h.assert_clean();
}

#[test]
fn refresh_in_mpr_mode() {
    let mut h = mpr_h(Width::X8, 0);
    enter(&mut h, 0, 0);
    let c = h.tick_ex(mrd(0, 0), Ex::default());
    let rl = h.dev.latency().rl() as u64;
    // Figure 25: REF (4 + 1) clocks after RL.
    h.at_cycle_x(c + rl + 5, Cmd::Ref { bg0: false }, Ex::default());
    h.des_x(h.dev.timings().trfc(1).nck as u64 + 2);
    h.assert_clean();
    // REF before the read completed is reported.
    let mut h = mpr_h(Width::X8, 0);
    enter(&mut h, 0, 0);
    let c = h.tick_ex(mrd(0, 0), Ex::default());
    h.at_cycle_x(c + rl + 4, Cmd::Ref { bg0: false }, Ex::default());
    h.des_x(h.dev.timings().trfc(1).nck as u64 + 2);
    assert_eq!(h.rules(), [Rule::state].into(), "{}", h.fmt_viol());
}
