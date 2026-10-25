// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `cargo xtask emit-check <file.sv> [--top tb]`: reference Verilator `--binary` run, emit a
//! Rust crate from its final tree, build it (debug and release) and compare the output of
//! both simulators byte for byte (minus the summary lines).

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::Instant;

use carc_emit::{EmitOptions, emit_crate_files};
use carc_util::FileLineTable;

use crate::refv::ref_bin;

/// Lines that legitimately differ between the two runtimes (statistics summaries).
fn strip_summary(s: &str) -> String {
    s.lines()
        .filter(|l| !l.starts_with("- S i m u l a t i o n") && !l.starts_with("- Verilator:"))
        .map(|l| format!("{l}\n"))
        .collect()
}

/// The `Nps` of the first `$finish at` line, if any.
fn finish_time(s: &str) -> Option<String> {
    let i = s.find("$finish at ")?;
    let rest = &s[i + "$finish at ".len()..];
    Some(
        rest.split(|c: char| c.is_whitespace() || c == ',')
            .next()?
            .to_string(),
    )
}

struct Run {
    out: String,
    code: i32,
}

fn run_capture(cmd: &mut Command) -> Result<Run, String> {
    let o = cmd.output().map_err(|e| format!("spawn: {e}"))?;
    let mut out = String::from_utf8_lossy(&o.stdout).into_owned();
    out.push_str(&String::from_utf8_lossy(&o.stderr));
    Ok(Run {
        out,
        code: o.status.code().unwrap_or(-1),
    })
}

fn timed_cargo(dir: &Path, target: &Path, release: bool) -> Result<f64, String> {
    let mut c = Command::new(env!("CARGO"));
    c.arg("build")
        .arg("--quiet")
        .current_dir(dir)
        .env("CARGO_TARGET_DIR", target);
    if release {
        c.arg("--release");
    }
    let t = Instant::now();
    let r = run_capture(&mut c)?;
    if r.code != 0 {
        return Err(format!("cargo build failed:\n{}", r.out));
    }
    Ok(t.elapsed().as_secs_f64())
}

pub fn main(args: &[String]) -> ExitCode {
    match check(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("emit-check: FAIL: {e}");
            ExitCode::FAILURE
        }
    }
}

fn check(args: &[String]) -> Result<(), String> {
    let mut file: Option<String> = None;
    let mut top: Option<String> = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == "--top" {
            top = Some(it.next().cloned().ok_or("--top needs a value")?);
        } else {
            file = Some(a.clone());
        }
    }
    let file = file.ok_or("usage: emit-check <file.sv> [--top tb]")?;
    let file = std::fs::canonicalize(&file).map_err(|e| format!("{file}: {e}"))?;
    let name = file
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("design")
        .to_string();
    let top = top.unwrap_or_else(|| {
        let src = std::fs::read_to_string(&file).unwrap_or_default();
        if src.contains("module tb") || !src.contains(&format!("module {name}")) {
            "tb".to_string()
        } else {
            name.clone()
        }
    });
    let base = target_base()?;
    let work = base.join("emit-check").join(&name);
    fresh_dir(&work)?;
    let target = base.join("emit-check-build");

    // 1. Reference Verilator flow.
    let t = Instant::now();
    let r = run_capture(
        Command::new(ref_bin())
            .current_dir(&work)
            .env("LC_ALL", "C")
            .args([
                "--binary",
                "-Wno-fatal",
                "--no-skip-identical",
                "--dumpi-tree",
                "9",
            ])
            .arg("--dump-tree-addrids")
            .args(["-Mdir", "obj"])
            .arg(&file)
            .args(["--top-module", &top, "-o", "sim"]),
    )?;
    let ref_build = t.elapsed().as_secs_f64();
    if r.code != 0 {
        return Err(format!("reference verilator failed:\n{}", r.out));
    }
    let refo = run_capture(
        Command::new(work.join("obj/sim"))
            .current_dir(&work)
            .env("LC_ALL", "C"),
    )?;
    let tree_path = work.join(format!("obj/V{top}_990_final.tree"));
    let tree =
        std::fs::read_to_string(&tree_path).map_err(|e| format!("{}: {e}", tree_path.display()))?;

    // 2. Emit.
    let mut files = FileLineTable::new();
    let (ast, nl) = carc_ast::load::load_tree(&tree, &mut files)?;
    let opts = EmitOptions {
        top_name: top.clone(),
        source_file: file.to_string_lossy().into_owned(),
        runtime_path: rt_path(),
        ..EmitOptions::default()
    };
    let crate_dir = work.join("emitted");
    let em = emit_crate_files(&ast, nl, &files, &opts);
    for (rel, text) in &em.files {
        let p = crate_dir.join(rel);
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        std::fs::write(&p, text).map_err(|e| e.to_string())?;
    }
    println!("{name}: handled kinds: {}", em.handled.join(" "));
    let unsup = em.unsupported;
    if !unsup.is_empty() {
        return Err(format!(
            "unsupported by carc-emit:\n  {}",
            unsup.join("\n  ")
        ));
    }

    // 3. Build.
    let dbg = timed_cargo(&crate_dir, &target, false)?;
    let rel = timed_cargo(&crate_dir, &target, true)?;
    // 4. Run both and compare.
    let bin = target.join("release").join(format!("v{top}"));
    let got = run_capture(Command::new(&bin).current_dir(&work).env("LC_ALL", "C"))?;
    let (a, b) = (strip_summary(&refo.out), strip_summary(&got.out));
    let (fa, fb) = (finish_time(&refo.out), finish_time(&got.out));
    println!(
        "{name}: reference build {ref_build:.2}s (whole verilator --binary), emitted debug {dbg:.2}s, release {rel:.2}s"
    );
    if a != b {
        std::fs::write(work.join("ref.out"), &refo.out).ok();
        std::fs::write(work.join("got.out"), &got.out).ok();
        return Err(format!(
            "{name}: output differs (see {}/ref.out, got.out)",
            work.display()
        ));
    }
    if fa != fb || fa.is_none() {
        return Err(format!(
            "{name}: $finish time mismatch: ref {fa:?}, got {fb:?}"
        ));
    }
    if refo.code != got.code {
        return Err(format!(
            "{name}: exit status ref {} vs got {}",
            refo.code, got.code
        ));
    }
    println!(
        "{name}: PASS ($finish at {}, exit {})",
        fa.unwrap_or_default(),
        got.code
    );
    Ok(())
}

fn rt_path() -> String {
    let root = std::env::var("CARCILATOR_ROOT")
        .unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/..").to_string());
    format!("{root}/crates/carcilator-rt")
}

/// `$CARGO_TARGET_DIR`, which must be exported (no shared `/tmp` fallback).
fn target_base() -> Result<PathBuf, String> {
    match std::env::var_os("CARGO_TARGET_DIR") {
        Some(v) if !v.is_empty() => Ok(PathBuf::from(v)),
        _ => Err("CARGO_TARGET_DIR is not set; export it (work dirs live under it)".into()),
    }
}

/// Remove `path` if it is a real directory, then recreate it empty. Refuses a symlink or any
/// non-directory so `remove_dir_all` can never be steered through a planted link.
fn fresh_dir(path: &Path) -> Result<(), String> {
    match std::fs::symlink_metadata(path) {
        Ok(m) if m.file_type().is_symlink() => {
            return Err(format!("refusing to remove symlink {}", path.display()));
        }
        Ok(m) if !m.is_dir() => {
            return Err(format!(
                "refusing to remove non-directory {}",
                path.display()
            ));
        }
        Ok(_) => std::fs::remove_dir_all(path).map_err(|e| format!("{}: {e}", path.display()))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("{}: {e}", path.display())),
    }
    std::fs::create_dir_all(path).map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> PathBuf {
        let base = target_base().expect("CARGO_TARGET_DIR exported");
        let d = base.join("emit-check-tests").join(tag);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn fresh_dir_replaces_real_directory() {
        let d = scratch("real").join("w");
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("old"), "x").unwrap();
        fresh_dir(&d).unwrap();
        assert!(d.is_dir() && !d.join("old").exists());
    }

    #[test]
    fn fresh_dir_refuses_symlink() {
        let root = scratch("link");
        let victim = root.join("victim");
        std::fs::create_dir_all(&victim).unwrap();
        std::fs::write(victim.join("keep"), "x").unwrap();
        let l = root.join("l");
        let _ = std::fs::remove_file(&l);
        std::os::unix::fs::symlink(&victim, &l).unwrap();
        assert!(fresh_dir(&l).unwrap_err().contains("symlink"));
        assert!(victim.join("keep").exists());
    }

    #[test]
    fn fresh_dir_refuses_plain_file() {
        let f = scratch("file").join("f");
        std::fs::write(&f, "x").unwrap();
        assert!(fresh_dir(&f).unwrap_err().contains("non-directory"));
    }
}
