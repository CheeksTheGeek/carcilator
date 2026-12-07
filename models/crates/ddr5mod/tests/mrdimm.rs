// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! MRDIMM configuration limits (the part of JESD82-542 / 543 / 552 / 553 that is specified as limits): negatives and at-limit twins.

use ddr5mod::mrdimm::{Mode, Mrcd, MrRule, check, ranges};

#[test]
fn every_range_edge_is_legal_and_one_mhz_outside_is_not() {
    for g in [Mrcd::R02, Mrcd::R03] {
        for m in [Mode::Rank1N, Mode::Mux1N, Mode::Mux2N] {
            let all = ranges(g, m);
            let inside = |f: i64| all.iter().any(|&(a, b)| f >= a && f <= b);
            for &(lo, hi) in &all {
                for f in [lo, hi] {
                    assert!(!check(g, m, f, false, 7).contains(&MrRule::I1), "{g:?} {m:?} {f} MHz is a range edge");
                }
                for f in [lo - 1, hi + 1] {
                    assert_eq!(check(g, m, f, false, 7).contains(&MrRule::I1), !inside(f), "{g:?} {m:?} {f} MHz");
                }
            }
        }
    }
}

#[test]
fn invalid_combinations_and_spd_type() {
    assert_eq!(check(Mrcd::R02, Mode::Rank1N, 3000, true, 7), vec![MrRule::I2]);
    assert_eq!(check(Mrcd::R02, Mode::Mux1N, 7000, false, 7), vec![MrRule::I1]);
    assert!(check(Mrcd::R03, Mode::Mux1N, 7000, true, 7).is_empty());
    assert_eq!(check(Mrcd::R03, Mode::Mux2N, 3500, false, 1), vec![MrRule::I3]);
    assert!(check(Mrcd::R02, Mode::Rank1N, 2400, false, 7).is_empty());
    assert_eq!(check(Mrcd::R02, Mode::Rank1N, 2399, false, 7), vec![MrRule::I1]);
}

#[test]
fn period_form_is_exact_on_every_range_edge() {
    use ddr5mod::mrdimm::check_period;
    for g in [Mrcd::R02, Mrcd::R03] {
        for m in [Mode::Rank1N, Mode::Mux1N, Mode::Mux2N] {
            for &(lo, hi) in &ranges(g, m) {
                let (pmin, pmax) = ((1_000_000 + hi - 1) / hi, 1_000_000 / lo);
                for (per, ok) in [(pmin, true), (pmin - 1, false), (pmax, true), (pmax + 1, false)] {
                    assert_eq!(!check_period(g, m, per, false, 7).contains(&MrRule::I1), ok || ranges(g, m).iter().any(|&(a, b)| per * b >= 1_000_000 && per * a <= 1_000_000), "{g:?} {m:?} {per} ps");
                }
            }
        }
    }
}

#[test]
fn scenarios_clean_and_violating() {
    use ddr5mod::mrdimm::{KEYS, check_period, scenario};
    for (k, id) in KEYS {
        for neg in [false, true] {
            let (gen_i, mode, hs, spd, per) = scenario(k, neg);
            let g = if gen_i == 3 { Mrcd::R03 } else { Mrcd::R02 };
            let m = [Mode::Rank1N, Mode::Mux1N, Mode::Mux2N][usize::from(mode)];
            let got: Vec<&str> = check_period(g, m, per, hs, spd).iter().map(|r| r.id()).collect();
            assert_eq!(got, if neg { vec![*id] } else { vec![] }, "{k} neg={neg}");
        }
    }
}
