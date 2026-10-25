// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Pass-equivalence testing against the reference Verilator.
//!
//! A ported pass is checked by loading Verilator's `.tree` dump taken *before*
//! the pass (`carc_ast::load::load_tree`), running the Rust port on it, dumping
//! the result and structurally diffing it against Verilator's dump taken *after*
//! the pass (`carc_treediff`). Dumps come from `cargo xtask dump-ref <file.sv>`
//! (level 9, addrids); see `docs/reference-dumps.md` for the stage names.
//!
//! Fixture layout used by [`stage`]: `<dir>/V<top>_<NNN>_<stage>.tree`.

use std::path::{Path, PathBuf};

use carc_ast::{Ast, NodeId};
use carc_passes::Ctx;

pub use carc_treediff::Options as DiffOptions;

/// Find the dump file for `stage` in `dir`. `occurrence` picks among repeated
/// stages (`const`, `life`, ...): 0 = first in pipeline order. Panics with the
/// list of available stages if it is missing.
pub fn stage(dir: impl AsRef<Path>, stage: &str, occurrence: usize) -> PathBuf {
    let dir = dir.as_ref();
    let mut hits: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("reading {}: {e}", dir.display()))
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.extension().is_some_and(|x| x == "tree")
                && p.file_stem()
                    .and_then(|s| s.to_str())
                    .and_then(|s| s.splitn(3, '_').nth(2))
                    == Some(stage)
        })
        .collect();
    hits.sort();
    hits.get(occurrence).cloned().unwrap_or_else(|| {
        panic!(
            "no stage `{stage}` #{occurrence} in {} (found {})",
            dir.display(),
            hits.len()
        )
    })
}

/// The dump file immediately following `path` in pipeline (file-number) order.
pub fn next_stage(path: impl AsRef<Path>) -> PathBuf {
    let path = path.as_ref();
    let dir = path.parent().expect("dump has a directory");
    let mut all: Vec<PathBuf> = std::fs::read_dir(dir)
        .expect("reading dump dir")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "tree"))
        .collect();
    all.sort();
    let i = all
        .iter()
        .position(|p| p == path)
        .expect("dump is in its dir");
    all.get(i + 1).cloned().expect("a later stage exists")
}

/// Load `before`, run `pass` on it, and diff the result against `after`.
/// Returns the diff report text on mismatch. `ctx` supplies the options (set
/// them to what the reference run used); its `diag.files` is replaced by the
/// loaded dump's file table.
pub fn check_pass(
    before: impl AsRef<Path>,
    after: impl AsRef<Path>,
    opts: &DiffOptions,
    ctx: &mut Ctx,
    pass: impl FnOnce(&mut Ast, NodeId, &mut Ctx),
) -> Result<(), String> {
    let read = |p: &Path| {
        std::fs::read_to_string(p).unwrap_or_else(|e| panic!("reading {}: {e}", p.display()))
    };
    let (before, after) = (before.as_ref(), after.as_ref());
    ctx.diag.files = carc_util::FileLineTable::default();
    let (mut ast, root) = carc_ast::load::load_tree(&read(before), &mut ctx.diag.files)
        .map_err(|e| format!("loading {}: {e}", before.display()))?;
    pass(&mut ast, root, ctx);
    if let Err(e) = ast.broken_check() {
        return Err(format!("broken tree after pass: {e}"));
    }
    let ours = ast.dump_tree_file(root, &ctx.diag.files);
    if let Ok(p) = std::env::var("CARC_DUMP_OURS") {
        // Debug aid: write our post-pass tree for manual inspection.
        let _ = std::fs::write(p, &ours);
    }
    let report = carc_treediff::diff_texts(&ours, &read(after), opts)?;
    if report.total == 0 {
        Ok(())
    } else {
        let mut s = format!("{} difference(s) vs {}:\n", report.total, after.display());
        for d in &report.shown {
            s.push_str(&format!("  {d}\n"));
        }
        Err(s)
    }
}
