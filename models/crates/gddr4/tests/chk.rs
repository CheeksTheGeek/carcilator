// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHK-GDDR4 (part 1): for every command-sequencing rule a negative test (violate the limit by one clock: exactly that rule is reported)
//! and a positive test at exactly the limit (nothing is reported). The boundary is taken from `Device::timings()` (the pristine limits).
mod common;
use common::*;
use gddr4::{Bits, CaFrame, Cmd, Rule};

#[test]
fn chk_trcdrd() {
    bnd(Rule::tRCDRD, |d| {
        let (mut b, c) = ready();
        let t = tm(&b);
        b.act(c, 0, 5);
        b.rd(cy(c + t.trcdrd as u64, d), 0, 8, false);
        b.run_cycles(c + t.trcdrd as u64 + 50);
        b
    });
}

#[test]
fn chk_trcdwr() {
    bnd(Rule::tRCDWR, |d| {
        let (mut b, c) = ready();
        let t = tm(&b);
        b.act(c, 0, 5);
        b.write(cy(c + t.trcdwr as u64, d), 0, 8, false, &DATA);
        b.run_cycles(c + t.trcdwr as u64 + 20);
        b
    });
}

#[test]
fn chk_trp() {
    bnd(Rule::tRP, |d| {
        let (mut b, c) = ready();
        let t = tm(&b);
        b.act(c, 0, 1);
        b.pre(c + 60, 0);
        b.act(cy(c + 60 + t.trp as u64, d), 0, 2);
        b.run_cycles(c + 60 + t.trp as u64 + 4);
        b
    });
}

#[test]
fn chk_tras() {
    bnd(Rule::tRAS, |d| {
        let (mut b, c) = ready();
        let t = tm(&b);
        b.act(c, 0, 1);
        b.pre(cy(c + t.tras as u64, d), 0);
        b.run_cycles(c + t.tras as u64 + 4);
        b
    });
}

#[test]
fn chk_trc() {
    bnd(Rule::tRC, |d| {
        let (mut b, c) = ready();
        let t = tm(&b);
        b.act(c, 0, 1);
        b.pre(c + t.tras as u64, 0);
        b.act(cy(c + t.trc as u64, d), 0, 2);
        b.run_cycles(c + t.trc as u64 + 4);
        b
    });
}

#[test]
fn chk_trrd() {
    bnd(Rule::tRRD, |d| {
        let (mut b, c) = ready();
        let t = tm(&b);
        b.act(c, 0, 1);
        b.act(cy(c + t.trrd as u64, d), 1, 1);
        b.run_cycles(c + t.trrd as u64 + 4);
        b
    });
}

#[test]
fn chk_tfaw() {
    bnd(Rule::tFAW, |d| {
        let (mut b, c) = ready();
        let t = tm(&b);
        for i in 0..4u64 {
            b.act(c + i * t.trrd as u64, i as u8, 1);
        }
        b.act(cy(c + t.tfaw as u64, d), 4, 1);
        b.run_cycles(c + t.tfaw as u64 + 4);
        b
    });
}

#[test]
fn chk_tccd_read() {
    bnd(Rule::tCCD, |d| {
        let (mut b, c) = ready();
        let t = tm(&b);
        b.act(c, 0, 5);
        let r = c + t.trcdrd as u64;
        b.rd(r, 0, 0, false);
        b.rd(cy(r + t.tccd as u64, d), 0, 8, false);
        b.run_cycles(r + 80);
        b
    });
}

#[test]
fn chk_tccd_write() {
    bnd_has(Rule::tCCD, |d| {
        let (mut b, c) = ready();
        let t = tm(&b);
        b.act(c, 0, 5);
        let w = c + t.trcdwr as u64;
        b.write(w, 0, 0, false, &DATA);
        b.write(cy(w + t.tccd as u64, d), 0, 8, false, &DATA);
        b.run_cycles(w + 30);
        b
    });
}

#[test]
fn chk_twtr() {
    bnd(Rule::tWTR, |d| {
        let (mut b, c) = ready();
        let t = tm(&b);
        b.act(c, 0, 5);
        let w = c + t.trcdwr as u64 + 5;
        b.write(w, 0, 0, false, &DATA);
        let n = b.wl as u64 + 4 + t.twtr as u64;
        b.rd(cy(w + n, d), 0, 8, false);
        b.run_cycles(w + n + 60);
        b
    });
}

#[test]
fn chk_trtw() {
    bnd(Rule::tRTW, |d| {
        let (mut b, c) = ready();
        let t = tm(&b);
        b.act(c, 0, 5);
        let r = c + t.trcdrd as u64;
        b.rd(r, 0, 0, false);
        let n = (b.cl + 4 + 1 - b.wl) as u64;
        b.write(cy(r + n, d), 0, 8, false, &DATA);
        b.run_cycles(r + n + 40);
        b
    });
}

#[test]
fn chk_trtp() {
    bnd(Rule::tRTP, |d| {
        let (mut b, c) = ready();
        let t = tm(&b);
        b.act(c, 0, 5);
        let r = c + t.tras as u64 - 3;
        b.rd(r, 0, 0, false);
        b.pre(cy(r + t.trtp as u64, d), 0);
        b.run_cycles(r + 80);
        b
    });
}

#[test]
fn chk_twr() {
    bnd(Rule::tWR, |d| {
        let (mut b, c) = ready();
        let t = tm(&b);
        b.act(c, 0, 5);
        let w = c + 30;
        b.write(w, 0, 0, false, &DATA);
        let n = b.wl as u64 + 4 + t.twr as u64;
        b.pre(cy(w + n, d), 0);
        b.run_cycles(w + n + 6);
        b
    });
}

#[test]
fn chk_tdal_write_ap() {
    bnd(Rule::tDAL, |d| {
        let (mut b, c) = ready();
        let t = tm(&b);
        b.act(c, 0, 5);
        let w = c + 30;
        b.write(w, 0, 0, true, &DATA);
        let n = (b.wl + 4 + b.wr + t.trp) as u64;
        b.act(cy(w + n, d), 0, 6);
        b.run_cycles(w + n + 6);
        b
    });
}

#[test]
fn chk_aref_after_write_ap() {
    // the auto precharge of a WRITE starts WL + BL/2 + WR after the command (tWR from the last data) and the bank is idle tRP later: an AUTO
    // REFRESH one clock before that is reported by tRP
    bnd(Rule::tRP, |d| {
        let (mut b, c) = ready();
        let t = tm(&b);
        b.act(c, 0, 5);
        let w = c + 30;
        b.write(w, 0, 0, true, &DATA);
        let n = (b.wl + 4 + b.wr + t.trp) as u64;
        b.aref(cy(w + n, d));
        b.run_cycles(w + n + t.trfc as u64 + 6);
        b
    });
}

#[test]
fn chk_trp_read_ap() {
    bnd(Rule::tRP, |d| {
        let (mut b, c) = ready();
        let t = tm(&b);
        b.act(c, 0, 5);
        let r = c + t.tras as u64;
        b.rd(r, 0, 0, true);
        let n = (t.trtp + t.trp) as u64;
        b.act(cy(r + n, d), 0, 6);
        b.run_cycles(r + n + 6);
        b
    });
}

#[test]
fn chk_read_ap_holds_off_until_programmed_ras() {
    // EMR2 RAS = 70 clocks (>= tRAS): the auto precharge waits for it (s4.3.1, note 34)
    bnd(Rule::tRP, |d| {
        let (mut b, c) = ready();
        let t = tm(&b);
        b.mrs(c, 2, 60 << 6);
        let a = c + 2 + t.tmrd as u64;
        b.act(a, 0, 5);
        let r = a + t.trcdrd as u64;
        b.rd(r, 0, 0, true);
        b.act(cy(a + 60 + t.trp as u64, d), 0, 6);
        b.run_cycles(a + 60 + t.trp as u64 + 6);
        b
    });
}

#[test]
fn chk_pre_holds_for_programmed_ras() {
    bnd(Rule::tRAS, |d| {
        let (mut b, c) = ready();
        let t = tm(&b);
        b.mrs(c, 2, 60 << 6);
        let a = c + 2 + t.tmrd as u64;
        b.act(a, 0, 5);
        b.pre(cy(a + 60, d), 0);
        b.run_cycles(a + 70);
        b
    });
}

#[test]
fn chk_tmrd() {
    bnd(Rule::tMRD, |d| {
        let (mut b, c) = ready();
        let t = tm(&b);
        let op = gddr4::mr::mr_opcode(b.cl, b.wl, b.wr, false);
        b.mrs(c, 0, op);
        b.act(cy(c + t.tmrd as u64, d), 0, 1);
        b.run_cycles(c + t.tmrd as u64 + 6);
        b
    });
}

#[test]
fn chk_trfc() {
    bnd(Rule::tRFC, |d| {
        let (mut b, c) = ready();
        let t = tm(&b);
        b.aref(c);
        b.act(cy(c + t.trfc as u64, d), 0, 1);
        b.run_cycles(c + t.trfc as u64 + 6);
        b
    });
}

#[test]
fn chk_trefc_between_refreshes() {
    bnd_max(Rule::tREFC, |d| {
        let (mut b, c) = ready();
        let t = tm(&b);
        let n = t.trefc / t.tck_ps;
        assert_eq!(n * t.tck_ps, t.trefc);
        b.aref(c);
        b.aref(cy(c + n, d));
        b.run_cycles(c + n + 10);
        b
    });
}

#[test]
fn chk_trefc_any_command() {
    // a command after the refresh interval has run out is reported once
    bnd_max(Rule::tREFC, |d| {
        let (mut b, c) = ready();
        let t = tm(&b);
        let n = t.trefc / t.tck_ps;
        b.aref(c);
        b.act(cy(c + n, d), 0, 1);
        b.run_cycles(c + n + 10);
        b
    });
}

#[test]
fn chk_cmd_cycle2() {
    let (mut b, c) = ready();
    b.act(c, 0, 1);
    // an ACTIVE in the second cycle of the first
    b.act(c + 1, 1, 1);
    b.run_cycles(c + 6);
    assert!(b.has(Rule::CMD_cycle2), "{}", b.report());
    let (mut b, c) = ready();
    b.act(c, 0, 1);
    b.act(c + 2, 1, 1);
    let t = tm(&b);
    b.run_cycles(c + 2 + t.trrd as u64);
    assert!(!b.has(Rule::CMD_cycle2));
}

#[test]
fn chk_state_rules() {
    // READ to a closed bank, ACT to an open bank, MRS with a bank open, AREF with a bank open, PRE of an idle bank is a NOP
    let (mut b, c) = ready();
    b.rd(c, 0, 0, false);
    b.run_cycles(c + 40);
    assert!(b.only(Rule::STATE), "{}", b.report());
    let (mut b, c) = ready();
    b.act(c, 0, 1);
    b.act(c + 80, 0, 2);
    b.run_cycles(c + 90);
    assert!(b.has(Rule::STATE));
    let (mut b, c) = ready();
    b.act(c, 0, 1);
    b.mrs(c + 30, 0, gddr4::mr::mr_opcode(b.cl, b.wl, b.wr, false));
    b.run_cycles(c + 40);
    assert!(b.only(Rule::STATE), "{}", b.report());
    let (mut b, c) = ready();
    b.act(c, 0, 1);
    b.aref(c + 30);
    b.run_cycles(c + 40);
    assert!(b.has(Rule::STATE));
    let (mut b, c) = ready();
    b.pre(c, 3);
    b.pre_all(c + 4);
    b.run_cycles(c + 10);
    assert!(b.viol.is_empty(), "{}", b.report());
}

#[test]
fn chk_cmd_reserved_and_x() {
    let (mut b, c) = ready();
    // CS# low, RAS# high, CAS# high, WE# low is not in Table 5
    b.drive(
        c,
        CycleDrive {
            cs: false,
            ras: true,
            cas: true,
            we: false,
            a: Bits::known(0),
            cke_hi: false,
        },
    );
    b.run_cycles(c + 3);
    assert!(b.only(Rule::CMD_reserved), "{}", b.report());
    let (mut b, c) = ready();
    let mut d = CycleDrive::nop();
    d.ras = true;
    b.drive(c, d);
    b.at(b.rise(c) - 120, |p| p.cas_n = Bits::x(1));
    b.run_cycles(c + 3);
    assert!(b.has(Rule::X_command), "{}", b.report());
}

#[test]
fn chk_address_rules() {
    let (mut b, c) = ready();
    b.act(c, 0, 1);
    // A2:A0 != 0 in a column address
    b.rd(c + 25, 0, 3, false);
    b.run_cycles(c + 70);
    assert!(b.only(Rule::ADDR_a20), "{}", b.report());
    // a row beyond the 13 row bits of 1 Gb 2 KB: there are none (A12 is a row bit); use a 256 Mb device (12 row bits, 9 column bits)
    let mut bb = Bench::new(
        cfg_with(gddr4::Density::Mb256, gddr4::Page::Kb2, "GDDR4-3200", 625),
        10_000,
    );
    bb.keep_log = false;
    let m = modes_for("GDDR4-3200", 625);
    let c = bb.init(&m) + 2;
    bb.act(c, 0, 1 << 12);
    bb.run_cycles(c + 6);
    assert!(bb.only(Rule::ADDR_range), "{}", bb.report());
    // a column with A10 on a 9-column device
    let mut bb = Bench::new(
        cfg_with(gddr4::Density::Mb256, gddr4::Page::Kb2, "GDDR4-3200", 625),
        10_000,
    );
    bb.keep_log = false;
    let c = bb.init(&m) + 2;
    bb.act(c, 0, 1);
    bb.cmd(c + 25, CaFrame::new(Cmd::Rd, 0, 1 << 10));
    bb.run_cycles(c + 70);
    assert!(bb.only(Rule::ADDR_range), "{}", bb.report());
}
