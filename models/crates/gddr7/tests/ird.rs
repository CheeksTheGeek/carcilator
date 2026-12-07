// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! KAT-GDDR7 Info Read (JESD239F §6.6, Tables 76-87): every Info Register Address decoded at the pins. One bit per DQ[7:0], held for the whole
//! burst (+1 / -1 in PAM3, H / L in NRZ), DQ[9:8] and DQE drive +1 (PAM3); temperature code, maximum temperature log, the serial ID, the
//! density / vendor fields from the options and the "default RFU bits are 1" rule; back-to-back IRD to the same IRA.
#![allow(clippy::needless_range_loop)]

use gddr7::bench::*;
use gddr7::ca::*;
use gddr7::*;

fn up(twck: u32, opt: impl Fn(&mut Options)) -> (Bench, Lats) {
    let mut cfg = Config::new(twck, Density::Gb16).unwrap();
    opt(&mut cfg.options);
    let mut b = Bench::new(cfg);
    let l = Bench::default_lats(b.dev.timings());
    b.bring_up(&l, &[]);
    b.take_violations();
    (b, l)
}

/// IRD of `ira` at CK4 cycle `c`; the byte on DQ[7:0]. Every UI of the burst must carry the same byte; the other pins +1.
fn ird(b: &mut Bench, l: &Lats, c: i64, ira: u8, n: usize) -> u8 {
    b.col(c, ColCmd::Ird { ira });
    b.idle_to(c + (l.rl + l.dqerl) as i64 + 8);
    let ui = b.read_ui(c + l.rl as i64, n, l.dqerl as i64);
    let mut byte = 0u8;
    for p in 0..8 {
        let first = ui[0][p].unwrap_or_else(|| panic!("IRA {ira}: DQ{p} not driven"));
        for u in 0..n {
            assert_eq!(ui[u][p], Some(first), "IRA {ira}: DQ{p} changes within the burst (UI {u})");
        }
        match first {
            Level::P1 => byte |= 1 << p,
            Level::M1 => {}
            x => panic!("IRA {ira} DQ{p}: {x:?}"),
        }
    }
    for u in 0..n {
        for p in 8..11 {
            assert_eq!(ui[u][p], Some(Level::P1), "IRA {ira}: DQ{p} drives +1 during an IRD");
        }
    }
    byte
}

#[test]
fn every_ira_decodes_per_tables_76_to_87() {
    let (mut b, l) = up(250, |o| {
        o.revision_id = 0x5;
        o.manufacturer_id = 0x3;
        o.serial_id = 0x0807_0605_0403_0201;
        o.sleep_during_refresh = true;
        o.explicit_caparblk = true;
    });
    let mut c = b.cyc + 3;
    let mut get = |ira: u8| {
        let v = ird(&mut b, &l, c, ira, 16);
        c += 60;
        v
    };
    // Vendor ID1: revision [7:4], manufacturer [3:0]
    assert_eq!(get(0), 0x53);
    // Vendor ID2: PAM3 FIFO depth 8 (00B), NRZ depth same (0B), ECS UE count / column not supported (11B), 16 Gb channel density x 4 channels = 64 Gb (101B)
    assert_eq!(get(1), 0b0001_1101);
    // Vendor ID3
    assert_eq!(get(2), 0b1101_0010, "ERR offset 1, CTLE 1, DQE_HZ 0, DCC 1, 32-bit scramble 0, ECC_ENG_CE 0, DFE 1, SEV2ERR 0");
    // Vendor ID4: DPP 1, TS range 1, half-CK4 ERR training not implemented 1, ECC_ENG_2CH 1, explicit CAPARBLK_LAT 10B, CSP feedback 0, BRC 2/3/4 1
    assert_eq!(get(3), 0b1111_1001);
    // refresh management: ARFM not supported, RFM required, RAADEC 1.0 x, RAAMMT 6 x, RAAIMT 16 (the generic device, defined here)
    assert_eq!(get(4), 0x40);
    for ira in 5..=7 {
        assert_eq!(get(ira), 0b1100_0000, "IRA {ira}: RFU[7:6] = 11B");
    }
    for ira in 8..=14 {
        assert_eq!(get(ira), 0xff, "IRA {ira} RFU");
    }
    assert_eq!(get(15), 0x7f, "write DPP parity error flag 0, RFU 1");
    // temperature 40 C: code (40 + 40) / 2 = 40; no ECS error flag
    assert_eq!(get(16), 40);
    for ira in 18..=22 {
        assert_eq!(get(ira), 0, "IRA {ira}: nothing logged");
    }
    assert_eq!(get(23), 0xff, "UE column address not supported: 11111111B");
    assert_eq!(get(24), 0x1f, "no flags, RFU 1, UE count not supported: 1111B");
    assert_eq!(get(25), 0);
    assert_eq!(get(26), 0);
    for ira in 27..=31 {
        assert_eq!(get(ira), 0xff);
    }
    for k in 0..8u8 {
        assert_eq!(get(32 + k), k + 1, "serial ID byte {k}");
    }
    for ira in 40..=42 {
        assert_eq!(get(ira), 0, "CAOSC count not modelled");
    }
    // Vendor ID5: RFU 1111B, extended WRCRC2ERR coding off (1), extended RTPSB off (1), sleep during refresh supported (0B), CMDS supported (0B)
    assert_eq!(get(43), 0b1111_1100);
    for ira in 44..=95 {
        assert_eq!(get(ira), 0xff, "IRA {ira} RFU");
    }
    for ira in 96..=127 {
        assert_eq!(get(ira), 0, "vendor specific");
    }
    let v = b.take_violations();
    assert!(v.is_empty(), "{:?}", v.iter().map(|x| x.to_string()).collect::<Vec<_>>());
}

#[test]
fn density_follows_the_channel_density_and_channel_count() {
    for (d, ch, code) in [(Density::Gb4, 4u8, 1u8), (Density::Gb6, 4, 2), (Density::Gb8, 4, 3), (Density::Gb12, 4, 4), (Density::Gb16, 4, 5), (Density::Gb8, 2, 1), (Density::Gb16, 2, 3), (Density::Gb32, 2, 5)] {
        let mut cfg = Config::new(250, d).unwrap();
        cfg.options.channels = ch;
        let mut b = Bench::new(cfg);
        let l = Bench::default_lats(b.dev.timings());
        b.bring_up(&l, &[]);
        let c = b.cyc + 3;
        assert_eq!(ird(&mut b, &l, c, 1, 16) & 7, code, "{d:?} x {ch}");
    }
}

#[test]
fn temperature_code_and_maximum_log() {
    let (mut b, l) = up(250, |o| o.temp_c = 0);
    let mut c = b.cyc + 3;
    // 0 C = code 20 (Table 84)
    assert_eq!(ird(&mut b, &l, c, 16, 16), 20);
    c += 60;
    for (t, code) in [(-40, 0u8), (-39, 0), (-38, 1), (10, 25), (119, 79), (120, 80), (125, 80), (-60, 0)] {
        b.dev.set_temperature_c(t);
        assert_eq!(ird(&mut b, &l, c, 16, 16), code, "{t} C");
        c += 60;
    }
    // the maximum temperature log: the highest code seen since the last IRA 17 readout, RFU bit 7 = 1, reset by the readout
    assert_eq!(ird(&mut b, &l, c, 17, 16), 0x80 | 80, "the log kept the hottest sample (125 C saturates at code 80)");
    c += 60;
    b.dev.set_temperature_c(60);
    b.dev.set_temperature_c(30);
    assert_eq!(ird(&mut b, &l, c, 17, 16), 0x80 | 50);
    c += 60;
    assert_eq!(ird(&mut b, &l, c, 17, 16), 0x80 | 35, "after the readout the log restarts at the current temperature");
    let v = b.take_violations();
    assert!(v.is_empty(), "{:?}", v.iter().map(|x| x.to_string()).collect::<Vec<_>>());
}

#[test]
fn nrz_info_read_holds_the_byte_for_32_beats() {
    let (mut b, l) = up(500, |o| o.serial_id = 0xa5);
    let c = b.cyc + 3;
    b.row(c, RowCmd::Mrs { mr: 0, op: 0 });
    b.nop_frames(12);
    b.take_violations();
    let c = b.cyc + 3;
    assert_eq!(ird(&mut b, &l, c, 32, 32), 0xa5);
}

#[test]
fn back_to_back_ird_same_ira_uses_tird2irdsa() {
    for (ira, sa) in [(1u8, true), (43, true), (33, true), (16, false), (96, false)] {
        for gap_delta in [-1i64, 0] {
            let (mut b, l) = up(250, |_| {});
            let tm = b.dev.timings().clone();
            let c = b.cyc + 3;
            b.col(c, ColCmd::Ird { ira });
            let lim = if sa { 2 } else { tm.tird2ird };
            if lim + gap_delta < 2 {
                continue; // one nCK4 early would overlap the first IRD on the CA bus
            }
            b.col(c + lim + gap_delta, ColCmd::Ird { ira });
            b.nop_frames(4);
            let v: Vec<Rule> = b.take_violations().iter().map(|v| v.rule).collect();
            let want = if sa { Rule::tIRD2IRDSA } else { Rule::tIRD2IRD };
            let _ = &l;
            if gap_delta == 0 {
                assert!(!v.contains(&Rule::tIRD2IRDSA) && !v.contains(&Rule::tIRD2IRD), "IRA {ira}: {v:?}");
            } else {
                assert!(v.contains(&want), "IRA {ira} one early: {v:?}");
            }
        }
    }
}
