// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHK-GDDR4 (part 2): write data path rules (tDQSS, tWPRE, tWPST, tDQSH, tDQSL, tDSS, tDSH, tDS, tDH, X(write data)), mode register rules,
//! clock rules and command / address pin timing, each with a negative and an at-limit positive test.
mod common;
use common::*;
use gddr4::{Bits, Rule};

const T: i64 = 625;
const TDQSS: i64 = 157; // ceil(0.25 x 625)
const TDS: i64 = 90;
const TDH: i64 = 90;
const TDQSH_MIN: i64 = 250; // ceil(0.4 x 625)
const TDSS: i64 = 125; // ceil(0.2 x 625)

fn edge_idx(wpre: u32, k: usize) -> usize {
    (2 * wpre as usize - 1) + k
}

/// A write at the standard place with a tweak of the drive.
fn wr_case(m: Option<Modes>, tweak: impl Fn(&mut WriteDrive, i64)) -> Bench {
    let bin = "GDDR4-3200";
    let mut b = Bench::new(cfg(bin, 625), 10_000);
    b.keep_log = false;
    let m = m.unwrap_or_else(|| modes_for(bin, 625));
    let c = b.init(&m) + 2;
    let now = b.now;
    b.idle_write_pins(now);
    let t = tm(&b);
    b.act(c, 0, 5);
    let w = c + t.trcdwr as u64 + 2;
    b.wr_cmd(w, 0, 0, false);
    let d0 = b.rise(w) + b.wl as u64 * b.tck;
    let mut dr = WriteDrive::new(d0, b.tck, b.wpre, &DATA, &[0; 8], None);
    tweak(&mut dr, d0 as i64);
    b.schedule_write(&dr);
    b.run_cycles(w + 30);
    b
}

fn shift(w: &mut WriteDrive, s: i64) {
    for l in 0..4 {
        for e in w.wdqs[l].iter_mut() {
            e.0 += s;
        }
    }
    for e in
        w.dq.iter_mut()
            .chain(w.dm.iter_mut())
            .chain(w.rdqs.iter_mut())
    {
        e.0 += s;
    }
}

fn nudge_edge(w: &mut WriteDrive, idx: usize, s: i64) {
    for l in 0..4 {
        w.wdqs[l][idx].0 += s;
    }
}

#[test]
fn clean_write_is_clean() {
    let b = wr_case(None, |_, _| {});
    assert!(b.viol.is_empty(), "{}", b.report());
}

#[test]
fn chk_tdqss_late() {
    bnd_max(Rule::tDQSS, |d| wr_case(None, |w, _| shift(w, TDQSS + d)));
}

#[test]
fn chk_tdqss_early() {
    bnd_max(Rule::tDQSS, |d| {
        wr_case(None, |w, _| shift(w, -(TDQSS + d)))
    });
}

#[test]
fn chk_tdqss_missing_strobe() {
    let b = wr_case(None, |w, _| {
        for l in 0..4 {
            w.wdqs[l].clear();
        }
    });
    assert!(b.only(Rule::tDQSS), "{}", b.report());
}

#[test]
fn chk_twpre() {
    let mut m = Modes::new(21, 3, 16);
    m.wpre = 2;
    bnd(Rule::tWPRE, |d| {
        let mut m2 = Modes::new(21, 3, 16);
        m2.wpre = 2;
        let _ = &m;
        wr_case(Some(m2), move |w, d0| {
            // the drive of (2 + d) preamble clocks
            *w = WriteDrive::new(d0 as u64, 625, (2 + d) as u32, &DATA, &[0; 8], None);
        })
    });
}

#[test]
fn chk_twpre_five() {
    // the longest programmed preamble (5 clocks) with exactly 5 clocks passes, 4 does not
    bnd(Rule::tWPRE, |d| {
        let mut m2 = Modes::new(21, 3, 16);
        m2.wpre = 5;
        wr_case(Some(m2), move |w, d0| {
            *w = WriteDrive::new(d0 as u64, 625, (5 + d) as u32, &DATA, &[0; 8], None);
        })
    });
}

#[test]
fn chk_twpst_late() {
    bnd_max(Rule::tWPST, |d| {
        wr_case(None, |w, _| nudge_edge(w, 2 + 7, TDQSS + d))
    });
}

#[test]
fn rdqs_change_is_data_only_with_write_dbi() {
    // RDQS toggles 40 ps after the WDQS edge of beat 2 (inside tDH): with write DBI off the pin is the read strobe the device drives itself and is
    // not write data; with write DBI on it is the flag of the beat and the hold is violated
    let toggle = |w: &mut WriteDrive, d0: i64| {
        w.rdqs.push((d0 + 2 * T / 2 + 40, Bits::known(0xf)));
        w.rdqs.sort_by_key(|e| e.0);
    };
    let b = wr_case(None, toggle);
    assert!(b.viol.is_empty(), "{}", b.report());
    let mut m = modes_for("GDDR4-3200", 625);
    m.wdbi = true;
    let b = wr_case(Some(m), toggle);
    assert!(b.has(Rule::tDH), "{}", b.report());
}

#[test]
fn chk_twpst_early() {
    // the postamble rising edge lies at e7 + 312 +- 157: 155 after e7 is the earliest
    bnd(Rule::tWPST, |d| {
        wr_case(None, |w, _| nudge_edge(w, 2 + 7, -TDQSS + d))
    });
}

#[test]
fn chk_twpst_missing() {
    let b = wr_case(None, |w, _| {
        for l in 0..4 {
            w.wdqs[l].pop();
        }
    });
    assert!(b.only(Rule::tWPST), "{}", b.report());
}

#[test]
fn chk_tdqsh() {
    bnd(Rule::tDQSH, |d| {
        wr_case(None, move |w, _| {
            nudge_edge(w, edge_idx(1, 1), -(T / 2 - TDQSH_MIN) + d)
        })
    });
}

#[test]
fn chk_tdqsl() {
    bnd(Rule::tDQSL, |d| {
        wr_case(None, move |w, _| {
            nudge_edge(w, edge_idx(1, 2), -(T - T / 2 - TDQSH_MIN) + d)
        })
    });
}

#[test]
fn chk_tdsh() {
    // all edges 157 early (the tDQSS limit); the first falling edge pulled to `hold` ps after the CK rising edge of D0's cycle
    bnd(Rule::tDSH, |d| {
        wr_case(None, move |w, _| {
            shift(w, -TDQSS);
            let e1_nom = -TDQSS + T / 2;
            let hold = TDSS + d;
            nudge_edge(w, edge_idx(1, 1), hold - e1_nom - (T / 2 - T / 2));
        })
    });
}

#[test]
fn chk_tdss() {
    bnd_max(Rule::tDSS, |d| {
        wr_case(None, move |w, _| {
            shift(w, TDQSS);
            // first falling edge nominal at +157 + 312 = 469 after the CK rise; setup = 625 - position
            let pos_limit = T - TDSS;
            let e1_nom = TDQSS + T / 2;
            nudge_edge(w, edge_idx(1, 1), pos_limit + d - e1_nom);
        })
    });
}

#[test]
fn chk_tds() {
    for k in [0usize, 3, 7] {
        bnd(Rule::tDS, move |d| {
            wr_case(None, move |w, d0| {
                let ek = d0 + k as i64 * T / 2;
                w.dq[k].0 = ek - (TDS + d);
            })
        });
    }
}

#[test]
fn chk_tdh() {
    for k in [0usize, 4, 6] {
        bnd(Rule::tDH, move |d| {
            wr_case(None, move |w, d0| {
                let ek = d0 + k as i64 * T / 2;
                w.dq[k + 1].0 = ek + (TDH + d);
            })
        });
    }
}

#[test]
fn chk_tds_dm() {
    bnd(Rule::tDS, |d| {
        wr_case(None, move |w, d0| {
            let e = d0 + 2 * T / 2;
            w.dm[2] = (e - (TDS + d), Bits::known(0x3));
            w.dm[3] = (e + T / 2 - T / 4, Bits::known(0));
        })
    });
}

#[test]
fn chk_x_write_data() {
    let b = wr_case(None, |w, _| w.dq[3].1 = Bits::x(32));
    assert!(b.only(Rule::X_data), "{}", b.report());
    let b = wr_case(None, |w, _| w.dm[2].1 = Bits::x(4));
    assert!(b.only(Rule::X_data), "{}", b.report());
    // WDQS stopping in the middle of a burst
    let b = wr_case(None, |w, _| {
        for l in 0..4 {
            w.wdqs[l].truncate(edge_idx(1, 4));
        }
    });
    assert!(b.only(Rule::X_data), "{}", b.report());
}

// ---------------------------------------------------------------------------------------------------------------------------------
// mode register rules
// ---------------------------------------------------------------------------------------------------------------------------------
fn mrs_case(bin: &str, tck: u32, reg: u8, op: u16) -> Bench {
    let (mut b, c) = ready_bin(bin, tck);
    b.mrs(c, reg, op);
    b.run_cycles(c + 10);
    b
}

#[test]
fn chk_mr_cl() {
    bnd(Rule::MR_cl, |d| {
        mrs_case(
            "GDDR4-3200",
            625,
            0,
            gddr4::mr::mr_opcode((21 + d) as u32, 3, 16, false),
        )
    });
}

#[test]
fn chk_mr_wl_reserved() {
    let op = gddr4::mr::mr_opcode(21, 3, 16, false) & !(7 << 9);
    let b = mrs_case("GDDR4-3200", 625, 0, op);
    assert!(b.only(Rule::MR_wl), "{}", b.report());
}

#[test]
fn chk_twl_small() {
    bnd(Rule::tWL, |d| {
        mrs_case(
            "GDDR4-2000",
            1000,
            0,
            gddr4::mr::mr_opcode(13, (2 + d) as u32, 10, false),
        )
    });
}

#[test]
fn chk_twl_small_odd_clock() {
    // WL 1 at tCK 1999 ps is 1999 ps < 2 ns (WL x tCK >= 2 ns for WL 1 and 2): the limit is exact in ps, 2000 ps is clean
    bnd(Rule::tWL, |d| {
        let tck = (2000 + d) as u32;
        let cl = gddr4::timing::cl_min(13000, tck as u64);
        mrs_case("GDDR4-2000", tck, 0, gddr4::mr::mr_opcode(cl, 1, 6, false))
    });
}

#[test]
fn chk_twl_big() {
    // WL 6 needs 5 ns: 6 x 834 = 5004 passes, 6 x 833 = 4998 does not
    bnd(Rule::tWL, |d| {
        let tck = (834 + d) as u32;
        let cl = gddr4::timing::cl_min(13000, tck as u64);
        mrs_case("GDDR4-2400", tck, 0, gddr4::mr::mr_opcode(cl, 6, 14, false))
    });
}

#[test]
fn chk_mr_wr() {
    bnd(Rule::MR_wr, |d| {
        mrs_case(
            "GDDR4-3200",
            625,
            0,
            gddr4::mr::mr_opcode(21, 3, (16 + 2 * d) as u32, false),
        )
    });
}

#[test]
fn chk_mr_ras() {
    bnd(Rule::MR_ras, |d| {
        mrs_case("GDDR4-3200", 625, 2, ((45 + d) as u16) << 6)
    });
}

#[test]
fn chk_mr_reserved() {
    let ok = gddr4::mr::emr_opcode(1, 2, true, false, false, false);
    let b = mrs_case("GDDR4-3200", 625, 1, ok);
    assert!(b.viol.is_empty(), "{}", b.report());
    // A12 (RFU) in each register
    for reg in 0..4u8 {
        let base = match reg {
            0 => gddr4::mr::mr_opcode(21, 3, 16, false),
            1 => ok,
            _ => 0,
        };
        let b = mrs_case("GDDR4-3200", 625, reg, base | 1 << 12);
        assert!(b.only(Rule::MR_reserved), "reg {reg}: {}", b.report());
    }
    // EMR driver code 01, preamble code 5
    let b = mrs_case("GDDR4-3200", 625, 1, ok | 1);
    assert!(b.only(Rule::MR_reserved), "{}", b.report());
    let b = mrs_case("GDDR4-3200", 625, 1, (ok & !(7 << 4)) | 5 << 4);
    assert!(b.only(Rule::MR_reserved), "{}", b.report());
    // EMR3 A4:A0
    let b = mrs_case("GDDR4-3200", 625, 3, 0x04);
    assert!(b.only(Rule::MR_reserved), "{}", b.report());
}

#[test]
fn chk_mr_select() {
    for sel in 4..8u8 {
        let b = mrs_case("GDDR4-3200", 625, sel, 0);
        assert!(b.only(Rule::MR_select), "{}", b.report());
    }
}

#[test]
fn chk_mr_lpterm() {
    // LPTERM with DQ termination 10 / 11 is allowed, with 00 / 01 it is not
    let (mut b, c) = ready();
    b.mrs(c, 3, 1 << 5);
    b.run_cycles(c + 8);
    assert!(b.viol.is_empty(), "{}", b.report());
    let mut m = modes_for("GDDR4-3200", 625);
    m.dq_term = 0;
    let mut b = Bench::new(cfg("GDDR4-3200", 625), 10_000);
    b.keep_log = false;
    let c = b.init(&m) + 2;
    b.mrs(c, 3, 1 << 5);
    b.run_cycles(c + 8);
    assert!(b.only(Rule::MR_lpterm), "{}", b.report());
    // turning the DQ termination off while LPTERM is on
    let (mut b, c) = ready();
    b.mrs(c, 3, 1 << 5);
    let tmrd = tm(&b).tmrd as u64;
    b.mrs(
        c + 2 + tmrd,
        1,
        gddr4::mr::emr_opcode(1, 0, true, false, false, false),
    );
    b.run_cycles(c + 20);
    assert!(b.only(Rule::MR_lpterm), "{}", b.report());
}

// ---------------------------------------------------------------------------------------------------------------------------------
// clock rules
// ---------------------------------------------------------------------------------------------------------------------------------
#[test]
fn chk_tck_min() {
    // DLL on: tCK(min of the bin) - 90 ps of jitter is the floor
    bnd(Rule::tCK, |d| {
        let (mut b, c) = ready();
        b.run_cycles(c + 2);
        b.set_period((535 + d) as u64);
        b.run_cycles(c + 10);
        b
    });
}

#[test]
fn chk_tck_max() {
    bnd_max(Rule::tCK, |d| {
        let (mut b, c) = ready();
        b.run_cycles(c + 2);
        b.set_period((2090 + d) as u64);
        b.run_cycles(c + 10);
        b
    });
}

#[test]
fn chk_tch_tcl() {
    bnd(Rule::tCH, |d| {
        let (mut b, c) = ready();
        b.hi = (250 + d) as u64;
        b.run_cycles(c + 8);
        b
    });
    bnd(Rule::tCL, |d| {
        let (mut b, c) = ready();
        b.hi = (625 - 250 - d) as u64;
        b.run_cycles(c + 8);
        b
    });
}

#[test]
fn chk_freq_change() {
    // a change of the clock period while a bank is open
    let (mut b, c) = ready();
    b.act(c, 0, 1);
    b.run_cycles(c + 4);
    b.set_period(1000);
    b.run_cycles(c + 12);
    assert!(b.has(Rule::FREQ), "{}", b.report());
    // all banks idle: no violation; a READ before the DLL reset + tDL after it is reported, after it is not
    let case = |reset: bool, wait: u64| {
        let (mut b, c) = ready();
        b.run_cycles(c + 2);
        b.set_period(1000);
        b.run_cycles(c + 10);
        let cl = gddr4::timing::cl_min(13000, 1000);
        let m = c + 12;
        if reset {
            b.mrs(m, 0, gddr4::mr::mr_opcode(cl, 3, 10, true));
        }
        b.act(c + 20, 0, 1);
        let r = m + wait;
        b.rd(r, 0, 0, false);
        b.run_cycles(r + 60);
        b
    };
    let b = case(false, 40);
    assert!(b.has(Rule::FREQ), "{}", b.report());
    // tDL = 500 ns = 500 clocks at 1000 ps
    let b = case(true, 500);
    assert!(b.viol.is_empty(), "{}", b.report());
    let b = case(true, 499);
    assert!(b.only(Rule::tDL), "{}", b.report());
}

// ---------------------------------------------------------------------------------------------------------------------------------
// command / address pins
// ---------------------------------------------------------------------------------------------------------------------------------
#[test]
fn chk_tis() {
    bnd(Rule::tIS, |d| {
        let (mut b, c) = ready();
        let t = b.rise(c + 3);
        b.at(t - (100 + d) as u64, |p| p.a = Bits::known(p.a.val ^ 1));
        b.run_cycles(c + 6);
        b
    });
}

#[test]
fn chk_tih() {
    bnd(Rule::tIH, |d| {
        let (mut b, c) = ready();
        let t = b.rise(c + 3);
        b.at(t + (100 + d) as u64, |p| p.a = Bits::known(p.a.val ^ 1));
        b.run_cycles(c + 6);
        b
    });
}

#[test]
fn chk_tipw() {
    // a glitch that the next cycle's drive removes 469 ps after the edge: start at s => width 469 - s
    bnd(Rule::tIPW, |d| {
        let (mut b, c) = ready();
        let t = b.rise(c + 3);
        b.at(t + (169 - d) as u64, |p| p.a = Bits::known(p.a.val ^ 2));
        b.run_cycles(c + 6);
        b
    });
}

#[test]
fn chk_x_clock() {
    let (mut b, c) = ready();
    let t = b.fall(c + 3) + 100;
    b.at(t, |p| p.ck = Bits::x(1));
    b.at(t + 100, |p| p.ck = Bits::known(0));
    b.run_cycles(c + 8);
    assert!(b.only(Rule::X_clock), "{}", b.report());
}
