// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The eUSB2 benches against the Rust twins of the port and of the HS side: clean runs, one run per injected defect (the rule that
//! catches it and no other), a seed sweep.

use std::collections::HashMap;
use usb::Ps;
use usb::bench::{Args, TickBench, make, run_twin, twin};
use usb::eusb2_bench::{HS_TICK_PS, SE_TICK_PS};

struct A(HashMap<String, u64>);

impl Args for A {
    fn num(&self, n: &str) -> Option<u64> {
        self.0.get(n).copied()
    }
    fn flag(&self, n: &str) -> bool {
        self.0.contains_key(n)
    }
}

fn run(mode: u64, plus: &str) -> (Vec<&'static str>, Result<String, String>) {
    let a = A(plus
        .split_whitespace()
        .map(|kv| match kv.split_once('=') {
            Some((k, v)) => (k.trim_start_matches('+').to_string(), v.parse().unwrap()),
            None => (kv.trim_start_matches('+').to_string(), 1),
        })
        .collect());
    let tick: Ps = if mode == 4 { SE_TICK_PS } else { HS_TICK_PS };
    let mut b: Box<dyn TickBench + Send> = make(mode, tick, &a).unwrap();
    let mut dev = twin(mode, tick, &a).unwrap();
    let (v, out) = run_twin(b.as_mut(), &mut *dev, tick, 1_500_000);
    if std::env::var_os("EU_DEBUG").is_some() {
        for x in &v {
            eprintln!("{plus}: {} t={} {}", x.id, x.t, x.msg);
        }
        eprintln!("{plus}: {out:?}");
    }
    let mut ids: Vec<&'static str> = v.iter().map(|x| x.id).collect();
    ids.sort_unstable();
    ids.dedup();
    (ids, out)
}

#[test]
fn the_port_bench_against_the_twin_is_clean() {
    for p in ["+EU_SCEN=1", "+EU_SCEN=2"] {
        let (ids, out) = run(4, p);
        assert!(ids.is_empty(), "{p}: {ids:?} {out:?}");
        assert!(out.is_ok(), "{p}: {out:?}");
    }
}

#[test]
fn the_port_faults_are_caught_by_their_rule() {
    let runs: [(&str, &str); 28] = [
        ("+EU_SCEN=1 +FAULT=1", "EUSB-6"),
        ("+EU_SCEN=1 +FAULT=2", "EUSB-6"),
        ("+EU_SCEN=1 +FAULT=3", "EUSB-6"),
        ("+EU_SCEN=1 +FAULT=4", "EUSB-3"),
        ("+EU_SCEN=1 +FAULT=5", "EUSB-20"),
        ("+EU_SCEN=1 +FAULT=6", "EUSB-22"),
        ("+EU_SCEN=1 +FAULT=7", "EUSB-22"),
        ("+EU_SCEN=1 +FAULT=8", "EUSB-22"),
        ("+EU_SCEN=1 +FAULT=9", "EUSB-14"),
        ("+EU_SCEN=1 +FAULT=11", "EUSB-20"),
        ("+EU_SCEN=1 +HFAULT=1", "EUSB-1"),
        ("+EU_SCEN=1 +HFAULT=2", "EUSB-2"),
        ("+EU_SCEN=1 +HFAULT=3", "EUSB-3"),
        ("+EU_SCEN=1 +HFAULT=4", "EUSB-11"),
        ("+EU_SCEN=1 +HFAULT=5", "EUSB-9"),
        ("+EU_SCEN=1 +HFAULT=6", "EUSB-12"),
        ("+EU_SCEN=1 +HFAULT=7", "EUSB-14"),
        ("+EU_SCEN=1 +HFAULT=8", "EUSB-8"),
        ("+EU_SCEN=1 +HFAULT=9", "EUSB-7"),
        ("+EU_SCEN=1 +HFAULT=10", "EUSB-15"),
        ("+EU_SCEN=2 +HFAULT=11", "EUSB-16"),
        ("+EU_SCEN=1 +HFAULT=12", "EUSB-21"),
        ("+EU_SCEN=1 +HFAULT=13", "EUSB-5"),
        ("+EU_SCEN=2 +HFAULT=14", "EUSB-19"),
        ("+EU_SCEN=1 +HFAULT=15", "EUSB-4"),
        ("+EU_SCEN=1 +HFAULT=16", "EUSB-10"),
        ("+EU_SCEN=1 +HFAULT=17", "EUSB-23"),
        ("+EU_SCEN=1 +HFAULT=18", "EUSB-13"),
    ];
    for (p, want) in runs {
        let (ids, out) = run(4, p);
        assert_eq!(ids, vec![want], "{p}: {out:?}");
    }
}

#[test]
fn the_hs_bench_against_the_twin() {
    for p in ["+EU_SCEN=1", "+EU_SCEN=2", "+EU_SCEN=3", "+EU_SCEN=4"] {
        let (ids, out) = run(8, p);
        assert!(ids.is_empty(), "{p}: {ids:?} {out:?}");
    }
    let runs: [(&str, &str); 14] = [
        ("+EU_SCEN=1 +FAULT=1", "EUSB-24"),
        ("+EU_SCEN=1 +FAULT=2", "EUSB-24"),
        ("+EU_SCEN=1 +FAULT=3", "EUSB-25"),
        ("+EU_SCEN=1 +FAULT=4", "EUSB-25"),
        ("+EU_SCEN=2 +FAULT=1", "EUSB-29"),
        ("+EU_SCEN=2 +FAULT=2", "EUSB-28"),
        ("+EU_SCEN=2 +FAULT=3", "EUSB-27"),
        ("+EU_SCEN=2 +FAULT=4", "EUSB-28"),
        ("+EU_SCEN=3 +FAULT=1", "EUSB-26"),
        ("+EU_SCEN=3 +FAULT=2", "EUSB-26"),
        ("+EU_SCEN=3 +FAULT=3", "EUSB-26"),
        ("+EU_SCEN=3 +FAULT=4", "EUSB-26"),
        ("+EU_SCEN=4 +HFAULT=1", "EUSB-17"),
        ("+EU_SCEN=4 +HFAULT=2", "EUSB-18"),
    ];
    for (p, want) in runs {
        let (ids, out) = run(8, p);
        assert_eq!(ids, vec![want], "{p}: {out:?}");
    }
    for p in ["+EU_SCEN=4 +HFAULT=3", "+EU_SCEN=4 +HFAULT=5"] {
        let (ids, _) = run(8, p);
        assert_eq!(ids.len(), 1, "{p}: {ids:?}");
    }
}

#[test]
fn a_seed_sweep_never_raises_a_rule() {
    for seed in 1..=12u64 {
        let (ids, out) = run(4, &format!("+SEED={seed}"));
        assert!(ids.is_empty(), "port seed {seed}: {ids:?} {out:?}");
    }
    for seed in 1..=30u64 {
        let (ids, out) = run(8, &format!("+SEED={seed}"));
        assert!(ids.is_empty(), "hs seed {seed}: {ids:?} {out:?}");
    }
}
