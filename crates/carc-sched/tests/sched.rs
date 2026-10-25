// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! V3Sched equivalence: `activetop` dump -> `sched` dump, and `sched` -> `clock`.

use carc_passes::Ctx;
use carc_passtest::{DiffOptions, check_pass, next_stage, stage};
use std::path::PathBuf;

fn dir(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/sched")
        .join(name)
        .join("dump")
}

fn run_sched(name: &str, strict: bool) -> Result<(), String> {
    let d = dir(name);
    let before = stage(&d, "activetop", 0);
    let after = stage(&d, "sched", 0);
    assert_eq!(next_stage(&before), after);
    let mut ctx = Ctx::for_test();
    let opts = DiffOptions {
        strict,
        ..DiffOptions::default()
    };
    check_pass(&before, &after, &opts, &mut ctx, |ast, root, ctx| {
        carc_sched::v3_sched::schedule(ast, root, ctx)
    })
}

macro_rules! sched_test {
    ($f:ident, $n:literal) => {
        #[test]
        fn $f() {
            if let Err(e) = run_sched($n, false) {
                panic!("{e}");
            }
        }
    };
}

fn run_clock(name: &str, strict: bool) -> Result<(), String> {
    let d = dir(name);
    let before = stage(&d, "sched", 0);
    let after = stage(&d, "clock", 0);
    assert_eq!(next_stage(&before), after);
    let mut ctx = Ctx::for_test();
    let opts = DiffOptions {
        strict,
        ..DiffOptions::default()
    };
    check_pass(&before, &after, &opts, &mut ctx, |ast, root, ctx| {
        carc_sched::v3_clock::clock_all(ast, root, ctx)
    })
}

macro_rules! clock_test {
    ($f:ident, $n:literal) => {
        #[test]
        fn $f() {
            if let Err(e) = run_clock($n, false) {
                panic!("{e}");
            }
        }
    };
}

sched_test!(sched_counter, "counter");
sched_test!(sched_ico, "ico");
sched_test!(sched_multiclk, "multiclk");
sched_test!(sched_comb_loop, "loop");
sched_test!(sched_blocknba, "blocknba");
sched_test!(sched_replicate, "repl");
sched_test!(sched_comb_reads_nba, "combnba");

clock_test!(clock_counter, "counter");
clock_test!(clock_ico, "ico");
clock_test!(clock_multiclk, "multiclk");
clock_test!(clock_comb_loop, "loop");
clock_test!(clock_blocknba, "blocknba");

#[test]
fn clock_strict_all() {
    let mut failed = Vec::new();
    for n in [
        "counter", "ico", "multiclk", "loop", "blocknba", "repl", "combnba",
    ] {
        if let Err(e) = run_clock(n, true) {
            failed.push(format!("{n}: {}", e.lines().next().unwrap_or("")));
        }
    }
    assert!(failed.is_empty(), "strict clock diffs: {failed:?}");
}

/// Strict dump diffs of the sched pass. Every fixture currently differs, but only in the
/// `refdt=(XX)` identity of the trigger vectors' UNPACKARRAYDTYPE (which dtype node it points
/// at; created by trigger-vector creation in v3_sched, not by ordering). A diff line is accepted
/// only if both `Some("...")` details are equal once `refdt=(..)` is masked.
#[test]
fn sched_strict_all() {
    fn mask(s: &str) -> String {
        let mut out = String::new();
        let mut rest = s;
        while let Some(i) = rest.find("refdt=(") {
            let j = rest[i..].find(')').map_or(rest.len(), |k| i + k + 1);
            out.push_str(&rest[..i]);
            out.push_str("refdt=(_)");
            rest = &rest[j..];
        }
        out.push_str(rest);
        out
    }
    let mut bad = Vec::new();
    for n in [
        "counter", "ico", "multiclk", "loop", "blocknba", "repl", "combnba",
    ] {
        if let Err(e) = run_sched(n, true) {
            eprintln!("strict {n}: {}", e.lines().next().unwrap_or(""));
            for l in e.lines().skip(1).filter(|l| !l.trim().is_empty()) {
                let ok = l.split_once("dtype detail Some(\"").is_some_and(|(_, r)| {
                    r.split_once("\") vs Some(\"")
                        .is_some_and(|(x, y)| mask(x) == mask(y.trim_end_matches("\")")))
                });
                if !ok {
                    bad.push(format!("{n}: {l}"));
                }
            }
        } else {
            eprintln!("strict {n}: 0 differences");
        }
    }
    assert!(bad.is_empty(), "non-refdt strict sched diffs: {bad:#?}");
}

/// V3SchedAcyclic's UNOPTFLAT warning text must match the reference Verilator log.
#[test]
fn sched_unoptflat_message() {
    let d = dir("loop");
    let before = stage(&d, "activetop", 0);
    let after = stage(&d, "sched", 0);
    let mut ctx = Ctx::for_test();
    let mut out = String::new();
    check_pass(
        &before,
        &after,
        &DiffOptions::default(),
        &mut ctx,
        |ast, root, ctx| {
            carc_sched::v3_sched::schedule(ast, root, ctx);
            out = ctx.diag.take_output();
        },
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let log_path = d.parent().unwrap().join("loop.verilator.log");
    let log = std::fs::read_to_string(log_path).unwrap();
    let want: Vec<&str> = log
        .lines()
        .skip_while(|l| !l.starts_with("%Warning-UNOPTFLAT"))
        .take_while(|l| !l.starts_with("- V e r i l a t i o n"))
        .collect();
    assert!(!want.is_empty(), "no UNOPTFLAT in reference log");
    // A tree loaded from a dump has no source file: its filelines print as `tree#N` and there
    // are no source-context lines. Normalise those two differences, nothing else.
    let want: Vec<String> = want
        .into_iter()
        .filter(|l| !l.starts_with("    1 | ") && !l.starts_with("      | "))
        .map(|l| l.replace("loop.sv:", "FILE:"))
        .collect();
    let got: Vec<String> = out
        .lines()
        .map(|l| {
            let mut l = l.to_string();
            while let Some(i) = l.find("tree#") {
                let j = l[i..].find(':').map_or(l.len(), |k| i + k);
                l.replace_range(i..j, "FILE");
            }
            l
        })
        .collect();
    assert_eq!(got, want, "UNOPTFLAT output differs");
}
