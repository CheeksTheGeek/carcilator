// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Controller fault isolation: every controller-side fault knob (`ddr5_mc::Fault`) must be reported by exactly its own device checker rule and by no
//! other rule, with the DFI checker staying clean (the faults change command spacing only). A run that reports nothing, or another rule too, fails.

mod common;
use std::collections::BTreeSet;

use common::*;
use ddr5::Config;
use ddr5_mc::{Fault, Lim, RefreshMode};

struct Outcome {
    dev: BTreeSet<String>,
    dfi: Vec<&'static str>,
    refs: u32,
}

fn run(spec: &Spec, seed: u64, ops: usize, tweak: impl Fn(&mut Traffic)) -> Outcome {
    let cfg = Config::new(spec.width, spec.density, spec.grade, spec.bin).unwrap();
    let mut rig = Rig::new(spec);
    let mut tr = Traffic::new(seed, spec.width, &cfg);
    tweak(&mut tr);
    run_traffic(&mut rig, &mut tr, ops, 6_000_000);
    Outcome { dev: rig.device_rules(), dfi: rig.dfi_rules().into_iter().collect(), refs: rig.mc.refreshes_issued() }
}

fn expect_only(label: &str, o: &Outcome, rule: &str) {
    let want: BTreeSet<String> = [rule.to_string()].into();
    assert_eq!(o.dev, want, "{label}: device rules");
    assert!(o.dfi.is_empty(), "{label}: DFI rules {:?}", o.dfi);
}

/// Traffic that exercises every limit: all bank groups, a few rows per bank (hits and conflicts), mixed directions.
fn mixed(t: &mut Traffic) {
    t.write_pct = 45;
    t.rows = 3;
    t.cols = 4;
}

#[test]
fn short_limits_are_caught_by_exactly_their_own_rule() {
    // tPPD is 2 nCK = the two memory clocks one command holds the bus for, so it cannot be violated by a controller that spaces commands by
    // two clocks; tRC = tRAS + tRP in every bin (checked below), so it cannot be violated without violating one of those two.
    let mut caught = Vec::new();
    let mut fails = Vec::new();
    for l in Lim::ALL {
        let same_bank = matches!(l, Lim::Trfcsb | Lim::Trefsbrd);
        // tPPD: see above. tFAW needs a 2K page (x16) to bind at all; tCCD_S cannot be isolated: both have their own tests below.
        if matches!(l, Lim::Tppd | Lim::Tfaw | Lim::TccdS) {
            continue;
        }
        let spec = Spec { fault: Fault::Short(l), refresh: if same_bank { RefreshMode::SameBank } else { RefreshMode::AllBank }, ..Spec::default() };
        let rule = l.rule(false, same_bank);
        let o = run(&spec, 0x5eed ^ l as u64, 3000, |t| {
            mixed(t);
            if l == Lim::TwtrL {
                // the same-bank-group write-to-read window only binds when a read follows a write of its own bank group
                t.only_bg = Some(0);
            }
        });
        if o.dev == BTreeSet::from([rule.to_string()]) && o.dfi.is_empty() {
            caught.push((l, rule));
        } else {
            fails.push(format!("Short({l:?}) want {rule}: device {:?} dfi {:?}", o.dev, o.dfi));
        }
    }
    eprintln!("caught {} Short faults: {caught:?}", caught.len());
    assert!(fails.is_empty(), "{fails:#?}");
}

#[test]
fn tfaw_short_is_caught_by_tfaw_only_on_a_2k_page_device() {
    // x8/x4 (1K page): tFAW = 4 x tRRD_S, so tFAW never binds on its own; the x16 (2K page) tFAW is 40 nCK against 4 x 8.
    let spec = Spec { width: ddr5::Width::X16, fault: Fault::Short(Lim::Tfaw), ..Spec::default() };
    let o = run(&spec, 0xfa, 3000, mixed);
    expect_only("Short(Tfaw) x16", &o, "tFAW");
}

#[test]
fn tccd_s_short_overlaps_the_data_bursts_and_cannot_be_isolated() {
    // tCCD_S = 8 nCK = BL16 / 2: one clock less puts two bursts on the data bus at once, so the data-path rules and the DFI data rules fire too.
    // The knob exists; the isolation claim is made for every other limit, and this test pins down what the cascade is.
    let spec = Spec { fault: Fault::Short(Lim::TccdS), ..Spec::default() };
    let o = run(&spec, 0xcc, 3000, mixed);
    assert!(o.dev.contains("tCCD_S"), "{:?}", o.dev);
    assert!(o.dev.len() > 1 && !o.dfi.is_empty(), "expected the data overlap cascade: {:?} {:?}", o.dev, o.dfi);
}

#[test]
fn wrong_bank_group_spacing_is_caught_by_the_same_bank_group_rule() {
    for l in [Lim::TccdL, Lim::TrrdL, Lim::TwtrL, Lim::TccdLWr] {
        let spec = Spec { fault: Fault::BgConfuse(l), ..Spec::default() };
        let o = run(&spec, 0xb9 ^ l as u64, 3000, mixed);
        expect_only(&format!("BgConfuse({l:?})"), &o, l.rule(false, false));
    }
}

#[test]
fn skipped_refresh_is_caught_by_trefi_postpone_only() {
    let spec = Spec { fault: Fault::RefSkip { after: 3 }, ..Spec::default() };
    // 5 x tREFI1 = 19.5 us = 46875 clocks: run long enough that the device sees a request after the limit
    // sparse traffic (a request every 300 DFI clocks): with REF stopped the activations count towards RAAMMT, a different rule that would fire
    // too once a bank saw more than RAAMMT of them
    let o = run(&spec, 99, 160, |t| {
        mixed(t);
        t.gap = 300;
    });
    expect_only("RefSkip", &o, "tREFI(postpone)");
    assert_eq!(o.refs, 3);
}

#[test]
fn refresh_burst_is_caught_by_trefi_burst_only() {
    let spec = Spec { fault: Fault::RefBurst { at: 2, extra: 5 }, ..Spec::default() };
    let o = run(&spec, 7, 12_000, mixed);
    expect_only("RefBurst", &o, "tREFI(burst)");
}

#[test]
fn the_clean_controller_reports_nothing_with_the_same_traffic() {
    for rf in [RefreshMode::AllBank, RefreshMode::SameBank] {
        let spec = Spec { refresh: rf, ..Spec::default() };
        let o = run(&spec, 0x5eed, 3000, mixed);
        assert!(o.dev.is_empty() && o.dfi.is_empty(), "{rf:?}: {:?} {:?}", o.dev, o.dfi);
    }
}

#[test]
fn trc_equals_tras_plus_trp_so_it_cannot_be_faulted_alone() {
    let cfg = Config::new(ddr5::Width::X8, 16, 4800, 'B').unwrap();
    let rig = Rig::new(&Spec::default());
    let p = ddr5_mc::Params::new(cfg, &rig.phy.link());
    assert_eq!(p.trc, p.tras + p.trp);
    assert!(p.tppd <= 2);
}
