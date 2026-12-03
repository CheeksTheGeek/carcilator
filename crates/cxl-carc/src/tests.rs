// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Rust host and device scenario programs back to back, without Carcilator: the same code the foreign module runs, for fast iteration and as a test of the fault table.
//! `MATRIX` is the list of fault runs of `tools/cxl/run_all.sh` (rr configurations): each must be caught by exactly the rule listed.

use crate::scenario::Scenario;
use cxl::flex::*;
use cxl::mon::Beat;
use cxl::port::*;

/// Run both roles for at most `cycles` clocks with the named faults armed on one side; (finished, ok, rule IDs, status).
pub fn run(prog: u32, pcie_flit: bool, fault_dn: &str, fault_up: &str, cycles: u64) -> (bool, bool, Vec<&'static str>, String) {
    run_c(1, prog, pcie_flit, fault_dn, fault_up, cycles, &[], &[])
}

/// `run` with a seed and with the n-th 68B cachemem frame the host sends / receives corrupted.
#[allow(clippy::too_many_arguments)]
pub fn run_c(seed: u64, prog: u32, pcie_flit: bool, fault_dn: &str, fault_up: &str, cycles: u64, corrupt_dn: &[u64], corrupt_up: &[u64]) -> (bool, bool, Vec<&'static str>, String) {
    run_i(seed, prog, pcie_flit, fault_dn, fault_up, cycles, corrupt_dn, corrupt_up, None)
}

/// `run_c` with Link IDE for CXL.cachemem on both ends.
#[allow(clippy::too_many_arguments)]
pub fn run_i(seed: u64, prog: u32, pcie_flit: bool, fault_dn: &str, fault_up: &str, cycles: u64, corrupt_dn: &[u64], corrupt_up: &[u64], ide: Option<cxl::ide::IdeMode>) -> (bool, bool, Vec<&'static str>, String) {
    let caps = bits::IO | bits::MEM | bits::CACHE | bits::CXL68;
    let ctx = Ctx { pcie_flit, ..Ctx::default() };
    let mut cfgs = [PortCfg::new(Dir::Dn, caps, ctx), PortCfg::new(Dir::Up, caps, ctx)];
    cfgs[0].ide = ide;
    cfgs[1].ide = ide;
    let mut scen = [Scenario::new(prog, seed), Scenario::new(prog, seed)];
    let names = [fault_dn, fault_up];
    for i in 0..2 {
        for n in names[i].split(',').filter(|n| !n.is_empty()) {
            let k = cxl::faults::apply_cfg(n, &mut cfgs[i]) | cxl::faults::NAMES.contains(&n) | scen[i].arm(n);
            assert!(k, "unknown fault {n}");
        }
    }
    let mut sides = [HostSide::new(cfgs[0].clone()), HostSide::new(cfgs[1].clone())];
    for i in 0..2 {
        for n in names[i].split(',').filter(|n| !n.is_empty()) {
            cxl::faults::apply_port(n, &mut sides[i].port);
        }
    }
    sides[0].corrupt_dn = corrupt_dn.iter().copied().collect();
    sides[0].corrupt_up = corrupt_up.iter().copied().collect();
    let mut tx = [Beat::IDLE, Beat::IDLE];
    let mut settle = None;
    for c in 0..cycles {
        let now = c * 1000;
        let rx0 = tx[1];
        let rx1 = tx[0];
        tx[0] = sides[0].step(rx0, now);
        tx[1] = sides[1].step(rx1, now);
        scen[0].step(&mut sides[0], now);
        scen[1].step(&mut sides[1], now);
        if settle.is_none() && !sides[0].mon.ids().is_empty() {
            settle = Some(c);
        }
        if scen[0].finished() || settle.is_some_and(|s| c > s + 4000) {
            break;
        }
    }
    let viol = sides[0].mon.violations().iter().take(3).map(|(r, t, m)| format!("{} t={t} {m}", r.id())).collect::<Vec<_>>().join(" ;; ");
    (scen[0].finished(), scen[0].ok(), sides[0].mon.ids(), scen[0].status(&sides[0]) + " | " + &scen[0].counters(&sides[0]) + " || " + &viol)
}

#[test]
fn stack_clean() {
    let (fin, ok, ids, st) = run(2, true, "", "", 1_500_000);
    assert!(fin && ok && ids.is_empty(), "finished {fin} ok {ok} ids {ids:?} {st}");
}

#[test]
fn stack_clean_for_type_1_and_type_3() {
    for t in ["devtype_1", "devtype_3"] {
        // the same fault name arms both sides (the host reads the type from its own copy)
        let (fin, ok, ids, st) = run(2, true, t, t, 1_500_000);
        assert!(fin && ok && ids.is_empty(), "{t}: finished {fin} ok {ok} ids {ids:?} {st}");
    }
}

/// The whole stack of a Type 3 device in 68B Flit mode: CXL.io enumeration, BAR, HDM decoder programming, mailbox and GPF over the PCIe non-Flit data link layer, CXL.mem in 68B flits.
#[test]
fn stack_clean_in_68b_for_type_3() {
    let (fin, ok, ids, st) = run(2, false, "devtype_3", "devtype_3", 2_500_000);
    assert!(fin && ok && ids.is_empty(), "finished {fin} ok {ok} ids {ids:?} {st}");
}

/// Link IDE on a whole stack run (the Carcilator `rr68` IDE runs, in process): the mirror in the monitor and the receiving port agree with the transmitter.
#[test]
fn stack_clean_with_link_ide() {
    for mode in [cxl::ide::IdeMode::Containment, cxl::ide::IdeMode::Skid] {
        for prog in [1, 2] {
            let (fin, ok, ids, st) = run_i(1, prog, false, if prog == 2 { "devtype_3" } else { "" }, if prog == 2 { "devtype_3" } else { "" }, 2_500_000, &[], &[], Some(mode));
            assert!(fin && ok && ids.is_empty(), "{mode:?} prog {prog}: finished {fin} ok {ok} ids {ids:?} {st}");
        }
    }
}

#[test]
fn mem_reads_clean_in_68b_and_256b() {
    for pf in [false, true] {
        let (fin, ok, ids, st) = run(1, pf, "", "", 400_000);
        assert!(fin && ok && ids.is_empty(), "pcie_flit {pf}: finished {fin} ok {ok} ids {ids:?} {st}");
    }
}

#[test]
fn twenty_seeds_clean() {
    for seed in 1..=20u64 {
        let (fin, ok, ids, st) = run_c(seed, 2, true, "", "", 1_500_000, &[], &[]);
        assert!(fin && ok && ids.is_empty(), "seed {seed}: finished {fin} ok {ok} ids {ids:?} {st}");
        for pf in [false, true] {
            let (fin, ok, ids, st) = run_c(seed, 1, pf, "", "", 400_000, &[30 + seed % 4], &[34 + seed % 5]);
            assert!(fin && ok && ids.is_empty(), "seed {seed} pf {pf}: finished {fin} ok {ok} ids {ids:?} {st}");
        }
    }
}

/// (program, PCIe Flit mode, host fault, device fault, corrupt host frames, corrupt device frames, the one rule that must be reported)
pub type Case = (u32, bool, &'static str, &'static str, &'static [u64], &'static [u64], &'static str);

pub const MATRIX: &[Case] = &[
    (1, false, "", "fb_bad_vendor", &[], &[], "CXL-FB1"),
    (1, true, "", "fb_bad_vendor", &[], &[], "CXL-FB1"),
    (1, false, "am_flits_early", "", &[], &[], "CXL-AM5"),
    (1, true, "am_flits_early", "", &[], &[], "CXL-AM5"),
    (1, false, "", "am_unprompted_status", &[], &[], "CXL-AM13"),
    (1, false, "fl_proto_id_half", "", &[], &[], "CXL-FL12"),
    (1, false, "ll_protocol_before_init", "", &[], &[], "CXL-LL1"),
    (1, false, "ll_init_twice", "", &[], &[], "CXL-LL3"),
    (1, false, "", "ll_ak_early", &[], &[], "CXL-LL8"),
    (1, false, "ll_ack_wrong_eseq", "", &[12], &[], "CXL-RT5"),
    (1, true, "", "x2_bad_crd", &[], &[], "CXL-XF3"),
    (1, true, "x2_empty_with_crd", "", &[], &[], "CXL-XF4"),
    (2, true, "", "io_locator_wrong_id", &[], &[], "CXL-IO17"),
    (2, true, "", "io_wrong_dvsec_vendor", &[], &[], "CXL-IO1"),
    (2, true, "", "io_hdm_count_zero", &[], &[], "CXL-IO3"),
    (2, true, "", "dv_count_12", &[], &[], "CXL-DV1"),
    (2, true, "", "dv_wrong_dpa", &[], &[], "CXL-DV8"),
    (2, true, "", "dv_miss_zero", &[], &[], "CXL-DV11"),
    (2, true, "", "dv_nxm_clear", &[], &[], "CXL-DV14"),
    (2, true, "", "dv_array_header", &[], &[], "CXL-DV15"),
    (2, true, "", "dv_mailbox_type", &[], &[], "CXL-DV16"),
    (2, true, "", "dv_no_hdm", &[], &[], "CXL-DV19"),
    (2, true, "", "cm_ndr_opcode", &[], &[], "CXL-CM7"),
    (2, true, "", "cm_tag", &[], &[], "CXL-CM9"),
    (2, true, "devtype_3", "devtype_3,cache_on_t3", &[], &[], "CXL-DV18"),
    (2, true, "ca_go_state", "", &[], &[], "CXL-CA7"),
    (2, true, "ca_snoop_twice", "", &[], &[], "CXL-CA10"),
];

#[test]
fn fault_matrix_each_caught_by_exactly_its_rule() {
    let mut bad = vec![];
    for (prog, pf, dn, up, cd, cu, want) in MATRIX {
        let (_, _, ids, st) = run_c(1, *prog, *pf, dn, up, if *prog == 2 { 1_500_000 } else { 400_000 }, cd, cu);
        if ids != vec![*want] {
            bad.push(format!("prog {prog} pf {pf} dn '{dn}' up '{up}': wanted [{want}] got {ids:?} {}", st.split(" || ").nth(1).unwrap_or("")));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// Link IDE mixed with CRC errors on the wire (CXL 11.3: link retry comes first, only flits that pass the CRC are decrypted; the retry buffer holds the encrypted flit): the monitor's
/// mirror and the receivers stay in step through single, burst and both-direction corruption, in both modes, reads only and the whole stack. The stale wire image of the checker
/// (replayed control flits compared with the image of the last protocol flit: CXL-RT6) is the defect this sweep caught.
#[test]
fn link_ide_with_crc_errors_stays_in_step() {
    let pats: [(&[u64], &[u64]); 8] = [(&[30], &[]), (&[], &[34]), (&[30, 31], &[]), (&[30], &[34]), (&[12], &[]), (&[40, 41, 42], &[36]), (&[9, 20, 33, 47], &[11, 25, 39]), (&[60, 61], &[58, 59, 60])];
    let mut bad = vec![];
    for mode in [cxl::ide::IdeMode::Containment, cxl::ide::IdeMode::Skid] {
        for (cd, cu) in pats {
            for seed in 1..=3u64 {
                let (fin, ok, ids, st) = run_i(seed, 1, false, "", "", 400_000, cd, cu, Some(mode));
                if !(fin && ok && ids.is_empty()) {
                    bad.push(format!("{mode:?} dn{cd:?} up{cu:?} seed {seed}: fin {fin} ok {ok} ids {ids:?} {st}"));
                }
            }
        }
        for seed in 1..=2u64 {
            let (fin, ok, ids, st) = run_i(seed, 2, false, "devtype_3", "devtype_3", 2_500_000, &[40, 80], &[50, 90], Some(mode));
            if !(fin && ok && ids.is_empty()) {
                bad.push(format!("{mode:?} whole stack seed {seed}: fin {fin} ok {ok} ids {ids:?} {st}"));
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
