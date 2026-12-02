// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! ECC engine test mode (JESD239F §7.3, Tables 114-117): MR30 OP0 / OP1 / OP[7:2], the WR error vector, the RD outcome (corrected data, NE / CE / UE severity), the
//! rules of the mode (only WR / RD / MRS, a single WR then a single RD at the same address) and the prerequisites of the entry.
#![allow(clippy::needless_range_loop)]

use gddr7::bench::*;
use gddr7::ca::*;
use gddr7::pam3::*;
use gddr7::*;

fn up(feat: &str) -> (Bench, Lats) {
    let mut cfg = Config::new(143, Density::Gb16).unwrap();
    cfg.options.feat = gddr7::mgmt::Feat::parse(feat).unwrap();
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

/// Severity on (MR0 OP9) with PAM3 on and no poison: the prerequisite of the mode.
fn sev_on(b: &mut Bench) {
    mrs(b, 0, (1 << 8) | (1 << 9));
}

/// WR of the error vector `v` and RD of the same address; returns the decoded read.
fn wr_rd(b: &mut Bench, l: &Lats, bank: u8, col: u8, v: [u32; 8], rd_col: u8) -> Rx {
    let tm = b.dev.timings().clone();
    let cw = b.cyc + 3;
    b.col(cw, ColCmd::Wr { bank, col, ap: false });
    b.plan_pam3(cw + l.wl as i64, &encode_pam3(&v, Md::default(), false));
    let cr = cw + l.wl as i64 + 2 + tm.twtrsb + 4;
    b.col(cr, ColCmd::Rd { bank, col: rd_col, ap: false });
    b.idle_to(cr + (l.rl + l.dqerl) as i64 + 6);
    b.read_pam3(cr + l.rl as i64, l.dqerl as i64).expect("driven")
}

fn bit(i: usize) -> [u32; 8] {
    let mut v = [0u32; 8];
    v[i / 32] |= 1 << (i % 32);
    v
}

fn inv(v: [u32; 8]) -> [u32; 8] {
    v.map(|x| !x)
}

#[test]
fn engine_outcomes_follow_tables_116_and_117() {
    let (mut b, l) = up("");
    sev_on(&mut b);
    // CW0: 1 = error bit. No error: NE
    mrs(&mut b, 30, 1);
    let rx = wr_rd(&mut b, &l, 2, 3, [0; 8], 3);
    assert_eq!((rx.data, rx.md), ([0; 8], Some(Md::default())));
    // one data bit error: corrected (data = code word), CE = trit 0 (IRA 2 DQ2 = 0B)
    let rx = wr_rd(&mut b, &l, 2, 3, bit(77), 3);
    assert_eq!(rx.data, [0; 8]);
    assert_eq!(rx.md, Some(Md { sev: false, psn: true }));
    // two data bit errors: UE, the input pattern comes back
    let mut v = bit(0);
    v[3] |= 4;
    let rx = wr_rd(&mut b, &l, 2, 3, v, 3);
    assert_eq!(rx.data, v);
    assert_eq!(rx.md, Some(Md { sev: true, psn: false }));
    // CW0 with a parity bit error and a clean vector: CE; with a data error as well: UE
    mrs(&mut b, 30, 1 | (0b01_0101 << 2));
    let rx = wr_rd(&mut b, &l, 4, 0, [0; 8], 0);
    assert_eq!((rx.data, rx.md), ([0; 8], Some(Md { sev: false, psn: true })));
    let rx = wr_rd(&mut b, &l, 4, 0, bit(255), 0);
    assert_eq!((rx.data, rx.md), (bit(255), Some(Md { sev: true, psn: false })));
    // CW1: 0 = error bit
    mrs(&mut b, 30, 1 | 2);
    let rx = wr_rd(&mut b, &l, 5, 9, [u32::MAX; 8], 9);
    assert_eq!((rx.data, rx.md), ([u32::MAX; 8], Some(Md::default())));
    let rx = wr_rd(&mut b, &l, 5, 9, inv(bit(130)), 9);
    assert_eq!(rx.data, [u32::MAX; 8]);
    assert_eq!(rx.md, Some(Md { sev: false, psn: true }));
    let mut v = inv(bit(1));
    v[7] &= !0x8000_0000;
    let rx = wr_rd(&mut b, &l, 5, 9, v, 9);
    assert_eq!((rx.data, rx.md), (v, Some(Md { sev: true, psn: false })));
    mrs(&mut b, 30, 0);
    assert!(rules(&mut b).is_empty());
}

#[test]
fn a_device_without_the_optional_ce_trit_reports_ce_as_plus_one() {
    let (mut b, l) = up("ecc_eng_ce=0");
    assert_eq!(b.dev.ird_byte(2) & 4, 4, "IRA 2 DQ2 = 1B");
    sev_on(&mut b);
    mrs(&mut b, 30, 1);
    let rx = wr_rd(&mut b, &l, 2, 3, bit(5), 3);
    assert_eq!((rx.data, rx.md), ([0; 8], Some(Md::default())), "CE reads as +1 (Table 116)");
}

#[test]
fn the_core_is_not_accessed() {
    let (mut b, l) = up("");
    sev_on(&mut b);
    b.dev.memory_mut().load(2, 0, 3, [0x5555_5555; 8]);
    mrs(&mut b, 30, 1);
    let _ = wr_rd(&mut b, &l, 2, 3, bit(1), 3);
    mrs(&mut b, 30, 0);
    assert_eq!(b.dev.memory().get(2, 0, 3).data, [0x5555_5555; 8]);
    assert!(rules(&mut b).is_empty());
}

#[test]
fn only_wr_rd_and_mrs_and_a_single_wr_then_a_single_rd_at_one_address() {
    let (mut b, l) = up("");
    sev_on(&mut b);
    mrs(&mut b, 30, 1);
    // an ACT is not a legal command
    let c = b.cyc + 3;
    b.row(c, RowCmd::Act { bank: 1, row: 1 });
    b.idle_to(c + 40);
    assert_eq!(rules(&mut b), vec![Rule::ecctm_cmd]);
    // the RD of another column than the WR
    let rx = wr_rd(&mut b, &l, 2, 3, [0; 8], 4);
    let v = rules(&mut b);
    assert_eq!(v, vec![Rule::ecctm_addr]);
    let _ = rx;
    // a RD without a WR
    let cr = b.cyc + 3;
    b.col(cr, ColCmd::Rd { bank: 2, col: 3, ap: false });
    b.idle_to(cr + (l.rl + l.dqerl) as i64 + 6);
    assert_eq!(rules(&mut b), vec![Rule::ecctm_seq]);
    // two WR in a row
    let tm = b.dev.timings().clone();
    let cw = b.cyc + 3;
    b.col(cw, ColCmd::Wr { bank: 2, col: 3, ap: false });
    b.plan_pam3(cw + l.wl as i64, &encode_pam3(&[0; 8], Md::default(), false));
    let cw2 = cw + 4 + tm.twtrsb;
    b.col(cw2, ColCmd::Wr { bank: 2, col: 3, ap: false });
    b.plan_pam3(cw2 + l.wl as i64, &encode_pam3(&[0; 8], Md::default(), false));
    b.idle_to(cw2 + l.wl as i64 + 8);
    assert!(rules(&mut b).contains(&Rule::ecctm_seq));
}

#[test]
fn entry_prerequisites_and_the_rfu_parity_select() {
    // Severity off
    let (mut b, _) = up("");
    mrs(&mut b, 30, 1);
    assert!(rules(&mut b).contains(&Rule::mr_combination));
    // RFU ECC_PAR_SEL 10 XXXXB
    let (mut b, _) = up("");
    sev_on(&mut b);
    mrs(&mut b, 30, 1 | (0b10_0000 << 2));
    assert!(rules(&mut b).contains(&Rule::mr_reserved));
    // legal entry
    let (mut b, _) = up("");
    sev_on(&mut b);
    mrs(&mut b, 30, 1 | (0b01_1111 << 2));
    assert!(rules(&mut b).is_empty());
}
