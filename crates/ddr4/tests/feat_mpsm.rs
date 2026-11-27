// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Maximum power saving mode (§4.29): entry, CKE toggling in the mode, exit with the clock restarted, data loss,
//! and one negative / boundary positive per feature-owned rule (tMPED, tCKMPE, tCKMPX, tXMP, tXMPDLL, tMPX_S,
//! tMPX_HH, tMPX_LH, MPSM(sequence)).

mod common;
mod featutil;
use common::*;
use ddr4::{Addr, Bits, Rule};
use featutil::*;

const NOP_A: u32 = 7 << 14;

/// The MPSM entry MRS (MR4 A1 = 1) and DES until the mode is fully entered; returns the MRS edge.
fn enter(h: &mut Harness) -> u64 {
    let c = mrs_with(h, 4, |op| op | 2);
    let m = h.tick(c);
    let need = nck(h, "tMPED").max(nck(h, "tCKMPE"));
    h.until(m + need + 2);
    m
}

/// How the clock restarts and the mode is left (all times in ps).
#[derive(Clone)]
struct Exit {
    /// Good clock periods before the CKE rising edge.
    good: u64,
    /// CS_n low this long before the CKE rising edge (set-up).
    cs_setup: u64,
    /// CS_n low this long after it (NOP window).
    lh: u64,
    /// The anchor command edge is this long after the CKE rising edge (the actual tXMP of the system).
    anchor_el: u64,
    /// Commands at `anchor - clocks` (clocks before the anchor edge), as (clocks, command).
    cmds: Vec<(u64, Cmd)>,
    /// The first period after the restart is tCK + this many ps (0 = nominal; tJIT(per)_tot max / min probe).
    period_delta: i64,
}

/// Stop the clock in MPSM with CKE toggling low, restart it, raise CKE with CS_n low (exit), NOPs while CS_n is low,
/// then commands at the given edges. Returns the CKE rising edge time.
fn exit(h: &mut Harness, x: &Exit) -> u64 {
    let tck = h.tck;
    h.at(h.t + 1_000, |p| p.cke = Bits::known(0));
    h.cke = false;
    let j = x.good;
    // The clock restarts `j` periods before the CKE edge, which sits 5/8 of a period after the j-th restart edge
    // (well away from the clock edges for tIS/tIH); the periods after it are lengthened within tJIT(per) so that
    // the anchor edge falls exactly `anchor_el` after the CKE edge.
    let te = h.t + 5_000_000;
    let a0 = te - j * tck - 5 * tck / 8;
    assert!(a0 > h.t + 2_000_000, "restart would be too early");
    let jmax = h
        .dev
        .timings()
        .param("tJIT(per)_tot")
        .unwrap()
        .max
        .time()
        .unwrap()
        .ps as u64;
    let r_t = te + x.anchor_el;
    let first_after = a0 + (j + 1) * tck;
    let delta = (r_t - first_after) % tck;
    let mut rises: Vec<u64> = (0..=j)
        .map(|i| (a0 + i * tck).wrapping_add_signed(if i == 0 { -x.period_delta } else { 0 }))
        .collect();
    let mut next = first_after;
    let mut left = delta;
    while next < te + x.lh + 2 * tck || left > 0 {
        rises.push(next);
        let add = left.min(jmax);
        left -= add;
        next += tck + add;
    }
    h.cke = true;
    let rest = raw_edges(
        h,
        &rises,
        vec![
            ev(te - x.cs_setup, |p| {
                p.cs_n = Bits::known(0);
                p.a = Bits::known(NOP_A);
            }),
            ev(te, |p| p.cke = Bits::known(1)),
            ev(te + x.lh, |p| {
                p.cs_n = Bits::known(1);
                p.a = Bits::known(0);
            }),
        ],
    );
    assert!(rest.is_empty(), "events beyond the raw window");
    h.next_rise = next;
    // The anchor edge: r_t is on the grid.
    assert_eq!((r_t - h.next_rise) % tck, 0, "anchor off the clock grid");
    let anchor = h.dev.cycle() + 1 + (r_t - h.next_rise) / tck;
    let mut cmds = x.cmds.clone();
    cmds.sort_by_key(|c| std::cmp::Reverse(c.0));
    for (j, c) in cmds {
        h.at_cycle(anchor - j, c);
    }
    te
}

/// The default exit: everything at its limit.
fn limits(h: &Harness) -> Exit {
    let t = h.dev.timings();
    Exit {
        good: t.t("tCKMPX").nck as u64,
        cs_setup: t.t("tMPX_S").ps as u64,
        lh: 12_000,
        anchor_el: t.t("tXMP").ps as u64,
        cmds: vec![(0, act0())],
        period_delta: 0,
    }
}

fn fresh() -> Harness {
    ready24()
}

#[test]
fn mpsm_values_of_the_registry() {
    let h = fresh();
    let t = h.dev.timings();
    // tMPED = tCKMPE = tMOD + tCPDED, tCKMPX = tCKSRX, tXMP = tXS, tXMPDLL = tXMP + tXSDLL, tMPX_S = tIS + tIH
    assert_eq!(t.t("tMPED").nck, t.t("tMOD").nck + t.t("tCPDED").nck);
    assert_eq!(t.t("tCKMPE").nck, t.t("tMPED").nck);
    assert_eq!(t.t("tCKMPX").nck, t.t("tCKSRX").nck);
    assert_eq!(t.t("tXMP").ps, t.t("tXS").ps);
    assert_eq!(t.t("tXMPDLL").ps, t.t("tXMP").ps + t.t("tXSDLL").ps);
}

/// The restart clock counts as stable for tCKMPX while every period is inside tCK(abs) = tCK + tJIT(per)_tot: a
/// period at the limit is good, one ps outside it restarts the count (and is a tCK(abs) violation as well).
#[test]
fn mpsm_clock_stability_follows_the_tck_abs_limits_to_the_ps() {
    for max_side in [true, false] {
        for bad in [false, true] {
            let mut h = fresh();
            enter(&mut h);
            let mut x = limits(&h);
            let p = h.dev.timings().param("tJIT(per)_tot").unwrap();
            let (jmin, jmax) = (p.min.time().unwrap().ps, p.max.time().unwrap().ps);
            x.period_delta = if max_side { jmax + bad as i64 } else { jmin - bad as i64 };
            exit(&mut h, &x);
            h.des(4);
            let r = h.rules();
            if bad {
                assert!(r.contains(&Rule::tCKMPX), "max {max_side}: {}", h.fmt_viol());
            } else {
                assert!(!r.contains(&Rule::tCKMPX), "max {max_side}: {}", h.fmt_viol());
            }
        }
    }
}

/// Enter, leave (clock stopped, CKE toggled, restarted, exit with NOPs), use the device again: MR4 A1 is cleared
/// and the array reads X (no retention).
#[test]
fn mpsm_entry_and_exit() {
    let mut h = fresh();
    h.dev.memory_mut().backdoor_write(
        Addr {
            bg: 0,
            ba: 0,
            row: 1,
            col: 0,
        },
        &[1, 2, 3, 4, 5, 6, 7, 8],
    );
    assert!(!h.dev.mode_registers().max_power_down());
    enter(&mut h);
    assert!(h.dev.mode_registers().max_power_down());
    let x = limits(&h);
    exit(&mut h, &x);
    h.des(4);
    h.assert_clean();
    assert!(!h.dev.mode_registers().max_power_down(), "MR4 A1 is cleared on exit");
    // data retention is not guaranteed: the array reads X after the exit
    let w = h.dev.memory().read(Addr {
        bg: 0,
        ba: 0,
        row: 1,
        col: 0,
    });
    assert_eq!(w.unk, 0xff);
    assert_eq!(h.dev.bank_state(0, 0) as u8, ddr4::BankState::Activating as u8);
}

#[test]
fn mpsm_can_retain_data_by_option() {
    let opts = ddr4::Options::fast_init(20_000, 20_000);
    let cfg = ddr4::Config::with_options(
        ddr4::Width::X8,
        ddr4::Density::Gb8,
        "DDR4-2400R",
        833,
        opts,
    )
    .unwrap();
    let mut h = Harness::new(cfg);
    h.dev.add_feature(Box::new(
        ddr4::features::mpsm::Mpsm::default().retaining(true),
    ));
    h.init(&MrSetup::default());
    h.dev.memory_mut().backdoor_write(
        Addr {
            bg: 0,
            ba: 0,
            row: 1,
            col: 0,
        },
        &[9, 8, 7, 6, 5, 4, 3, 2],
    );
    enter(&mut h);
    let x = limits(&h);
    exit(&mut h, &x);
    h.des(4);
    h.assert_clean();
    let w = h.dev.memory().read(Addr {
        bg: 0,
        ba: 0,
        row: 1,
        col: 0,
    });
    assert_eq!((w.val, w.unk), (9, 0));
}

/// CKE toggling in the mode with CS_n high at the rising edge keeps the device in MPSM (§4.29.3).
#[test]
fn mpsm_cke_toggle_with_cs_high_stays_in_the_mode() {
    let mut h = fresh();
    enter(&mut h);
    let t0 = h.t;
    let setup = h.dev.timings().t("tMPX_S").ps as u64;
    let hold = h.dev.timings().t("tXP").ps as u64;
    let _ = setup;
    h.at(t0 + 1_000, |p| p.cke = Bits::known(0));
    h.at(t0 + 100_000, |p| p.cke = Bits::known(1));
    h.at(t0 + 100_000 + hold + 5_000, |p| p.cs_n = Bits::known(0));
    h.at(t0 + 200_000, |p| p.cs_n = Bits::known(1));
    assert!(h.dev.mode_registers().max_power_down());
    h.assert_clean();
}

// ------------------------------------------------------------------------------------------------ CHK

fn mpsm_cases() -> Vec<Case> {
    let mut v: Vec<Case> = Vec::new();
    macro_rules! case {
        ($rule:expr, $shadow:expr, $f:expr) => {
            v.push(($rule, $shadow, Box::new($f)));
        };
    }
    // Only DES until tMPED after the entry MRS.
    case!(Rule::tMPED, &[], |bad| {
        let mut h = fresh();
        let c = mrs_with(&h, 4, |op| op | 2);
        let m = h.tick(c);
        let t = nck(&h, "tMPED");
        h.at_cycle(gap(m, t, bad), act0());
        h.des(2);
        h
    });
    // The clock must stay valid for tCKMPE after the entry MRS.
    case!(Rule::tCKMPE, &[Rule::tCK_abs], |bad| {
        let mut h = fresh();
        let c = mrs_with(&h, 4, |op| op | 2);
        let m = h.tick(c);
        let t = nck(&h, "tCKMPE");
        h.until(m + t + 1 - bad as u64);
        h.stop_clock(2_000_000);
        h.des(4);
        h
    });
    // CS_n low at least tMPX_S before the CKE rising edge that exits.
    case!(Rule::tMPX_S, &[], |bad| {
        let mut h = fresh();
        enter(&mut h);
        let mut x = limits(&h);
        x.cs_setup -= bad as u64;
        exit(&mut h, &x);
        h.des(4);
        h
    });
    // The clock stable tCKMPX before the exit.
    case!(Rule::tCKMPX, &[], |bad| {
        let mut h = fresh();
        enter(&mut h);
        let mut x = limits(&h);
        x.good -= bad as u64;
        exit(&mut h, &x);
        h.des(4);
        h
    });
    // CS_n low for at least 12 ns after the CKE rising edge.
    case!(Rule::tMPX_LH, &[], |bad| {
        let mut h = fresh();
        enter(&mut h);
        let mut x = limits(&h);
        x.lh = 12_000 - bad as u64;
        exit(&mut h, &x);
        h.des(4);
        h
    });
    // Valid commands tXMP after the CKE rising edge (tXS(min)).
    case!(Rule::tXMP, &[], |bad| {
        let mut h = fresh();
        enter(&mut h);
        let mut x = limits(&h);
        x.anchor_el -= bad as u64;
        exit(&mut h, &x);
        h.des(4);
        h
    });
    // CS_n high for tMPX_HH = tXP after a CKE rising edge that keeps the mode.
    case!(Rule::tMPX_HH, &[], |bad| {
        let mut h = fresh();
        enter(&mut h);
        let t0 = h.t;
        let hold = h.dev.timings().t("tXP").ps as u64;
        let te = t0 + 100_000;
        h.at(t0 + 1_000, |p| p.cke = Bits::known(0));
        h.at(te, |p| p.cke = Bits::known(1));
        h.at(te + hold - bad as u64, |p| p.cs_n = Bits::known(0));
        h.at(te + hold + 5_000, |p| p.cs_n = Bits::known(1));
        h
    });
    // CA parity, CAL and gear-down must be disabled before the entry MRS.
    case!(Rule::mpsm_seq, &[], |bad| {
        let mut h = featured(ddr4::Width::X8, ddr4::Density::Gb8, "DDR4-2400R", 833);
        h.init(&MrSetup {
            pl: bad as u32, // MR5 C/A parity latency code 1 = 4 clocks
            ..MrSetup::default()
        });
        h.assert_clean();
        enter(&mut h);
        h
    });
    // Commands that need a locked DLL tXMPDLL after it.
    case!(Rule::tXMPDLL, &[], |bad| {
        let mut h = fresh();
        enter(&mut h);
        let mut x = limits(&h);
        let dll = h.dev.timings().t("tXMPDLL").ps as u64;
        let trcd = h.dev.timings().core.trcd.nck as u64;
        x.anchor_el = dll - bad as u64;
        // ACT one tRCD (rounded up in clocks) + before the read, both after tXMP.
        x.cmds = vec![
            (
                trcd + 2,
                act0(),
            ),
            (
                0,
                Cmd::Rd {
                    bg: 0,
                    ba: 0,
                    col: 0,
                    ap: false,
                    bc4: Some(false),
                },
            ),
        ];
        exit(&mut h, &x);
        h.des(60);
        h
    });
    v
}

/// The maximum of tMPX_LH (tXMP - 10 ns, tXMP being the actual exit time) as its own list.
fn mpsm_lh_max_cases() -> Vec<Case> {
    let f: Box<dyn Fn(bool) -> Harness> = Box::new(|bad| {
        // At 938 ps the CS_n edge at tXMP - 10 ns falls clear of the clock edges (at 833 ps it lands 4 ps before one).
        let mut h = featured(ddr4::Width::X8, ddr4::Density::Gb8, "DDR4-2400R", 938);
        h.init(&MrSetup::default());
        h.assert_clean();
        enter(&mut h);
        let mut x = limits(&h);
        x.lh = x.anchor_el - 10_000 + bad as u64;
        exit(&mut h, &x);
        h.des(4);
        h
    });
    vec![(Rule::tMPX_LH, &[], f)]
}

#[test]
fn chk_mpsm_rules() {
    run_cases(&mpsm_cases());
    run_cases(&mpsm_lh_max_cases());
}

#[test]
fn chk_mpsm_rules_are_covered() {
    assert_covers(
        &mpsm_cases(),
        &[
            Rule::tMPED,
            Rule::tCKMPE,
            Rule::tMPX_S,
            Rule::tCKMPX,
            Rule::tMPX_LH,
            Rule::tMPX_HH,
            Rule::mpsm_seq,
            Rule::tXMP,
            Rule::tXMPDLL,
        ],
    );
}
