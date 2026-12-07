// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The OTG A-device bench against the Rust twin with its defects: every fault is caught by exactly its rule, and the scenarios visit every state of
//! the supplement.

use std::collections::HashMap;
use usb::bench::{Args, TickBench, make, run_twin, twin};
use usb::otg_a::*;

struct A(HashMap<String, u64>);

impl Args for A {
    fn num(&self, n: &str) -> Option<u64> {
        self.0.get(n).copied()
    }
    fn flag(&self, n: &str) -> bool {
        self.0.contains_key(n)
    }
}

fn args(s: &str) -> A {
    A(s.split_whitespace()
        .map(|kv| match kv.split_once('=') {
            Some((k, v)) => (k.trim_start_matches('+').to_string(), v.parse().unwrap()),
            None => (kv.trim_start_matches('+').to_string(), 1),
        })
        .collect())
}

fn bench_run(plus: &str) -> (Vec<&'static str>, Result<String, String>) {
    let a = args(plus);
    let mut b: Box<dyn TickBench + Send> = make(12, TICK_PS, &a).unwrap();
    let mut dev = twin(12, TICK_PS, &a).unwrap();
    let (v, out) = run_twin(b.as_mut(), &mut *dev, TICK_PS, 80_000_000);
    if std::env::var_os("OTGA_DEBUG").is_some() {
        for x in v.iter().take(30) {
            eprintln!("{plus}: {} t={} {}", x.id, x.t, x.msg);
        }
    }
    let mut ids: Vec<&'static str> = v.iter().map(|x| x.id).collect();
    ids.sort_unstable();
    ids.dedup();
    (ids, out)
}

#[test]
fn the_device_faults_are_caught_by_their_rule() {
    // (fault, scenario, the rule that must be the only one)
    for (f, scen, want) in [
        (1, 3, "OTG-20"),
        (2, 1, "OTG-21"),
        (3, 1, "OTG-22"),
        (4, 1, "OTG-23"),
        (5, 1, "OTG-24"),
        (6, 3, "OTG-25"),
        (7, 3, "OTG-26"),
        (8, 3, "OTG-26"),
        (9, 1, "OTG-27"),
        (10, 1, "OTG-27"),
        (11, 1, "OTG-27"),
        (12, 1, "OTG-27"),
        (13, 3, "OTG-27"),
        (14, 3, "OTG-25"),
    ] {
        let (ids, out) = bench_run(&format!("+OTGA_SCEN={scen} +FAULT={f}"));
        assert_eq!(ids, vec![want], "fault {f}: {out:?}");
    }
}

#[test]
fn the_scenarios_visit_every_state_of_the_supplement() {
    let (mut m2, mut m3) = (0u32, 0u32);
    for s in [1, 2, 3, 5] {
        let (_, out) = bench_run(&format!("+OTGA_SCEN={s}"));
        let out = out.unwrap();
        for (key, m) in [("s2m=", &mut m2), ("s3m=", &mut m3)] {
            let v = out.split(key).nth(1).unwrap().split_whitespace().next().unwrap().trim_start_matches("0x");
            *m |= u32::from_str_radix(v, 16).unwrap();
        }
    }
    assert_eq!(m2 & 0x1FF, 0x1FF, "USB 2.0 states seen {m2:#x}");
    assert_eq!(m3 & 0x1FFFE, 0x1FFFE, "USB 3.0 states seen {m3:#x}");
}
