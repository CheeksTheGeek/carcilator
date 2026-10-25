// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `cargo xtask diff <file.sv>... [--top tb] [-- verilator args]`: build each design with the
//! reference Verilator and with `carcilator --reference-port --binary`, run both executables and
//! compare stdout (minus the statistics summary lines) and exit status.

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use crate::refv::ref_bin;

/// Output and status of one process.
pub struct Run {
    pub out: String,
    pub code: i32,
}

pub fn run_capture(cmd: &mut Command) -> Result<Run, String> {
    let o = cmd.output().map_err(|e| format!("spawn: {e}"))?;
    let mut out = String::from_utf8_lossy(&o.stdout).into_owned();
    out.push_str(&String::from_utf8_lossy(&o.stderr));
    Ok(Run {
        out,
        code: o.status.code().unwrap_or(-1),
    })
}

/// Lines that legitimately differ between the two runtimes (statistics summaries).
pub fn strip_summary(s: &str) -> String {
    s.lines()
        .filter(|l| !l.starts_with("- S i m u l a t i o n") && !l.starts_with("- Verilator:"))
        .map(|l| format!("{l}\n"))
        .collect()
}

/// `$CARGO_TARGET_DIR`, which must be exported (no shared `/tmp` fallback).
pub fn target_base() -> Result<PathBuf, String> {
    match std::env::var_os("CARGO_TARGET_DIR") {
        Some(v) if !v.is_empty() => Ok(PathBuf::from(v)),
        _ => Err("CARGO_TARGET_DIR is not set; export it (work dirs live under it)".into()),
    }
}

/// `$CARCILATOR_BIN`, else a debug build of the `carcilator` package.
pub fn carcilator_bin() -> Result<PathBuf, String> {
    if let Ok(p) = std::env::var("CARCILATOR_BIN") {
        return Ok(PathBuf::from(p));
    }
    let target = target_base()?;
    let st = Command::new(env!("CARGO"))
        .args(["build", "-q", "-p", "carcilator"])
        .status()
        .map_err(|e| format!("cargo build: {e}"))?;
    if !st.success() {
        return Err("cargo build -p carcilator failed".into());
    }
    Ok(target.join("debug/carcilator"))
}

/// The design's top module: `tb` when the source has one, else the file stem.
pub fn pick_top(file: &Path) -> String {
    let name = file
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("design")
        .to_string();
    let src = std::fs::read_to_string(file).unwrap_or_default();
    if src.contains("module tb") || !src.contains(&format!("module {name}")) {
        "tb".to_string()
    } else {
        name
    }
}

/// Recreate `dir` empty.
pub fn fresh_dir(dir: &Path) -> Result<(), String> {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))
}

/// Split `args` into (our options, verilator passthrough after `--`).
pub fn split_args(args: &[String]) -> (Vec<String>, Vec<String>) {
    match args.iter().position(|a| a == "--") {
        Some(i) => (args[..i].to_vec(), args[i + 1..].to_vec()),
        None => (args.to_vec(), Vec::new()),
    }
}

/// Run the reference (`reference == true`) or carcilator flow in `work`; `dump` adds the tree
/// dump options. Returns the verilation result.
pub fn verilate(
    reference: bool,
    file: &Path,
    top: &str,
    work: &Path,
    extra: &[String],
    dump: bool,
) -> Result<Run, String> {
    let mut cmd = if reference {
        Command::new(ref_bin())
    } else {
        let mut c = Command::new(carcilator_bin()?);
        c.arg("--reference-port");
        c
    };
    cmd.current_dir(work).env("LC_ALL", "C").args([
        "--binary",
        "-Wno-fatal",
        "--no-skip-identical",
    ]);
    if dump {
        cmd.args(["--dumpi-tree", "9", "--dump-tree-addrids"]);
    }
    cmd.args(["-Mdir", "obj"])
        .arg(file)
        .args(["--top-module", top, "-o", "sim"])
        .args(extra);
    run_capture(&mut cmd)
}

/// Compare one design; `Ok(())` when stdout and exit status agree.
fn check(file: &str, extra: &[String], top: Option<&str>) -> Result<(), String> {
    let file = std::fs::canonicalize(file).map_err(|e| format!("{file}: {e}"))?;
    let name = file.file_stem().and_then(|s| s.to_str()).unwrap_or("d");
    let top = top.map(str::to_string).unwrap_or_else(|| pick_top(&file));
    let base = target_base()?.join("xtask-diff").join(name);
    let (rdir, odir) = (base.join("ref"), base.join("ours"));
    fresh_dir(&rdir)?;
    fresh_dir(&odir)?;

    let rv = verilate(true, &file, &top, &rdir, extra, false)?;
    if rv.code != 0 {
        return Err(format!("reference verilator failed:\n{}", rv.out));
    }
    let ov = verilate(false, &file, &top, &odir, extra, false)?;
    if ov.code != 0 {
        let first: Vec<&str> = ov
            .out
            .lines()
            .filter(|l| l.starts_with("%Error"))
            .take(3)
            .collect();
        return Err(format!(
            "carcilator failed (exit {}): {}",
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
    let mut it = mine.iter();
    while let Some(a) = it.next() {
        if a == "--top" {
            top = it.next().cloned();
        } else {
            files.push(a.clone());
        }
    }
    if files.is_empty() {
        eprintln!("usage: diff <file.sv>... [--top tb] [-- verilator args]");
        return ExitCode::FAILURE;
    }
    let mut bad = 0;
    for f in &files {
        match check(f, &extra, top.as_deref()) {
            Ok(()) => println!("PASS {f}"),
            Err(e) => {
                bad += 1;
                println!("FAIL {f}: {e}");
            }
        }
    }
    println!("{} of {} designs match", files.len() - bad, files.len());
    if bad == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
