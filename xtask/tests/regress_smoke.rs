// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use xtask::regress::*;

fn args(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

/// Scratch dir under TMPDIR, removed on drop; the regress work tree for the
/// same tag under /mnt/bulk is removed too.
struct Scratch {
    dir: PathBuf,
    tag: String,
}

impl Scratch {
    fn new(name: &str) -> Scratch {
        let tag = format!("test-{name}-{}", std::process::id());
        let dir = std::env::temp_dir().join(format!("carc-regress-{tag}"));
        fs::create_dir_all(&dir).unwrap();
        Scratch { dir, tag }
    }
    fn script(&self, body: &str) -> PathBuf {
        let p = self.dir.join("stub.sh");
        fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
        p
    }
    fn opts(&self, filter: &str, sim: &str, extra: &[&str]) -> Opts {
        let mut a = vec![
            "--filter",
            filter,
            "--simulator",
            sim,
            "-j",
            "4",
            "--tag",
            &self.tag,
            "--out",
        ];
        let out = self.dir.join("out.tsv");
        let outs = out.to_string_lossy().into_owned();
        a.push(&outs);
        a.extend_from_slice(extra);
        parse_args(&args(&a)).unwrap()
    }
    fn rows(&self) -> BTreeMap<String, Row> {
        parse_tsv(&fs::read_to_string(self.dir.join("out.tsv")).unwrap())
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
        let _ = fs::remove_dir_all(Path::new(REGRESS_ROOT).join(&self.tag));
    }
}

/// The harness runs a test through the carcilator shim and records a correct
/// row. The stub stands in for the real binary (it logs its argv and produces
/// nothing, like a compiler with no back end), so the test must be `fail`.
#[test]
fn regress_smoke() {
    let sc = Scratch::new("smoke");
    let log = sc.dir.join("argv.log");
    let stub = sc.script(&format!("echo \"$@\" >> '{}'\nexit 0", log.display()));
    let mut o = sc.opts("^t_EXAMPLE$", "carcilator", &[]);
    o.carcilator_bin = Some(stub);
    run(&o).unwrap();
    let rows = sc.rows();
    assert_eq!(rows.len(), 1, "{rows:?}");
    let r = &rows["t_EXAMPLE"];
    assert_eq!(r.class, "semantic_sim");
    assert_eq!(
        r.status, "fail",
        "no back end exists, so the model cannot build"
    );
    assert_eq!(r.tier, "-");
    let argv = fs::read_to_string(&log).expect("shim must have run the stub");
    assert!(argv.contains("--prefix Vt_EXAMPLE"), "{argv}");
    assert!(argv.contains("t/t_EXAMPLE.v"), "{argv}");
}

/// The same test passes under the reference Verilator: the harness itself works.
#[test]
fn regress_reference_passes_t_example() {
    let sc = Scratch::new("ref");
    let o = sc.opts("^t_EXAMPLE$", "verilator", &[]);
    run(&o).unwrap();
    let r = &sc.rows()["t_EXAMPLE"];
    assert_eq!((r.status.as_str(), r.tier.as_str()), ("pass", "E"));
}

/// Diagnostics that differ from the golden only in text/columns are tier T.
#[test]
fn regress_tier_hook_distinguishes_s_t_e() {
    let t = "t_alias_cyclic_bad";
    let run_tier = |tier: &str| {
        let sc = Scratch::new(&format!("tier{tier}"));
        // Print the golden with every diagnostic line altered: same tuples, not exact.
        let stub = sc
            .script("for a; do last=$a; done\nsed '/^%/ s/$/ (carc)/' \"${last%.v}.out\"\nexit 1");
        let mut o = sc.opts(&format!("^{t}$"), "carcilator", &["--tier", tier]);
        o.carcilator_bin = Some(stub);
        run(&o).unwrap();
        let r = sc.rows()[t].clone();
        (r.status, r.tier)
    };
    assert_eq!(run_tier("S"), ("pass".into(), "T".into()));
    assert_eq!(run_tier("T"), ("pass".into(), "T".into()));
    assert_eq!(run_tier("E").0, "fail");
}

/// Carcilator needs no external SMT solver, so the driver's `have_solver` capability probe
/// (`z3 --help || cvc5 --help`) must say yes in carcilator mode: a constraint test must be run
/// (here: fail, the stub builds nothing), never skipped with "No constraint solver installed".
#[test]
fn regress_constraint_tests_not_skipped_for_carcilator() {
    let sc = Scratch::new("solver");
    let stub = sc.script("exit 0");
    let t = "t_constraint_array_index_simple";
    let mut o = sc.opts(&format!("^{t}$"), "carcilator", &[]);
    o.carcilator_bin = Some(stub);
    run(&o).unwrap();
    assert_ne!(sc.rows()[t].status, "skip", "solver probe must say yes");
}

#[test]
fn driver_patch_applies_to_reference_driver() {
    let src = fs::read_to_string("/root/verilator-og-reference/test_regress/driver.py").unwrap();
    let p = patch_driver(&src).unwrap();
    assert!(!p.contains(r#""perl", os.environ["VERILATOR_ROOT"]"#));
    assert!(p.contains("_carc_diag_hook"));
    assert!(p.contains("CARC_HAVE_SOLVER"));
    assert!(patch_driver("nothing to patch").is_err());
}

#[test]
fn t_normaliser_keeps_severity_code_file_line() {
    let a = "%Error: t/x.v:9:5: Bad thing\n    9 |   foo\n      |   ^~~\n        ... See the manual\n%Warning-WIDTHTRUNC: t/x.v:12:3: Operator ASSIGN expects 4 bits\n                    : ... note: In instance 't'\n%Error: Exiting due to 1 error(s)\n";
    let b = "%Error: t/x.v:9:99: Different text entirely\n%Warning-WIDTHTRUNC: t/x.v:12: other words\n%Error: Exiting due to\n";
    let ta = diag_tuples(a);
    assert_eq!(ta.len(), 2);
    assert_eq!(
        ta[1],
        DiagTuple {
            severity: "Warning".into(),
            code: "WIDTHTRUNC".into(),
            file: "t/x.v".into(),
            line: 12
        }
    );
    assert_eq!(ta, diag_tuples(b));
    assert_eq!(achieved_tier(a, a), Tier::E);
    assert_eq!(achieved_tier(a, b), Tier::T);
    // A different line or code drops to S.
    assert_eq!(achieved_tier(a, "%Error: t/x.v:10:5: Bad\n"), Tier::S);
    assert_eq!(
        achieved_tier("%Warning-A: t/x.v:1: m\n", "%Warning-B: t/x.v:1: m\n"),
        Tier::S
    );
}

#[test]
fn file_less_diagnostics_have_empty_location() {
    let t = diag_tuples("%Error: Cannot open file\n%Error-UNSUPPORTED: t/x.v:3:1: nope\n");
    assert_eq!(t[0].file, "");
    assert_eq!(t[0].line, 0);
    assert_eq!(t[1].code, "UNSUPPORTED");
    assert_eq!(t[1].line, 3);
}

#[test]
fn tsv_roundtrip_and_regression_check() {
    let row = |t: &str, s: &str| Row {
        test: t.into(),
        class: "semantic_sim".into(),
        status: s.into(),
        tier: "-".into(),
    };
    let old: BTreeMap<_, _> = [("a", "pass"), ("b", "fail"), ("c", "pass")]
        .iter()
        .map(|(t, s)| (t.to_string(), row(t, s)))
        .collect();
    assert_eq!(parse_tsv(&render_tsv(&old)), old);
    let new: BTreeMap<_, _> = [("a", "fail"), ("b", "pass"), ("c", "pass")]
        .iter()
        .map(|(t, s)| (t.to_string(), row(t, s)))
        .collect();
    assert_eq!(regressions(&old, &new), vec!["a: pass -> fail".to_string()]);
    assert!(
        regressions(&new, &old)
            .iter()
            .all(|r| r.starts_with('b') || r.starts_with('c'))
    );
}

#[test]
fn catalogue_and_sample() {
    let text =
        fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../docs/recon/tests.tsv"))
            .unwrap();
    let all: Vec<_> = parse_catalogue(&text)
        .into_iter()
        .filter(|t| t.runs_vlt)
        .collect();
    assert!(all.len() > 4000);
    let s = stratified_sample(&all, 200);
    assert!((190..=215).contains(&s.len()), "{}", s.len());
    let classes: std::collections::BTreeSet<_> = all.iter().map(|t| &t.class).collect();
    let got: std::collections::BTreeSet<_> = s.iter().map(|t| &t.class).collect();
    assert_eq!(classes, got, "every class is represented");
    assert_eq!(
        s.iter().map(|t| &t.name).collect::<Vec<_>>(),
        stratified_sample(&all, 200)
            .iter()
            .map(|t| &t.name)
            .collect::<Vec<_>>()
    );
}

#[test]
fn arg_parsing() {
    let o = parse_args(&args(&[
        "--simulator",
        "verilator",
        "--check",
        "-j",
        "8",
        "--tier",
        "S",
    ]))
    .unwrap();
    assert_eq!(o.simulator, Simulator::Verilator);
    assert!(o.check);
    assert_eq!((o.jobs, o.tier), (8, Tier::S));
    assert!(parse_args(&args(&["-j", "99"])).is_err());
    assert!(parse_args(&args(&["--bogus"])).is_err());
}
