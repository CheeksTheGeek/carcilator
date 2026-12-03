// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Data buffer: every rule has a script (or device defect) caught by exactly that rule and a clean twin; latency equations at the limit.

use ddr5mod::db::{DbCfg, DbRule};
use ddr5mod::db_tb::{self, DbBench, DbHost};

const TCK: i64 = 416;

fn check(rule: DbRule, kind: &str, tck: i64) -> Result<(), String> {
    let Some(c) = db_tb::build(rule, kind, tck) else { return Err(format!("{} {kind}: no scenario", rule.id())) };
    let mut b = DbBench::new(c.cfg);
    b.run(&c.host);
    let want: Vec<DbRule> = c.expect.into_iter().collect();
    if b.rules() != want {
        return Err(format!("{}: got {:?} want {:?}\n{}", c.name, b.rules().iter().map(|r| r.id()).collect::<Vec<_>>(), want.iter().map(|r| r.id()).collect::<Vec<_>>(), b.summary(4)));
    }
    if b.mon.checks() < 20 {
        return Err(format!("{}: only {} checks", c.name, b.mon.checks()));
    }
    Ok(())
}

#[test]
fn every_rule_negative_and_clean_twin() {
    let mut errs = Vec::new();
    for &r in DbRule::ALL {
        let kinds: [&str; 2] = if r.id().starts_with("DB-O") { ["fault", "clean"] } else { ["neg", "limit"] };
        for tck in [TCK, 250] {
            for k in kinds {
                if let Err(e) = check(r, k, tck) {
                    errs.push(e);
                }
            }
        }
    }
    assert!(errs.is_empty(), "{} failures:\n{}", errs.len(), errs.iter().take(5).cloned().collect::<Vec<_>>().join("\n"));
}

#[test]
fn training_words_move_the_windows_exactly() {
    // PG[1]RWE1: +3 extra cycles on the lower nibble, +1 on the upper; RWE8 = 32/64 tCK of fraction on the lower nibble
    let mut h = DbHost::new(TCK);
    h.reset(0b111, 20);
    for (m, op) in [(0xDFu8, 1u8), (0xE1, 0x13), (0xE8, 32), (0xDF, 0)] {
        h.mrw(true, m, op);
        h.idle(2);
    }
    h.wr(1, true);
    h.idle(80);
    let mut b = DbBench::new(DbCfg::new(TCK));
    b.run(&h);
    assert!(b.rules().is_empty(), "{}", b.summary(4));
    // lower nibble frac = 32 * 416 / 64 = 208 ps
    assert_eq!(b.dut_frac(), Some(208));
}

#[test]
fn tpdm_rd_window_is_ps_exact() {
    let cfg0 = DbCfg::new(TCK);
    let (lo, hi) = cfg0.tpdm_ps();
    assert_eq!((lo, hi), (1100 + TCK / 4, 1620 + TCK / 4));
    for (d, bad) in [(lo, false), (hi, false), (lo - 1, true), (hi + 1, true)] {
        let c = db_tb::build(DbRule::O2, "clean", TCK).unwrap();
        let mut cfg = c.cfg;
        cfg.dly_ps = Some(d);
        let mut b = DbBench::new(cfg);
        b.run(&c.host);
        let want: Vec<DbRule> = if bad { vec![DbRule::O7] } else { vec![] };
        assert_eq!(b.rules(), want, "tPDM_RD {d}: {}", b.summary(3));
    }
}
