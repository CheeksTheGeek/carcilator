// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Gates that fail on a gap:
//!
//! * every rule of the catalogue has a negative: a test (or a Carcilator run table) names it;
//! * every rule is also named by a checker in the sources (a rule nothing can report is dead);
//! * the committed mutation report has no mutant that survived or was never reached without an explanation.

use scemi::rules::Rule;
use std::path::PathBuf;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read_dir_text(dir: &str, ext: &str, skip: &[&str]) -> String {
    let mut s = String::new();
    for e in std::fs::read_dir(root().join(dir)).unwrap_or_else(|_| panic!("read {dir}")) {
        let p = e.unwrap().path();
        if p.extension().is_some_and(|x| x == ext) && !skip.iter().any(|k| p.file_name().is_some_and(|n| n == *k)) {
            s.push_str(&std::fs::read_to_string(&p).unwrap());
        }
    }
    s
}

/// `FuncRule::Nest` for `SCEMI-F-NEST`: the enum path as written in code.
fn variant_path(r: Rule) -> String {
    let (e, v) = match r {
        Rule::Pipe(x) => ("PipeRule", format!("{x:?}")),
        Rule::Func(x) => ("FuncRule", format!("{x:?}")),
        Rule::Macro(x) => ("MacroRule", format!("{x:?}")),
    };
    format!("{e}::{v}")
}

#[test]
fn every_rule_has_a_negative() {
    let tests = read_dir_text("crates/scemi/tests", "rs", &["catalogue.rs", "gate.rs"]);
    let carc_tests = read_dir_text("crates/scemi-carc/tests", "rs", &[]);
    let tools = ["run_all.sh", "lint_all.sh"].iter().map(|f| std::fs::read_to_string(root().join("tools/scemi").join(f)).unwrap()).collect::<String>();
    let mut missing = Vec::new();
    for r in Rule::all() {
        let short = variant_path(r);
        let var = short.split("::").nth(1).unwrap();
        let named = |hay: &str| hay.contains(r.id()) || hay.contains(&short) || hay.contains(&format!("R::{var}")) || hay.contains(&format!("scemi::MacroRule::{var}"));
        if !(named(&tests) || named(&carc_tests) || named(&tools)) {
            missing.push(r.id());
        }
    }
    assert!(missing.is_empty(), "rules without a negative: {missing:?}");
}

#[test]
fn every_rule_is_reported_by_a_checker() {
    let mut src = String::new();
    for d in ["crates/scemi/src", "crates/scemi/src/mi"] {
        src.push_str(&read_dir_text(d, "rs", &["rules.rs"]));
    }
    let mut dead = Vec::new();
    for r in Rule::all() {
        let var = variant_path(r);
        let var = var.split("::").nth(1).unwrap().to_string();
        // the enum name is imported as `R` in some modules, or the variant is used through `use MacroRule::*`-style paths
        let found = src.contains(&variant_path(r)) || src.contains(&format!("R::{var}")) || src.contains(&format!("::{var}"));
        if !found {
            dead.push(r.id());
        }
    }
    assert!(dead.is_empty(), "rules no checker names: {dead:?}");
}

#[test]
fn the_mutation_report_has_nothing_unexplained() {
    let path = root().join("docs/ref/scemi/mutation.tsv");
    let text = std::fs::read_to_string(&path).unwrap_or_else(|_| panic!("{} missing: run tools/scemi/mutate.sh and tools/scemi/mutation_report.sh", path.display()));
    let mut n = 0;
    let mut bad = Vec::new();
    for line in text.lines().filter(|l| !l.starts_with('#') && !l.is_empty()) {
        n += 1;
        let f: Vec<&str> = line.split('\t').collect();
        let (mutant, status, note) = (f[0], f.get(1).copied().unwrap_or(""), f.get(2).copied().unwrap_or(""));
        let ok = match status {
            "killed" => true,
            "equivalent" | "control" => !note.trim().is_empty(),
            _ => false,
        };
        if !ok {
            bad.push(format!("{mutant} {status}"));
        }
    }
    assert!(n >= 100, "only {n} mutants in the report");
    assert!(bad.is_empty(), "unexplained mutants: {bad:?}");
    // the report lists exactly the sites the sources have now (a stale report or a call the runner missed fails here)
    let mut want = scemi::mutation::sites(&root().join("crates/scemi/src"), "crates/scemi/src/");
    want.sort();
    let mut have: Vec<String> = text.lines().filter_map(|l| l.split('\t').next()).filter(|m| m.starts_with("skip:") && !m.contains("nothing.rs")).map(str::to_string).collect();
    have.sort();
    assert_eq!(have, want, "docs/ref/scemi/mutation.tsv does not list the current mutation sites: rerun tools/scemi/mutate.sh");
}
