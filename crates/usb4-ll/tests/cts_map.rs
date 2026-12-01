// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! docs/ref/usb4-ll/cts-map.tsv: every test description of the Logical Layer CTS Rev 2.9 is mapped, every rule and test file it names exists, and a "covered" row
//! names only rules that a listed test file quotes (so a mapping cannot point at a rule that no negative test exercises).
use std::collections::BTreeSet;
use std::fs;

const TDS: &[&str] = &[
    "4.001", "4.002", "4.003", "4.004", "4.005", "4.006", "4.007", "4.008", "4.009", "4.010", "4.011", "4.012", "4.013", "4.014", "4.015", "4.016", "4.017", "4.018", "4.019", "4.020", "4.021", "4.022", "4.023",
    "4.024", "4.025", "4.026", "4.027", "4.028", "4.029", "4.030", "4.031", "4.032", "4.033", "4.034", "4.035", "4.036", "4.037", "4.038", "4.039", "4.040", "4.041", "4.042", "4.043", "4.052", "4.101", "4.102",
    "4.103", "4.104", "4.105", "4.106", "4.107", "4.108", "4.109", "4.110", "4.115", "4.144",
];

fn root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

#[test]
fn every_td_is_mapped_and_every_reference_exists() {
    let tsv = fs::read_to_string(root().join("docs/ref/usb4-ll/cts-map.tsv")).unwrap();
    let rules_md = fs::read_to_string(root().join("docs/ref/usb4-ll/rules.md")).unwrap();
    let mut seen = BTreeSet::new();
    let mut bad: Vec<String> = Vec::new();
    for (n, line) in tsv.lines().enumerate().skip(1) {
        let mut c: Vec<&str> = line.split('\t').collect();
        assert!(c.len() == 5 || c.len() == 6, "line {}: five or six columns", n + 1);
        c.resize(6, "");
        let (td, _title, status, rules, tests) = (c[0], c[1], c[2], c[3], c[4]);
        seen.insert(td.to_string());
        assert!(["covered", "partial", "gap", "n/a"].contains(&status), "line {}: status {status}", n + 1);
        let files: Vec<&str> = tests.split(',').filter(|x| *x != "-").collect();
        let mut text = String::new();
        for f in &files {
            let p = root().join("crates/usb4-ll/tests").join(f);
            text.push_str(&fs::read_to_string(&p).unwrap_or_else(|_| panic!("line {}: test file {f} does not exist", n + 1)));
        }
        for r in rules.split(',').filter(|x| *x != "-") {
            assert!(rules_md.contains(&format!("| {r} |")) || rules_md.contains(r), "line {}: rule {r} is not in rules.md", n + 1);
            if status == "covered" {
                if !text.contains(&format!("\"{r}\"")) {
                    bad.push(format!("line {}: covered by {tests}, but none quotes {r}", n + 1));
                }
            }
        }
        if status == "covered" {
            assert!(!files.is_empty() && rules != "-", "line {}: a covered row names rules and tests", n + 1);
        }
        if status == "gap" || status == "n/a" {
            assert!(!c[5].is_empty(), "line {}: a gap or n/a row says why", n + 1);
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
    for td in TDS {
        assert!(seen.contains(*td), "TD {td} is not mapped");
    }
}
