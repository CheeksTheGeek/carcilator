// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `cargo xtask v2-diff <file.sv>... --mode interp|rust|both [--top tb] [-- verilator args]`: build each
//! design with the reference Verilator and with `carcilator --interp --binary` (slang -> CIR ->
//! interpreter) and/or with plain `carcilator --binary` (`--mode rust`: slang -> CIR -> generated
//! Rust; `--mode both` checks each), run both executables and compare stdout (minus the statistics summary) and exit
//! status. Unlike [`crate::diff`], nothing here uses the frozen v1 pipeline.

use std::path::Path;
use std::process::{Command, ExitCode};

use crate::diff::{
    Run, carcilator_bin, fresh_dir, pick_top, run_capture, split_args, strip_summary, target_base,
};
use crate::refv::ref_bin;

/// Which CIR consumer runs the design.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Interp,
    Rust,
    Both,
}

fn verilate(
    reference: bool,
    mode: Mode,
    file: &Path,
    top: &str,
    work: &Path,
    extra: &[String],
) -> Result<Run, String> {
    let mut cmd = if reference {
        Command::new(ref_bin())
    } else {
        let mut c = Command::new(carcilator_bin()?);
        if mode == Mode::Interp {
            c.arg("--interp");
        } else if let Ok(base) = target_base() {
            // Share the generated crates' runtime build between designs.
            c.env("CARCILATOR_TARGET_DIR", base.join("xtask-v2diff-rt"));
        }
        c
    };
    cmd.current_dir(work)
        .env("LC_ALL", "C")
        .args(["--binary", "-Wno-fatal", "--no-skip-identical"])
        .args(["-Mdir", "obj"])
        .arg(file)
        .args(["--top-module", top, "-o", "sim"])
        .args(extra);
    run_capture(&mut cmd)
}

fn check(file: &str, extra: &[String], top: Option<&str>, mode: Mode) -> Result<(), String> {
    let file = std::fs::canonicalize(file).map_err(|e| format!("{file}: {e}"))?;
    let name = file.file_stem().and_then(|s| s.to_str()).unwrap_or("d");
    let top = top.map(str::to_string).unwrap_or_else(|| pick_top(&file));
    let tag = if mode == Mode::Rust {
        "xtask-v2diff-rust"
    } else {
        "xtask-v2diff"
    };
    let base = target_base()?.join(tag).join(name);
    let (rdir, odir) = (base.join("ref"), base.join("ours"));
    fresh_dir(&rdir)?;
    fresh_dir(&odir)?;

    let rv = verilate(true, mode, &file, &top, &rdir, extra)?;
    if rv.code != 0 {
        return Err(format!("reference verilator failed:\n{}", rv.out));
    }
    let ov = verilate(false, mode, &file, &top, &odir, extra)?;
    if ov.code != 0 {
        let first: Vec<&str> = ov
            .out
            .lines()
            .filter(|l| l.starts_with("%Error"))
            .take(3)
            .collect();
        return Err(format!(
            "carcilator {} failed (exit {}): {}",
            if mode == Mode::Interp {
                "--interp"
            } else {
                "(rust)"
            },
            ov.code,
            first.join(" | ")
        ));
    }
    let rs = run_capture(Command::new(rdir.join("obj/sim")).current_dir(&rdir))?;
    let os = run_capture(Command::new(odir.join("obj/sim")).current_dir(&odir))?;
    let (a, b) = (strip_summary(&rs.out), strip_summary(&os.out));
    if a != b {
        std::fs::write(base.join("ref.out"), &rs.out).ok();
        std::fs::write(base.join("ours.out"), &os.out).ok();
        return Err(format!(
            "stdout differs (see {}/ref.out, ours.out)",
            base.display()
        ));
    }
    if rs.code != os.code {
        return Err(format!("exit status ref {} vs ours {}", rs.code, os.code));
    }
    Ok(())
}

pub fn main(args: &[String]) -> ExitCode {
    let (mine, extra) = split_args(args);
    let mut files = Vec::new();
    let mut top: Option<String> = None;
    let mut mode = Mode::Interp;
    let mut it = mine.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--top" => top = it.next().cloned(),
            "--mode" => match it.next().map(String::as_str) {
                Some("interp") => mode = Mode::Interp,
                Some("rust") => mode = Mode::Rust,
                Some("both") => mode = Mode::Both,
                other => {
                    eprintln!("v2-diff: unknown mode {other:?}; available: interp, rust, both");
                    return ExitCode::FAILURE;
                }
            },
            _ => files.push(a.clone()),
        }
    }
    if files.is_empty() {
        eprintln!(
            "usage: v2-diff <file.sv>... --mode interp|rust|both [--top tb] [-- verilator args]"
        );
        return ExitCode::FAILURE;
    }
    let mut bad = 0;
    for f in &files {
        let modes: &[Mode] = match mode {
            Mode::Both => &[Mode::Interp, Mode::Rust],
            Mode::Interp => &[Mode::Interp],
            Mode::Rust => &[Mode::Rust],
        };
        for &m in modes {
            let label = if m == Mode::Interp { "interp" } else { "rust" };
            match check(f, &extra, top.as_deref(), m) {
                Ok(()) => println!("PASS {f} [{label}]"),
                Err(e) => {
                    bad += 1;
                    println!("FAIL {f} [{label}]: {e}");
                }
            }
        }
    }
    println!("{bad} failing checks over {} designs", files.len());
    if bad == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
