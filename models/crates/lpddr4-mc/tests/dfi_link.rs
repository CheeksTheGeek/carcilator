// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The DFI link of the controller and the DFI LPDDR4 PHY (`dfi_phy::lpddr4::Lpddr4Phy`): the 1:1 ratio, the liveness of the DFI checker on this link and PHY
//! initiated updates. (The 1:2 sweeps are `traffic.rs`.)

mod common;
use common::*;

fn check_clean(rig: &Rig, what: &str) {
    rig.dump(what);
    assert!(rig.link.violations().is_empty(), "{what}: device rules {:?}", rig.rule_names());
    assert!(rig.dfi_rules().is_empty(), "{what}: DFI rules {:?}", rig.dfi_rules());
    assert_eq!(rig.reads_bad, 0, "{what}: read data mismatches");
    assert_eq!(rig.link.mc.outstanding_reads(), 0, "{what}: reads never answered");
    let (_, nwr, nrd) = rig.link.chk.counts();
    let st = rig.link.mc.stats;
    assert_eq!((nwr, nrd), (st.writes, st.reads), "{what}: DFI checker command counts differ from the controller's");
}

/// The 1:1 link (one memory clock per DFI clock): every configuration, REFab and REFpb, 5 seeds each, both checkers clean.
#[test]
fn ratio_1_to_1() {
    for base in configs() {
        for refresh in [RefreshMode::AllBank, RefreshMode::PerBank] {
            let s = Spec { ratio: 1, refresh, ..base };
            let mut reads = 0;
            for seed in 1..=5u64 {
                let mut rig = Rig::new(&s);
                let mut tr = Traffic::new(seed * 7919);
                tr.rows = 1 + seed % 4;
                tr.cols = 2 + seed % 12;
                run_traffic(&mut rig, &mut tr, 800, 6_000_000);
                check_clean(&rig, &format!("{} seed {seed}", s.label()));
                reads += rig.reads_ok;
            }
            assert!(reads > 100, "{}: {reads} reads", s.label());
        }
    }
}

/// The DFI checker is live on this link: a data enable with no command behind it is reported.
#[test]
fn dfi_checker_fires_on_this_link() {
    use dfi::{McCycle, PhyCycle};
    let mut rig = Rig::new(&configs()[1]);
    let mut tr = Traffic::new(3);
    run_traffic(&mut rig, &mut tr, 100, 2_000_000);
    check_clean(&rig, "before");
    let mut mc = McCycle::default();
    mc.data[0].wrdata_en = true;
    mc.data[0].wrdata_cs = 1;
    mc.cmd_freq_ratio = 1;
    mc.data_freq_ratio = 1;
    let phy = PhyCycle { init_complete: true, ..PhyCycle::default() };
    rig.link.chk.step(&mc, &phy);
    assert!(rig.dfi_rules().contains("DFI6-WR-2"), "{:?}", rig.dfi_rules());
}

/// PHY initiated updates (DFI 5.2 s3.7): requested under load; the controller acknowledges, the link stays clean, data stays right.
#[test]
fn phy_update_under_load() {
    for r in [1, 2] {
        let s = Spec { ratio: r, ..configs()[1] };
        let mut rig = Rig::new(&s);
        let mut tr = Traffic::new(11);
        for _ in 0..6 {
            run_traffic(&mut rig, &mut tr, 150, 3_000_000);
            rig.link.phy.request_phyupd();
            for _ in 0..300 {
                rig.step();
            }
        }
        check_clean(&rig, &s.label());
        assert!(rig.reads_ok > 100, "{}", s.label());
    }
}
