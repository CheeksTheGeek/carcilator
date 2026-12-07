// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Data Path Protection (JESD239F §7.8, Tables 129-133, IRA 3 DQ7, IRA 15 DQ7, MR8 OP8, MR5 OP11): the coding of the parity bit, severity and poison in PAM3 and NRZ,
//! the write parity check with its ERR report and flag, the test mode and the support / combination rules.
#![allow(clippy::needless_range_loop)]

use gddr7::bench::*;
use gddr7::ca::*;
use gddr7::mgmt::Feat;
use gddr7::pam3::*;
use gddr7::*;

fn data(seed: u32) -> [u32; 8] {
    std::array::from_fn(|i| seed.wrapping_mul(0x9e37_79b9).rotate_left(i as u32 * 3).wrapping_add(i as u32))
}

#[test]
fn table_130_the_metadata_symbol_and_the_parity_bit() {
    assert_eq!(enc2b1s_dpp(true, false), Level::M1);
    assert_eq!(enc2b1s_dpp(true, true), Level::M1, "severity prevails over the parity bit");
    assert_eq!(enc2b1s_dpp(false, true), Level::Z0);
    assert_eq!(enc2b1s_dpp(false, false), Level::P1);
    for (sev, par) in [(true, false), (false, true), (false, false)] {
        assert_eq!(dec2b1s_dpp(enc2b1s_dpp(sev, par)), Some((sev, par)));
    }
}

#[test]
fn pam3_burst_round_trip_with_parity_and_poison() {
    for crc in [false, true] {
        let d = data(5);
        let w = encode_pam3_dpp(&d, false, false, None, crc);
        let r = decode_pam3_dpp(&w);
        assert_eq!(r.rx.data, d);
        assert!(!r.psn && r.sev == Some(false) && r.parity == Some(dpp_parity(&d, false, true)));
        assert_eq!(r.rx.crc_ok(), crc);
        // poison: the 3 remainder bits are replaced by 000B, the remainder pair is the invalid state (Z0, Z0), parity covers the poison bit
        let w = encode_pam3_dpp(&d, false, true, None, crc);
        let r = decode_pam3_dpp(&w);
        assert!(r.psn);
        assert!(r.rx.data_ok, "the poison pair is not a decoding error in DPP mode");
        assert_eq!(r.parity, Some(dpp_parity(&d, true, true)));
        assert_eq!(r.rx.crc_ok(), crc, "the CRC covers the poison pair as transmitted");
        // the parity bit changes with the poison bit
        assert_ne!(dpp_parity(&d, true, true), dpp_parity(&d, false, true) ^ false, "the parity includes the poison bit and the zeroed remainder");
    }
}

#[test]
fn nrz_dqe_beats_follow_table_133() {
    let d = data(9);
    for (sev, par, psn, want) in [
        (false, false, false, [true, true, true]),
        (false, false, true, [true, true, false]),
        (false, true, false, [true, false, true]),
        (false, true, true, [true, false, false]),
        (true, false, false, [false, true, true]),
    ] {
        let w = encode_nrz_dpp(&d, sev, psn, Some(par), true);
        assert_eq!([w.dqe[0].bit().unwrap(), w.dqe[1].bit().unwrap(), w.dqe[2].bit().unwrap()], want, "SEV {sev} parity {par} PSN {psn}: beats 0 (SEV), 1 (DPP), 2 (PSN)");
        let r = decode_nrz_dpp(&w);
        assert_eq!((r.sev, r.parity, r.psn), (Some(sev), Some(par), Some(psn)));
        assert!(r.rx.crc_ok(), "the CRC includes the PSN beat as input 161");
        for b in 3..8 {
            assert_eq!(w.dqe[b], Level::P1, "beats 3 - 7 stay +1");
        }
    }
}

fn up(feat: &str) -> (Bench, Lats) {
    let mut cfg = Config::new(143, Density::Gb16).unwrap();
    cfg.options.feat = Feat::parse(feat).unwrap();
    let mut b = Bench::new(cfg);
    let l = Bench::default_lats(b.dev.timings());
    b.bring_up(&l, &[]);
    b.take_violations();
    (b, l)
}

fn mrs(b: &mut Bench, mr: u8, op: u16) {
    let c = b.cyc + 3;
    b.row(c, RowCmd::Mrs { mr, op });
    b.idle_to(c + b.dev.timings().tmod + 2);
}

fn rules(b: &mut Bench) -> Vec<Rule> {
    b.take_violations().iter().map(|v| v.rule).collect()
}

/// WR then RD of bank 3 column 5 in DPP mode; returns the decoded read and whether ERR showed 0 at WRCRC2ERR.
fn wr_rd(b: &mut Bench, l: &Lats, w: &Pam3Wire) -> (RxDpp, bool) {
    let tm = b.dev.timings().clone();
    let c = b.cyc + 3;
    b.row(c, RowCmd::Act { bank: 3, row: 7 });
    let cw = c + tm.trcdwr + 2;
    b.col(cw, ColCmd::Wr { bank: 3, col: 5, ap: false });
    b.plan_pam3(cw + l.wl as i64, w);
    let cr = cw + l.wl as i64 + 2 + tm.twtrsb + 4;
    b.col(cr, ColCmd::Rd { bank: 3, col: 5, ap: false });
    b.idle_to(cr + (l.rl + l.dqerl) as i64 + 6);
    let err0 = (8 * cw..8 * (cw + 60)).any(|hh| b.err_at(hh) == Some(Level::Z0));
    let ui = b.read_ui(cr + l.rl as i64, PAM3_UI, l.dqerl as i64);
    let cp = b.cyc + 3;
    b.row(cp, RowCmd::Preab);
    b.idle_to(cp + tm.trp + 4);
    let mut wire: Pam3Wire = [[Level::X; PAM3_UI]; 11];
    for u in 0..PAM3_UI {
        for p in 0..11 {
            wire[p][u] = ui[u][p].unwrap_or(Level::X);
        }
    }
    (decode_pam3_dpp(&wire), err0)
}

#[test]
fn write_parity_is_checked_reported_and_flagged() {
    let (mut b, l) = up("dpp=1");
    assert_eq!(b.dev.ird_byte(3) & 0x80, 0, "IRA 3 DQ7 = 0B: DPP supported");
    mrs(&mut b, 0, (1 << 8) | (1 << 9) | (1 << 10) | (1 << 3) | (1 << 4)); // PAM3, Severity, Poison, RDCRC, WRCRC
    mrs(&mut b, 8, 1 << 8);
    assert!(rules(&mut b).is_empty());
    // a correct write and its read-back: data, parity, no ERR, flag clear
    let d = data(21);
    let (r, err0) = wr_rd(&mut b, &l, &encode_pam3_dpp(&d, false, false, None, true));
    assert_eq!(r.rx.data, d);
    assert_eq!(r.parity, Some(dpp_parity(&d, false, true)));
    assert!(!err0);
    assert_eq!(b.dev.ird_byte(15), 0x7f);
    assert!(rules(&mut b).is_empty());
    // a write with the wrong parity: ERR 0 after WRCRC2ERR, IRA 15 DQ7 = 1 until read, the data is dropped
    let (_, err0) = wr_rd(&mut b, &l, &encode_pam3_dpp(&d, false, false, Some(!dpp_parity(&d, false, true)), true));
    assert!(err0, "ERR shows 0 for a write DPP parity error");
    assert_eq!(rules(&mut b), vec![Rule::dpp_error]);
    assert_eq!(b.dev.ird_byte(15), 0xff);
    assert_eq!(b.dev.ird_byte(15), 0x7f, "the read-out clears the flag");
    // poison through the remainder pair
    let (r, _) = wr_rd(&mut b, &l, &encode_pam3_dpp(&d, false, true, None, true));
    assert!(r.psn, "poison is read back");
    assert!(rules(&mut b).is_empty());
}

#[test]
fn test_mode_inverts_the_read_parity_and_combinations_are_checked() {
    let (mut b, l) = up("dpp=1");
    mrs(&mut b, 0, (1 << 8) | (1 << 9) | (1 << 3) | (1 << 4));
    mrs(&mut b, 8, 1 << 8);
    mrs(&mut b, 5, 1 << 11);
    assert!(rules(&mut b).is_empty());
    let d = data(3);
    let (r, _) = wr_rd(&mut b, &l, &encode_pam3_dpp(&d, false, false, None, true));
    assert_eq!(r.parity, Some(!dpp_parity(&d, false, true)), "DPP test mode: the parity bit is returned inverted");
    // DPP test mode without DPP
    let (mut b, _) = up("dpp=1");
    mrs(&mut b, 5, 1 << 11);
    assert!(rules(&mut b).contains(&Rule::mr_combination));
    // DPP on a device without it
    let (mut b, _) = up("");
    assert_eq!(b.dev.ird_byte(3) & 0x80, 0x80);
    mrs(&mut b, 8, 1 << 8);
    assert!(rules(&mut b).contains(&Rule::mr_combination));
}

#[test]
fn severity_prevails_over_the_parity_bit_on_a_read() {
    let (mut b, l) = up("dpp=1");
    mrs(&mut b, 0, (1 << 8) | (1 << 9) | (1 << 3) | (1 << 4));
    mrs(&mut b, 8, 1 << 8);
    b.dev.memory_mut().load(3, 7, 5, data(8));
    b.dev.memory_mut().inject(3, 7, 5, 2);
    let tm = b.dev.timings().clone();
    let c = b.cyc + 3;
    b.row(c, RowCmd::Act { bank: 3, row: 7 });
    let cr = c + tm.trcdrd + 2;
    b.col(cr, ColCmd::Rd { bank: 3, col: 5, ap: false });
    b.idle_to(cr + (l.rl + l.dqerl) as i64 + 6);
    let ui = b.read_ui(cr + l.rl as i64, PAM3_UI, l.dqerl as i64);
    assert_eq!(ui[0][10], Some(Level::M1), "SEV: -1 in the metadata symbol");
}
