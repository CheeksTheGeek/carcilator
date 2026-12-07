// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Programmable preambles (§4.20) and read preamble training (§4.20.3), equalization mode registers (§4.34), TDQS
//! (§4.11).

mod common;
mod featutil;
use common::*;
use ddr4::features::equalization::{Equalization, ctle_code};
use ddr4::{Addr, Bits, Config, Density, Options, Rule, Width, Wpre2Cwl, mr, speedbin};
use featutil::*;

fn rd0() -> Cmd {
    Cmd::Rd {
        bg: 0,
        ba: 0,
        col: 0,
        ap: false,
        bc4: Some(false),
    }
}

// ------------------------------------------------------------------------------------------------ preambles

/// The first clock (relative to the read command) at which the device drives DQS, with a 1 or 2 tCK preamble.
fn first_dqs_tick(rpre2: bool) -> (u64, u64) {
    let mut h = featured(Width::X8, Density::Gb8, "DDR4-2400R", 833);
    h.init(&MrSetup {
        rpre2,
        ..MrSetup::default()
    });
    h.assert_clean();
    let a = h.tick(act0());
    h.until(a + h.dev.timings().core.trcd.nck as u64);
    let r = h.tick(rd0());
    let rl = h.dev.latency().rl() as u64;
    let mut first = None;
    for k in 1..rl + 8 {
        h.tick(Cmd::Des);
        if first.is_none() && h.dev.outputs().dqs_oe != 0 {
            first = Some(k);
        }
    }
    let _ = r;
    (first.unwrap(), rl)
}

#[test]
fn read_preamble_is_one_or_two_clocks() {
    let (k1, rl) = first_dqs_tick(false);
    assert_eq!(k1, rl - 1, "1 tCK: DQS leaves Hi-Z one clock before the first data edge");
    let (k2, _) = first_dqs_tick(true);
    assert_eq!(k2, rl - 2, "2 tCK: two clocks before (tLZ(DQS) at RL-2, §4.24.1.3)");
}

/// 2 tCK write preamble: tWTR + 1 nCK, WR + 1, tCCD = 5 rejected (core rules); the legal CWLs are the same under
/// either reading of the CWL adjustment for every grade that has a 2 tCK preamble (MR2 encodes only even CWLs
/// there), so `Wpre2Cwl::OnePlus` changes nothing at DDR4-2400 and up.
#[test]
fn wpre2_cwl_readings_agree_where_two_tck_is_legal() {
    for bin in ["DDR4-2400R", "DDR4-2666V", "DDR4-2933Y", "DDR4-3200AA"] {
        let tck = Config::bin_tck_ps(bin).unwrap();
        let t21 = Config::new(Width::X8, Density::Gb8, bin, tck).unwrap();
        let one = Config::with_options(
            Width::X8,
            Density::Gb8,
            bin,
            tck,
            Options {
                wpre2_cwl: Wpre2Cwl::OnePlus,
                ..Options::default()
            },
        )
        .unwrap();
        let a = speedbin::legal_cwls(&t21, true);
        let b = speedbin::legal_cwls(&one, true);
        assert!(!a.is_empty());
        assert_eq!(a, b, "{bin}");
        // 2 tCK CWLs exceed the 1 tCK ones by at least one clock
        let base = speedbin::legal_cwls(&t21, false);
        assert!(a.iter().all(|c| *c > *base.iter().min().unwrap()), "{bin}");
    }
}

// ------------------------------------------------------------------------------------------------ read preamble training

fn mpr_on(h: &mut Harness) -> u64 {
    let c = mrs_with(h, 3, |op| op | 1 << 2);
    let m = h.tick(c);
    h.until(m + nck(h, "tMOD"));
    m
}

#[test]
fn read_preamble_training_drives_dqs_after_the_mrs() {
    let mut h = ready24();
    mpr_on(&mut h);
    let c = mrs_with(&h, 4, |op| op | 1 << 10);
    let m = h.tick(c);
    let _ = m;
    let t_mrs = h.t - h.tck / 2;
    assert_eq!(h.dev.outputs().dqs_oe, 0);
    let mut start = None;
    for _ in 0..(nck(&h, "tMOD") + 10) {
        let e = h.tick(Cmd::Des);
        if start.is_none() && h.dev.outputs().dqs_oe != 0 {
            let _ = e;
            start = Some(h.t - h.tck / 2);
        }
    }
    let t = start.expect("DQS is driven");
    // tSDO (max) = tMOD + 9 ns, no minimum
    let tmod = h.dev.timings().t("tMOD").ps as u64;
    assert!(t - t_mrs <= tmod + 9_000, "tSDO: {} ps", t - t_mrs);
    // static preamble level: DQS_t low, DQS_c high
    let o = h.dev.outputs();
    assert_eq!((o.dqs_t.val & 1, o.dqs_c.val & 1), (0, 1));
    // leaving the training releases DQS
    let c = mrs_with(&h, 4, |op| op & !(1 << 10));
    h.tick(c);
    h.des(4);
    assert_eq!(h.dev.outputs().dqs_oe, 0);
    h.assert_clean();
}

fn rpt_cases() -> Vec<Case> {
    let mut v: Vec<Case> = Vec::new();
    macro_rules! case {
        ($rule:expr, $shadow:expr, $f:expr) => {
            v.push(($rule, $shadow, Box::new($f)));
        };
    }
    // Read preamble training is legal only in MPR mode.
    case!(Rule::rpt_mode, &[], |bad| {
        let mut h = ready24();
        if !bad {
            mpr_on(&mut h);
        }
        let c = mrs_with(&h, 4, |op| op | 1 << 10);
        h.tick(c);
        h.des(40);
        h
    });
    v
}

#[test]
fn chk_rpt_rules() {
    run_cases_both(rpt_cases);
}

#[test]
fn chk_rpt_rules_are_covered() {
    assert_covers(&rpt_cases(), &[Rule::rpt_mode]);
    // tSDO has no violation to report (a device output guarantee, asserted above)
    let _ = Rule::tRPRE_training;
}

#[test]
fn only_reads_and_mrs_while_training() {
    let mut h = ready24();
    mpr_on(&mut h);
    let c = mrs_with(&h, 4, |op| op | 1 << 10);
    let m = h.tick(c);
    h.until(m + nck(&h, "tMOD"));
    h.assert_clean();
    h.tick(act0());
    h.des(4);
    assert!(h.rules().contains(&Rule::rpt_mode), "{}", h.fmt_viol());
}

// ------------------------------------------------------------------------------------------------ equalization

#[test]
fn rx_ctle_settings_are_stored() {
    let mut h = ready24();
    assert_eq!(h.dev.feature::<Equalization>().unwrap().current(), 0, "vendor optimized default");
    let mut seen = vec![];
    for code in [3u32, 7, 0, 5, 5, 1] {
        let c = mrs_with(&h, 1, |op| {
            // A13 A6 A5 = code
            (op & !(1 << 13 | 1 << 6 | 1 << 5))
                | ((code >> 2) & 1) << 13
                | ((code >> 1) & 1) << 6
                | (code & 1) << 5
        });
        let m = h.tick(c);
        h.until(m + nck(&h, "tMOD"));
        assert_eq!(ctle_code(h.dev.mode_registers().op[1]) as u32, code);
        assert_eq!(h.dev.feature::<Equalization>().unwrap().current() as u32, code);
        if seen.last() != Some(&code) {
            seen.push(code);
        }
    }
    h.assert_clean();
    let got: Vec<u32> = h
        .dev
        .feature::<Equalization>()
        .unwrap()
        .settings()
        .iter()
        .map(|c| *c as u32)
        .collect();
    assert_eq!(got, seen);
    // the generated table agrees on the bit positions of the field
    let f = mr::field(1, "Rx CTLE");
    assert_eq!(f.bits, &["A13", "A6", "A5"]);
}

// ------------------------------------------------------------------------------------------------ TDQS

#[test]
fn tdqs_enables_termination_and_disables_dm_dbi() {
    let mut h = ready24();
    assert!(!h.dev.outputs().tdqs_oe);
    let c = mrs_with(&h, 1, |op| op | 1 << 11);
    let m = h.tick(c);
    h.until(m + nck(&h, "tMOD"));
    assert!(h.dev.outputs().tdqs_oe);
    h.assert_clean();
    let c = mrs_with(&h, 1, |op| op & !(1 << 11));
    let m = h.tick(c);
    h.until(m + nck(&h, "tMOD"));
    assert!(!h.dev.outputs().tdqs_oe);
}

/// TDQS enabled: DM is not supported; a DM_n low on write data does not mask (the core also reports the MR
/// combination when DM is enabled together with TDQS).
#[test]
fn tdqs_ignores_dm_on_writes() {
    for tdqs in [false, true] {
        let mut h = featured(Width::X8, Density::Gb8, "DDR4-2400R", 833);
        h.init(&MrSetup {
            dm: true,
            ..MrSetup::default()
        });
        h.assert_clean();
        if tdqs {
            let c = mrs_with(&h, 1, |op| op | 1 << 11);
            let m = h.tick(c);
            h.until(m + nck(&h, "tMOD"));
        }
        let a = h.tick(act0());
        h.until(a + h.dev.timings().core.trcd.nck as u64);
        let data: Vec<u32> = (0x11..0x19).collect();
        h.write(
            Cmd::Wr {
                bg: 0,
                ba: 0,
                col: 0,
                ap: false,
                bc4: Some(false),
            },
            &data,
            &WriteOpts {
                dm_n: Some(vec![0; 8]),
                ..WriteOpts::default()
            },
        );
        h.des(40);
        let w = h.dev.memory().read(Addr {
            bg: 0,
            ba: 0,
            row: 1,
            col: 0,
        });
        if tdqs {
            assert_eq!((w.val, w.unk), (0x11, 0), "DM is not supported with TDQS: written");
            assert!(h.rules().contains(&Rule::mr_combination));
        } else {
            assert_eq!(w.unk, 0xff, "DM_n low masks the write (the cell was never written)");
        }
    }
}

/// With TDQS the pin does not carry read DBI: no DBI_n is driven and the data are not inverted.
#[test]
fn tdqs_disables_read_dbi() {
    for tdqs in [false, true] {
        let mut h = featured(Width::X8, Density::Gb8, "DDR4-2400R", 833);
        h.init(&MrSetup {
            read_dbi: true,
            ..MrSetup::default()
        });
        h.assert_clean();
        if tdqs {
            let c = mrs_with(&h, 1, |op| op | 1 << 11);
            let m = h.tick(c);
            h.until(m + nck(&h, "tMOD"));
        }
        h.dev.memory_mut().backdoor_write(
            Addr {
                bg: 0,
                ba: 0,
                row: 1,
                col: 0,
            },
            &[0x01; 8],
        );
        let a = h.tick(act0());
        h.until(a + h.dev.timings().core.trcd.nck as u64);
        h.tick(rd0());
        let mut dm_driven = false;
        let mut data = vec![];
        for _ in 0..60 {
            h.tick(Cmd::Des);
            let o = h.dev.outputs();
            dm_driven |= o.dm_oe != 0;
            let _ = Bits::known(0);
            data.extend(h.take_reads().iter().map(|r| r.1.val));
        }
        if tdqs {
            assert!(!dm_driven, "no level on the TDQS pin");
            assert!(data.iter().all(|d| *d == 0x01), "{data:?}: not inverted");
        } else {
            assert!(dm_driven);
            assert!(data.iter().all(|d| *d == 0xfe), "{data:?}: 7 zeros: inverted, DBI_n low");
        }
    }
}

#[test]
fn tdqs_on_other_widths_is_reported() {
    for w in [Width::X4, Width::X16] {
        let mut h = featured(w, Density::Gb8, "DDR4-2400R", 833);
        h.init(&MrSetup::default());
        let c = mrs_with(&h, 1, |op| op | 1 << 11);
        h.tick(c);
        h.des(30);
        assert!(h.rules().contains(&Rule::mr_combination), "{w:?}");
        assert!(!h.dev.outputs().tdqs_oe, "{w:?}: no TDQS function");
    }
}
