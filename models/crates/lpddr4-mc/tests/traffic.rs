// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The controller against the LPDDR4 device model: the device checker must stay clean and every read must return the data last written to its address, over random
//! traffic, 20 seeds, several speed grades, both refresh modes and both page policies.

mod common;
use common::*;
use lpddr4_mc::Page;

fn check_clean(rig: &Rig, what: &str) {
    rig.dump(what);
    assert!(rig.link.violations().is_empty(), "{what}: device rules {:?}", rig.rule_names());
    assert!(rig.dfi_rules().is_empty(), "{what}: DFI rules {:?}", rig.dfi_rules());
    // the DFI checker saw every column command the controller issued
    let (_, nwr, nrd) = rig.link.chk.counts();
    let st = rig.link.mc.stats;
    assert_eq!((nwr, nrd), (st.writes, st.reads), "{what}: DFI checker command counts differ from the controller's");
    assert_eq!(rig.reads_bad, 0, "{what}: read data mismatches");
    assert_eq!(rig.link.mc.outstanding_reads(), 0, "{what}: reads never answered");
    assert_eq!(rig.link.short_reads(), 0, "{what}: read bursts that were not 16 beats");
}

#[test]
fn init_programs_the_device() {
    for s in configs() {
        let mut rig = Rig::new(&s);
        for _ in 0..60_000 {
            rig.step();
            if rig.link.mc.init_done {
                break;
            }
        }
        assert!(rig.link.mc.init_done, "{}: initialization did not finish", s.label());
        for _ in 0..2000 {
            rig.step();
        }
        check_clean(&rig, &s.label());
        let st = rig.link.mc.stats;
        assert_eq!((st.mode_cmds, st.zq_starts, st.zq_latches), (2, 1, 1), "{}", s.label());
        let mr = rig.link.phy.device().mode_registers(0);
        let lat = lpddr4::mr::latencies(mr, false, lpddr4::spec::band_of_tck(s.tck));
        assert_eq!((lat.rl as i64, lat.wl as i64, lat.nwr as i64), (rig.link.mc.p.rl, rig.link.mc.p.wl, rig.link.mc.p.nwr), "{}", s.label());
        assert!(lat.in_band, "{}: latency codes are not those of the clock band", s.label());
    }
}

#[test]
fn clean_traffic() {
    for s in configs() {
        let mut rig = Rig::new(&s);
        let mut tr = Traffic::new(5);
        run_traffic(&mut rig, &mut tr, 400, 3_000_000);
        check_clean(&rig, &s.label());
        assert!(rig.reads_ok > 50, "{}: only {} reads checked", s.label(), rig.reads_ok);
    }
}

fn sweep(base: &Spec, seeds: u64, ops: usize) -> (u64, u64) {
    let (mut reads, mut refs) = (0, 0);
    for seed in 1..=seeds {
        let mut rig = Rig::new(base);
        let mut tr = Traffic::new(seed * 7919);
        tr.write_pct = 30 + (seed * 3) % 40;
        tr.rows = 1 + seed % 4;
        tr.cols = 2 + seed % 12;
        run_traffic(&mut rig, &mut tr, ops, 6_000_000);
        check_clean(&rig, &format!("{} seed {seed}", base.label()));
        assert!(rig.reads_ok > 20, "{} seed {seed}: only {} reads checked", base.label(), rig.reads_ok);
        reads += rig.reads_ok;
        refs += rig.link.mc.stats.refabs + rig.link.mc.stats.refpbs;
    }
    (reads, refs)
}

#[test]
fn seed_sweeps() {
    let mut total = 0;
    for base in configs() {
        for (refresh, page, post, batch) in [
            (RefreshMode::AllBank, Page::Open, 2, 1),
            (RefreshMode::PerBank, Page::Open, 2, 1),
            (RefreshMode::AllBank, Page::AutoPre, 0, 1),
            (RefreshMode::PerBank, Page::AutoPre, 2, 4),
        ] {
            let s = Spec { refresh, page, max_postpone: post, pb_batch: batch, ..base };
            let (reads, refs) = sweep(&s, 20, 1500);
            eprintln!("{}: 20 seeds, {reads} reads checked, {refs} refresh commands", s.label());
            assert!(refs > 0, "{}: no refresh issued", s.label());
            total += reads;
        }
    }
    assert!(total > 100_000);
}
