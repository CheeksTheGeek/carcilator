// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The controller against the LPDDR5 device model (behind `Lpddr5Phy`): the device checker and the DFI checker must stay clean and every read must return the
//! data last written to its address, over random traffic, 20 seeds, several speed grades and all three bank architectures.

mod common;
use common::*;
use lpddr5::Org;
use lpddr5_mc::RefreshMode;

fn check_clean(rig: &Rig, what: &str) {
    for v in rig.phy.device_violations().iter().take(3) {
        eprintln!("{what}: DEVICE {v}");
    }
    for v in rig.chk.violations().iter().take(3) {
        eprintln!("{what}: DFI {v}");
    }
    assert_eq!(rig.device_rules().len(), 0, "{what}: device rules {:?}", rig.device_rules());
    assert!(rig.dfi_rules().is_empty(), "{what}: DFI rules {:?}", rig.dfi_rules());
    assert_eq!(rig.reads_bad, 0, "{what}: read data mismatches");
    assert_eq!(rig.outstanding_reads(), 0, "{what}: reads never answered");
    assert_eq!(rig.phy.dropped_writes, 0, "{what}: writes dropped by the PHY");
}

#[test]
fn init_programs_the_device_over_the_dfi() {
    for s in configs() {
        let mut rig = Rig::new(&s);
        for _ in 0..40_000 {
            rig.step();
            if rig.mc.init_done {
                break;
            }
        }
        assert!(rig.mc.init_done, "{}: initialization did not finish", s.label());
        for _ in 0..200 {
            rig.step();
        }
        check_clean(&rig, &s.label());
        assert_eq!(rig.mc.stats.mode_cmds, 5);
        assert_eq!((rig.mc.stats.zq_starts, rig.mc.stats.zq_latches), (1, 1));
        for (ma, op) in rig.mc.p.mrs.clone() {
            assert_eq!(rig.phy.mode_register(ma), op, "{}: MR{ma}", s.label());
        }
        assert_eq!((rig.phy.wl(), rig.phy.rl()), (rig.mc.p.wl as u64, rig.mc.p.rl as u64), "{}: latencies", s.label());
    }
}

fn sweep(base: &Spec, seeds: u64, ops: usize) -> (u64, u64) {
    let mut reads = 0;
    let mut refs = 0;
    for seed in 1..=seeds {
        let mut rig = Rig::new(base);
        let banks = rig.mc.p.banks();
        let mut tr = Traffic::new(seed * 7919, banks);
        tr.write_pct = 30 + (seed * 3) % 40;
        tr.rows = 1 + seed % 4;
        run_traffic(&mut rig, &mut tr, ops, 6_000_000);
        check_clean(&rig, &format!("{} seed {seed}", base.label()));
        assert!(rig.reads_ok > 20, "{} seed {seed}: only {} reads checked", base.label(), rig.reads_ok);
        reads += rig.reads_ok;
        refs += rig.mc.stats.refabs + rig.mc.stats.refpbs;
    }
    (reads, refs)
}

#[test]
fn random_traffic_is_clean_20_seeds_all_configurations_all_bank_refresh() {
    for s in configs() {
        let (reads, refs) = sweep(&s, 20, 2500);
        eprintln!("{}: 20 seeds, {reads} reads checked, {refs} refreshes", s.label());
        assert!(refs >= 20, "{}: only {refs} refreshes", s.label());
    }
}

#[test]
fn random_traffic_is_clean_20_seeds_per_bank_refresh() {
    for s in configs() {
        let s = Spec { refresh: RefreshMode::PerBank, ..s };
        let (reads, refs) = sweep(&s, 20, 2500);
        eprintln!("{}: 20 seeds, {reads} reads checked, {refs} refreshes", s.label());
        assert!(refs >= 80, "{}: only {refs} refreshes", s.label());
    }
}

#[test]
fn phy_initiated_updates_under_load_are_acknowledged_and_clean() {
    for s in configs() {
        let mut rig = Rig::new(&s);
        let mut tr = Traffic::new(31, rig.mc.p.banks());
        let mut pending = None;
        let mut sent = 0;
        let mut next_upd = 1_500;
        while sent < 8000 && rig.steps < 6_000_000 {
            if rig.steps >= next_upd {
                rig.phy.request_phyupd();
                next_upd += 700;
            }
            let (r, e) = pending.take().unwrap_or_else(|| tr.next());
            match rig.mc.submit(r) {
                Ok(()) => {
                    if let Some(d) = e {
                        rig.expect_read(r.id, d);
                    }
                    sent += 1;
                }
                Err(r) => pending = Some((r, e)),
            }
            rig.step();
        }
        rig.drain(400_000);
        check_clean(&rig, &format!("{} phy updates", s.label()));
        let resp = rig.mc.p.tphyupd_resp;
        assert!(rig.phyupd_lat.len() >= 3, "{}: only {} updates", s.label(), rig.phyupd_lat.len());
        assert!(rig.phyupd_lat.iter().all(|&l| l <= resp), "{}: ack latencies {:?} > tphyupd_resp {resp}", s.label(), rig.phyupd_lat);
        eprintln!("{}: {} PHY updates, ack latency max {} (tphyupd_resp {resp}) DFI clocks", s.label(), rig.phyupd_lat.len(), rig.phyupd_lat.iter().max().unwrap());
    }
}

#[test]
fn derived_parameters_are_listed() {
    for s in configs() {
        let rig = Rig::new(&s);
        let p = &rig.mc.p;
        eprintln!("{}: rate {} WL {} RL {} wrlat {} rden {} bw {} wckpst {} tRCD {} tRAS {} tRPpb {} tRRD {} tFAW {} tRFCab {}", s.label(), p.rate, p.wl, p.rl, p.tphy_wrlat, p.trddata_en, p.bw, p.wckpst, p.nck("tRCD"), p.nck("tRAS"), p.nck("tRPpb"), p.nck("tRRD"), p.nck("tFAW"), p.nck("tRFCab"));
        assert!(p.tphy_wrlat >= 0 && p.tphy_wrlat < 1000, "{}: write latency {}", s.label(), p.tphy_wrlat);
    }
}

#[test]
fn single_bank_and_bank_group_streams_are_clean() {
    // one bank (tRC / tRAS / tRP bound), and BG mode traffic confined to one bank group (the same-BG limits tCCD / tWTR_L)
    for s in [Spec::new(1, 4, 1250, 6400, Org::Bg), Spec::new(1, 2, 1250, 6400, Org::B16)] {
        let mut rig = Rig::new(&s);
        let mut tr = Traffic::new(99, rig.mc.p.banks());
        tr.only_bank = Some(3);
        tr.rows = 4;
        run_traffic(&mut rig, &mut tr, 1500, 6_000_000);
        check_clean(&rig, &format!("{} one bank", s.label()));
    }
}
