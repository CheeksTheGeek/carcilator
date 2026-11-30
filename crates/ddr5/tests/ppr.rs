// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! PPR-DDR5: hard and soft post package repair (JESD79-5 2020 Jul 4.29) at the pins: the repair map, the resources of MR54-MR57,
//! the data effects of Table 343, REF handling. The sequence rules are in chk_cases/ppr.rs.
mod common;
use common::*;
use ddr5::bench::Bench;
use ddr5::command as c;
use ddr5::Width;

fn pat(base: u16) -> Vec<u16> {
    (0..16).map(|i| base + i as u16).collect()
}

fn wr_row(b: &mut Bench, bk: ddr5::BankAddr, row: u32, base: u16) {
    let c0 = b.cyc;
    b.act(bk, row);
    let k = b.dev.nck("tRCD");
    gap(b, c0, k);
    b.wr(bk, 0, false, false, false, &pat(base), None);
    b.idle(b.dev.wl() + 8 + b.dev.nck("tWR") + 6);
    b.pre(bk);
    b.idle(b.dev.nck("tRP") + 2);
}

fn rd_row(b: &mut Bench, bk: ddr5::BankAddr, row: u32) -> Vec<(u32, u32)> {
    b.act(bk, row);
    b.idle(b.dev.nck("tRCD") + 2);
    let u = read_uis(b, bk, 0, false, 16);
    b.idle(20);
    b.pre(bk);
    b.idle(b.dev.nck("tRP") + 2);
    u.iter().map(|x| (x.0, x.1)).collect()
}

fn known(base: u16) -> Vec<(u32, u32)> {
    pat(base).iter().map(|&x| (x as u32, 0)).collect()
}

/// A complete PPR sequence of `hard` (hPPR, WRA) or soft (sPPR, WR) kind to (`bk`, `row`), with the wait for the next valid command.
fn do_ppr(b: &mut Bench, hard: bool, bk: ddr5::BankAddr, row: u32, select: bool) {
    ppr_enter(b, if hard { 1 } else { 2 });
    let w = ppr_write(b, bk, row, hard, select);
    let n = if hard { ck_ps(b, b.dev.tm.min("tPGMa").ps / PPR_DIV) } else { b.dev.wl() + 8 + b.dev.nck("tWR") };
    gap(b, w, n);
    let p = b.cyc;
    b.pre(bk);
    let k = b.dev.nck("tRP");
    gap(b, p, k);
    let x = b.cyc;
    b.mrw(23, 0);
    let k = if hard { ck_ps(b, 50_000_000) } else { b.dev.nck("tMRD") };
    gap(b, x, k + 2);
    b.log.clear();
}

#[test]
fn guard_key_table_340() {
    assert_eq!(ddr5::ppr::GUARD_KEYS, [0b1100_1111, 0b0111_0011, 0b1011_1011, 0b0011_1011]);
}

#[test]
fn hard_repair_remaps_the_row_loses_the_array_and_uses_up_the_resource() {
    let mut b = ready_opt(x8(), ppr_opts());
    let bk = bank(0, 0);
    wr_row(&mut b, bk, 0x55, 0x10);
    wr_row(&mut b, bank(1, 1), 7, 0x70);
    assert_eq!(mr_read(&mut b, 54), 0xff, "all eight BG0/BG1 resources are available");
    assert_eq!(rd_row(&mut b, bk, 0x55), known(0x10));
    do_ppr(&mut b, true, bk, 0x55, true);
    assert_eq!(mr_read(&mut b, 54), 0xfe, "BG0 bank 0 resource consumed");
    assert_eq!(mr_read(&mut b, 55), 0xff);
    // Table 343: a hard repair does not retain the array (conservative: everything reads unknown, defined here)
    assert!(rd_row(&mut b, bank(1, 1), 7).iter().all(|&(_, x)| x == 0xff));
    // the repaired row works as a normal row
    wr_row(&mut b, bk, 0x55, 0x90);
    assert_eq!(rd_row(&mut b, bk, 0x55), known(0x90));
    // a second hPPR of the same bank has no resource left: the sequence is ignored (data of another row of the bank survives)
    wr_row(&mut b, bk, 0x66, 0x20);
    do_ppr(&mut b, true, bk, 0x66, true);
    assert_eq!(mr_read(&mut b, 54), 0xfe);
    assert_eq!(rd_row(&mut b, bk, 0x66), known(0x20), "ignored: no array loss");
    assert_eq!(rd_row(&mut b, bk, 0x55), known(0x90));
    let v = b.dev.take_violations();
    assert!(v.is_empty(), "{}", dump(&v));
}

#[test]
fn a_device_that_is_not_selected_does_not_repair() {
    let mut b = ready_opt(x8(), ppr_opts());
    let bk = bank(0, 0);
    wr_row(&mut b, bk, 0x55, 0x10);
    do_ppr(&mut b, true, bk, 0x55, false); // all DQ high: another device is being repaired (4.29.1.1 step 7)
    assert_eq!(mr_read(&mut b, 54), 0xff);
    assert_eq!(rd_row(&mut b, bk, 0x55), known(0x10), "the data is retained");
    let v = b.dev.take_violations();
    assert!(v.is_empty(), "{}", dump(&v));
}

#[test]
fn soft_repair_swaps_one_row_per_bank_group_and_keeps_the_rest() {
    let mut b = ready_opt(x8(), ppr_opts());
    let bk = bank(0, 0);
    wr_row(&mut b, bk, 0x55, 0x10);
    wr_row(&mut b, bk, 0x77, 0x30);
    wr_row(&mut b, bank(0, 1), 0x33, 0x50);
    do_ppr(&mut b, false, bk, 0x55, true);
    assert_eq!(mr_read(&mut b, 54), 0xff, "sPPR does not use the permanent resource");
    // the soft-repaired row is a fresh (unknown) spare row, other rows keep their data (Table 343)
    assert!(rd_row(&mut b, bk, 0x55).iter().all(|&(_, x)| x == 0xff));
    assert_eq!(rd_row(&mut b, bk, 0x77), known(0x30));
    wr_row(&mut b, bk, 0x55, 0xa0);
    assert_eq!(rd_row(&mut b, bk, 0x55), known(0xa0));
    // a second sPPR in the same bank group (bank 1, row 0x33) replaces the earlier one: row 0x55 reverts to its original data
    do_ppr(&mut b, false, bank(0, 1), 0x33, true);
    assert_eq!(rd_row(&mut b, bk, 0x55), known(0x10), "the first soft repair was replaced");
    assert!(rd_row(&mut b, bank(0, 1), 0x33).iter().all(|&(_, x)| x == 0xff));
    let v = b.dev.take_violations();
    assert!(v.is_empty(), "{}", dump(&v));
}

#[test]
fn soft_repair_needs_the_hard_resource_of_the_bank() {
    let mut b = ready_opt(x8(), ppr_opts());
    let bk = bank(0, 0);
    do_ppr(&mut b, true, bk, 0x55, true); // uses the resource
    wr_row(&mut b, bk, 0x99, 0x40);
    do_ppr(&mut b, false, bk, 0x99, true);
    assert_eq!(rd_row(&mut b, bk, 0x99), known(0x40), "no resource: the sPPR sequence is ignored, the data stays");
    // and hPPR may not be entered while an sPPR repair is outstanding (4.29.2)
    let mut b = ready_opt(x8(), ppr_opts());
    do_ppr(&mut b, false, bank(1, 0), 0x12, true);
    b.mrw(23, 1);
    b.idle(60);
    let v = b.dev.take_violations();
    assert!(v.len() == 1 && v[0].rule == ddr5::Rule::ppr_entry, "{}", dump(&v));
}

#[test]
fn refresh_is_ignored_in_hppr_mode_without_a_violation() {
    let mut b = ready_opt(x8(), ppr_opts());
    ppr_enter(&mut b, 1);
    let w = ppr_write(&mut b, bank(0, 0), 0x55, true, true);
    gap(&mut b, w, 40);
    b.cmd1(c::enc_refab(false, true)); // with the fail row open: allowed in hPPR mode (4.29.1.1), the DRAM may ignore it
    b.idle(b.dev.nck("tRFC1") + 4);
    let n = ck_ps(&b, b.dev.tm.min("tPGMa").ps / PPR_DIV);
    gap(&mut b, w, n);
    b.pre(bank(0, 0));
    let v = finish(b);
    assert!(v.is_empty(), "{}", dump(&v));
}

#[test]
fn a_hard_repair_survives_reset_n_a_soft_repair_does_not() {
    // 4.29.2 Table 343: soft repair is erased by a RESET, hard repair is permanent. Move the device into a new bench and power it up again.
    let opt = ddr5::Options { init_div: 1000, ppr_div: PPR_DIV, ..ddr5::Options::default() };
    let mut b = ready_opt(x8(), ppr_opts());
    do_ppr(&mut b, true, bank(0, 0), 0x55, true);
    wr_row(&mut b, bank(0, 0), 0x55, 0x90); // the spare row of the hard repair
    wr_row(&mut b, bank(1, 1), 0x33, 0x40); // the original row 0x33
    do_ppr(&mut b, false, bank(1, 1), 0x33, true);
    wr_row(&mut b, bank(1, 1), 0x33, 0xa0); // the soft spare
    assert_eq!(rd_row(&mut b, bank(1, 1), 0x33), known(0xa0));
    let dev = b.dev;
    let mut b2 = Bench::with_options(x8(), opt);
    b2.dev = dev;
    b2.power_up();
    assert_eq!(mr_read(&mut b2, 54), 0xfe, "the hPPR resource stays used");
    assert_eq!(rd_row(&mut b2, bank(0, 0), 0x55), known(0x90), "the hard-repaired row is still served by its spare row");
    assert_eq!(rd_row(&mut b2, bank(1, 1), 0x33), known(0x40), "the soft repair is gone: the original row is back");
}

#[test]
fn hppr_resource_registers_follow_the_geometry() {
    // 16 Gb x8: 8 bank groups x 4 banks = 4 registers of 8; x16: 4 bank groups; 8 Gb: 2 banks per group (Tables 127-130 notes 1, 2)
    let mut b = ready(x8());
    assert_eq!([54, 55, 56, 57].map(|m| mr_read(&mut b, m)), [0xff; 4]);
    let mut b = ready(cfg(Width::X16, 4800, 'B'));
    assert_eq!([54, 55, 56, 57].map(|m| mr_read(&mut b, m)), [0xff, 0xff, 0, 0]);
    let mut b = ready(ddr5::Config::new(Width::X8, 8, 4800, 'B').unwrap());
    assert_eq!([54, 55, 56, 57].map(|m| mr_read(&mut b, m)), [0x33; 4]);
    // MR54..57 are read only, MR24 is write only (reads 0)
    b.mrw(54, 0);
    b.idle(60);
    assert!(b.dev.take_violations().iter().all(|v| v.rule == ddr5::Rule::mr_reserved));
    assert_eq!(mr_read(&mut b, 24), 0);
}
