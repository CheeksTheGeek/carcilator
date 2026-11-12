// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Source-level interpreter fixtures: every `tests/interp/*.sv` is run by `carcilator --interp
//! --binary --timing` in the default and in the scheduled (`CARC_SCHED=1`) mode, and its stdout
//! (minus `- ` statistics lines) must equal `<name>.out`. The `.out` files were produced by the
//! reference Verilator (`--binary --timing`, or `--no-timing` for `*_notiming.sv`) unless the fixture says otherwise.

use std::path::Path;
use std::process::Command;

fn run_mode(bin: &Path, sv: &Path, work: &Path, sched: bool) -> Result<String, String> {
    let stem = sv.file_stem().unwrap().to_string_lossy().into_owned();
    let mdir = work.join(format!("{stem}-{}", if sched { "s" } else { "d" }));
    xtask::diff::fresh_dir(&mdir)?;
    let mut c = Command::new(bin);
    // A fixture named `*_notiming` is built with `--no-timing` (delays ignored).
    let timing = if stem.ends_with("_notiming") {
        "--no-timing"
    } else {
        "--timing"
    };
    c.args([
        "--interp",
        "--binary",
        // the goldens are Verilator's two-state output (the default of Carcilator is four-state)
        "--two-state",
        // and some fixtures are code Verilator accepts but the LRM makes illegal (concat_lvalue_forms: an output
        // port and procedural writes drive the same variables, 6.5)
        "--no-lrm-strict",
        timing,
        "-Wno-STMTDLY",
        "-Wno-ASSIGNDLY",
        "--Mdir",
    ])
    .arg(&mdir)
    .arg(sv)
    .current_dir(work);
    let r = xtask::diff::run_capture(&mut c)?;
    if r.code != 0 {
        return Err(format!("build failed:\n{}", r.out));
    }
    let mut c = Command::new("timeout");
    // Run in the scratch dir: fixtures such as readmem_syntax.sv write files relative to cwd.
    c.arg("120")
        .arg(mdir.join(format!("V{stem}")))
        .current_dir(work);
    if sched {
        c.env("CARC_SCHED", "1");
    }
    let r = xtask::diff::run_capture(&mut c)?;
    Ok(r.out
        .lines()
        .filter(|l| !l.starts_with("- "))
        .map(|l| format!("{l}\n"))
        .collect())
}

#[test]
fn interp_fixtures_match_expected() {
    let Ok(bin) = xtask::diff::carcilator_bin() else {
        eprintln!("skipped: CARGO_TARGET_DIR / CARCILATOR_BIN missing");
        return;
    };
    let tmp = std::env::var("TMPDIR").unwrap_or_else(|_| "/dev/shm".into());
    let work = Path::new(&tmp).join("interp-sv-fixtures");
    xtask::diff::fresh_dir(&work).unwrap();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/interp");
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .expect("tests/interp")
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "sv"))
        .collect();
    files.sort();
    let mut failures = Vec::new();
    for sv in &files {
        let want = std::fs::read_to_string(sv.with_extension("out")).expect("expected .out file");
        for sched in [false, true] {
            match run_mode(&bin, sv, &work, sched) {
                Ok(got) if got == want => {}
                Ok(got) => failures.push(format!(
                    "{} (sched={sched}):\n--- want\n{want}--- got\n{got}",
                    sv.display()
                )),
                Err(e) => failures.push(format!("{} (sched={sched}): {e}", sv.display())),
            }
        }
    }
    let _ = std::fs::remove_dir_all(&work);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
