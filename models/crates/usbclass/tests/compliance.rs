// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The compliance map gate: every item extracted from the USB-IF compliance test specifications (`docs/ref/usbclass/cts-ids.txt`) has a
//! row in `compliance-map.tsv`; every rule named there exists in the catalogue; every `run` names a source file that exists; every
//! `not-checkable` row gives a reason. Regenerate both files with `tools/usbclass/cts_map.py`.

use std::collections::BTreeSet;
use usbclass::Rule;

fn read(name: &str) -> String {
    let p = format!("{}/../../docs/ref/usbclass/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{p}: {e}"))
}

#[test]
fn every_compliance_item_is_mapped() {
    let ids = read("cts-ids.txt");
    let map = read("compliance-map.tsv");
    let items: BTreeSet<(String, String)> = ids.lines().filter(|l| !l.starts_with('#')).map(|l| {
        let mut f = l.split('\t');
        (f.next().unwrap_or("").to_string(), f.next().unwrap_or("").to_string())
    }).collect();
    assert!(items.len() > 500, "{} items", items.len());
    let rules: BTreeSet<&str> = Rule::ALL.iter().map(|r| r.id()).collect();
    let mut mapped = BTreeSet::new();
    let mut counts = std::collections::BTreeMap::new();
    for l in map.lines().filter(|l| !l.starts_with('#')) {
        let f: Vec<&str> = l.split('\t').collect();
        assert_eq!(f.len(), 5, "{l}");
        assert!(mapped.insert((f[0].to_string(), f[1].to_string())), "duplicate row {l}");
        *counts.entry(f[2]).or_insert(0) += 1;
        match f[2] {
            "rule" | "family" => {
                assert!(!f[3].is_empty() && f[3] != "-", "{l}");
                for r in f[3].split(' ') {
                    assert!(rules.contains(r), "unknown rule {r} in {l}");
                }
            }
            "run" => {
                let file = f[3].split(':').next().unwrap_or("");
                let p = format!("{}/src/{file}", env!("CARGO_MANIFEST_DIR"));
                assert!(std::path::Path::new(&p).exists(), "run source {p} missing in {l}");
            }
            "not-checkable" => assert!(f[4].len() > 20, "no reason in {l}"),
            s => panic!("status {s} in {l}"),
        }
    }
    assert_eq!(items, mapped, "cts-ids.txt and compliance-map.tsv disagree");
    eprintln!("compliance map: {counts:?}");
}
