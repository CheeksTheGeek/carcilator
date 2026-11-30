// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHK-LPDDR2: for every rule of `Rule::ALL` a positive test at exactly the limit (nothing is reported) and a negative test one
//! clock (one ps for ps limits) inside it (exactly that rule is reported, plus the shadow rules the specification makes
//! inevitable). The scenarios live in `chk_cases/`; every limit is derived from `Device::timings()` (the pristine values) so that the
//! mutation runner can tell a wrong limit in the checker from a right one.

mod chk_cases;
mod common;

use chk_cases::Case;
use lpddr2::Rule;
use std::collections::BTreeSet;

/// Run the cases of `rules` (all when empty); returns (positive scenarios, negative scenarios) and panics on any mismatch.
fn run(cases: &[Case]) -> (usize, usize) {
    let mut failures = Vec::new();
    let (mut npos, mut nneg) = (0, 0);
    for c in cases {
        let pos = (c.f)(false);
        let neg = (c.f)(true);
        if pos.is_empty() || neg.is_empty() {
            failures.push(format!("{}: no {} scenario", c.rule.name(), if pos.is_empty() { "positive" } else { "negative" }));
        }
        npos += pos.len();
        nneg += neg.len();
        for tb in &pos {
            if !tb.viols.is_empty() {
                failures.push(format!("{} positive [{}] (at the limit) reported:\n{}", c.rule.name(), tb.label, tb.fmt_viol()));
            }
        }
        for tb in &neg {
            let mut want: BTreeSet<Rule> = BTreeSet::from([c.rule]);
            want.extend(c.shadow.iter().copied());
            want.extend(tb.shadow.iter().copied());
            if tb.rules() != want {
                failures.push(format!("{} negative [{}] (one step inside) reported {:?}, want {:?}:\n{}", c.rule.name(), tb.label, tb.rules(), want, tb.fmt_viol()));
            }
        }
    }
    assert!(failures.is_empty(), "{} CHK failures:\n{}", failures.len(), failures.join("\n"));
    (npos, nneg)
}

fn run_rules(names: &[Rule]) {
    let all: Vec<Case> = chk_cases::all().into_iter().filter(|c| names.contains(&c.rule)).collect();
    let (p, n) = run(&all);
    eprintln!("CHK: {} rules, {p} positive + {n} negative scenarios", all.len());
}

macro_rules! group {
    ($name:ident, [$($r:ident),* $(,)?]) => {
        #[test]
        fn $name() {
            run_rules(&[$(Rule::$r),*]);
        }
    };
}

group!(chk_bank_core, [tRCD, tRPpb, tRPab, tRAS, tRAS_max, tRC, tRRD, tFAW]);
group!(chk_bank_rw, [tCCD, tRTP, tWR, tWTR, tRTW, BST_PRE]);
group!(chk_init, [tINIT1, tINIT2, tINIT3, tINIT4, init_order, tCKb]);
group!(chk_clock_io, [tCK_abs, tCH_abs, tCL_abs, tIS, tIH, tIPW]);
group!(chk_mode_zq, [tMRW, tMRR, MRR_seq, mr_state, mr_value, RL_WL, tZQINIT, tZQCL, tZQCS, tZQRESET, zq_state]);
group!(chk_refresh, [tRFCab, tRFCpb, tREFW, tREFBW, refpb_bank, sr_reentry_refresh]);
group!(chk_power, [tXP, tXSR, tCKESR, tDPD, sr_entry, dpd_entry, pd_nop, pd_entry, pd_exit_cs, clock_stable]);
group!(chk_cke, [tCKE, tISCKE, tIHCKE]);
group!(chk_data, [tDQSS, tDQSH, tDQSL, tDSS, tDSH, tWPRE, tWPST, tDS, tDH, tDIPW, x_on_pin]);
group!(chk_nvm, [tRP_NVM, tRCD_NVM, tRRD_NVM, tRC_NVM, tRAS_NVM, tWRA, RD_ACT, nvm_state, MRW_seq, ow_busy, ow_command, ow_state]);
group!(chk_bank_burst, [burst_interrupt, bst_state, burst_nowrap, ap_busy, bank_state]);

/// Every rule of the registry has a CHK case and no rule has two.
#[test]
fn chk_covers_every_rule() {
    let cases = chk_cases::all();
    let covered: Vec<Rule> = cases.iter().map(|c| c.rule).collect();
    let set: BTreeSet<Rule> = covered.iter().copied().collect();
    assert_eq!(set.len(), covered.len(), "a rule has two CHK cases");
    let missing: Vec<&str> = Rule::ALL.iter().filter(|r| !set.contains(r)).map(|r| r.name()).collect();
    assert!(missing.is_empty(), "{} rules without a CHK case: {missing:?}", missing.len());
}
