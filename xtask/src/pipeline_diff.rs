// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `cargo xtask pipeline-diff <file.sv> [--top tb] [--strict] [--all] [-- verilator args]`: run the
//! reference Verilator and `carcilator --reference-port` with `--dumpi-tree 9`, pair the stage
//! dumps by name in pipeline order (counters differ whenever a conditional stage is absent) and
//! report the first stage whose trees diverge. The `prelinkdot*` substeps are skipped: carcilator
//! runs `linkDotGuts` in one step.

use std::path::Path;
use std::process::ExitCode;

use crate::diff::{fresh_dir, pick_top, split_args, target_base, verilate};

/// `(number, stage)` of every `<prefix>_NNN_<stage>.tree` in `dir`, in file-number order.
fn stages(dir: &Path) -> Vec<(u32, String, std::path::PathBuf)> {
    let mut v = Vec::new();
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            let Some(stem) = n.strip_suffix(".tree") else {
                continue;
            };
            let mut parts = stem.splitn(3, '_');
            let (_prefix, num, stage) = (parts.next(), parts.next(), parts.next());
            if let (Some(num), Some(stage)) = (num, stage)
                && let Ok(num) = num.parse::<u32>()
            {
                v.push((num, stage.to_string(), e.path()));
            }
        }
    }
    v.sort();
    v
}

fn skip(stage: &str) -> bool {
    stage.starts_with("prelinkdot")
}

fn run(args: &[String]) -> Result<bool, String> {
    let (mine, extra) = split_args(args);
    let mut file = None;
    let mut top = None;
    let mut strict = false;
    let mut all = false;
    let mut it = mine.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--top" => top = it.next().cloned(),
            "--strict" => strict = true,
            "--all" => all = true,
            _ => file = Some(a.clone()),
        }
    }
    let file =
        file.ok_or("usage: pipeline-diff <file.sv> [--top tb] [--strict] [--all] [-- args]")?;
    let file = std::fs::canonicalize(&file).map_err(|e| format!("{file}: {e}"))?;
    let top = top.unwrap_or_else(|| pick_top(&file));
    let name = file.file_stem().and_then(|s| s.to_str()).unwrap_or("d");
    let base = target_base()?.join("xtask-pipeline-diff").join(name);
    let (rdir, odir) = (base.join("ref"), base.join("ours"));
    fresh_dir(&rdir)?;
    fresh_dir(&odir)?;
    let rv = verilate(true, &file, &top, &rdir, &extra, true)?;
    if rv.code != 0 {
        return Err(format!("reference verilator failed:\n{}", rv.out));
    }
    let ov = verilate(false, &file, &top, &odir, &extra, true)?;
    if ov.code != 0 {
        println!(
            "carcilator exited {}: {}",
            ov.code,
            ov.out.lines().rev().take(3).collect::<Vec<_>>().join(" | ")
        );
    }
    let rs: Vec<_> = stages(&rdir.join("obj"))
        .into_iter()
        .filter(|s| !skip(&s.1))
        .collect();
    let os: Vec<_> = stages(&odir.join("obj"))
        .into_iter()
        .filter(|s| !skip(&s.1))
        .collect();
    let opts = carc_treediff::Options {
        strict,
        ..carc_treediff::Options::default()
    };
    let mut ri = 0;
    let mut clean = true;
    for (num, stage, path) in &os {
        // Find the next reference stage of the same name; stages the reference ran that we do not
        // (pure-optimisation stubs and unported conditional passes) are reported once.
        let Some(off) = rs[ri..].iter().position(|r| &r.1 == stage) else {
            println!(
                "stage {num:03}_{stage}: no counterpart in the reference after its stage {ri}"
            );
            return Ok(false);
        };
        for missed in &rs[ri..ri + off] {
            println!("reference-only stage {:03}_{}", missed.0, missed.1);
        }
        let r = &rs[ri + off];
        ri += off + 1;
        let (a, b) = (
            std::fs::read_to_string(path).map_err(|e| e.to_string())?,
            std::fs::read_to_string(&r.2).map_err(|e| e.to_string())?,
        );
        let rep = carc_treediff::diff_texts(&a, &b, &opts)?;
        if rep.total > 0 {
            println!(
                "FIRST DIVERGENCE at ours {num:03}_{stage} vs ref {:03}_{stage}: {} difference(s)",
                r.0, rep.total
            );
            for d in rep.shown.iter().take(10) {
                println!("  {}: {}", d.path, d.message);
            }
            println!("trees: {} {}", path.display(), r.2.display());
            if !all {
                return Ok(false);
            }
            clean = false;
        }
    }
    if let Some(rest) = rs.get(ri..).filter(|r| !r.is_empty()) {
        println!(
            "all {} of our stages match; ours stops before reference stage {:03}_{} ({} more)",
            os.len(),
            rest[0].0,
            rest[0].1,
            rest.len()
        );
        return Ok(false);
    }
    if clean {
        println!("all {} stages match", os.len());
    }
    Ok(clean)
}

pub fn main(args: &[String]) -> ExitCode {
    match run(args) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("pipeline-diff: {e}");
            ExitCode::FAILURE
        }
    }
}
