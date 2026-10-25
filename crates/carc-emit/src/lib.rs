// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Rust code emission for Carcilator models (EmitRust, the analogue of `V3EmitC*`).
//!
//! Port of V3EmitC.cpp / V3EmitCFunc.cpp / V3EmitCConstPool.cpp / V3EmitCModel.cpp /
//! V3EmitCMain.cpp (Verilator 5.053 rev 1838b6ed0), with Rust as the target language.
//!
//! The input is the final Verilator tree (`*_990_final.tree`, after `V3Descope`..`V3Order`
//! and the scheduling passes). The output is a cargo crate:
//!
//! * `src/root.rs`: the `#[repr(C)] Root` struct (`V<top>___024root`), `Root::new`, the
//!   `impl carcilator_rt::Model for Root` whose region hooks call the generated `_eval_*`
//!   functions, and the `events_pending` / `next_time_slot` / `final_` model methods
//!   (`V<top>.cpp`);
//! * `src/hot_N.rs` / `src/cold_N.rs`: the CFuncs, split by `--output-split` units
//!   (cold = `[SLOW]` CFuncs);
//! * `src/main.rs` (`--binary`, `V3EmitCMain`) or `src/lib.rs`;
//! * `Cargo.toml`.
//!
//! Unsupported AST nodes never abort emission: they are recorded, a placeholder is emitted and
//! [`emit_crate`] reports the list as an error.
#![forbid(unsafe_op_in_unsafe_fn)]

mod cargo_toml;
mod crate_layout;
mod expr;
mod func;
mod main_rs;
mod root;
mod stmt;
pub mod types;

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::Path;

use carc_ast::{Ast, NodeId, NodeKind};
use carc_util::FileLineTable;

use crate::types::Ty;

/// Options of the emitter (the subset of `V3Options` that affects emission).
#[derive(Clone, Debug)]
pub struct EmitOptions {
    /// Top module name (`--top-module`, e.g. `tb`): the package is `v<top>`.
    pub top_name: String,
    /// The source path as given on the verilator command line. The tree loader interns
    /// placeholder file names (`tree#N`), so every such fileline is rendered with this path.
    pub source_file: String,
    /// `--output-split` (default 20000 node-count units per file).
    pub output_split: usize,
    /// `--binary`: emit `main.rs` instead of `lib.rs`.
    pub binary: bool,
    /// Directory of the `carcilator-rt` crate (`$CARCILATOR_ROOT/crates/carcilator-rt`).
    pub runtime_path: String,
}

impl Default for EmitOptions {
    fn default() -> Self {
        EmitOptions {
            top_name: String::new(),
            source_file: String::new(),
            output_split: 20000,
            binary: true,
            runtime_path: concat!(env!("CARGO_MANIFEST_DIR"), "/../carcilator-rt").to_string(),
        }
    }
}

/// The generated files and the unsupported-node report.
#[derive(Debug, Default)]
pub struct Emitted {
    /// `(path relative to the crate root, contents)`.
    pub files: Vec<(String, String)>,
    /// Sorted, de-duplicated descriptions of everything that could not be emitted.
    pub unsupported: Vec<String>,
    /// AST node kinds the emitter handled (sorted).
    pub handled: Vec<String>,
}

/// Emit into memory.
pub fn emit_crate_files(
    ast: &Ast,
    netlist: NodeId,
    files: &FileLineTable,
    opts: &EmitOptions,
) -> Emitted {
    let mut g = Gen::new(ast, netlist, files, opts);
    g.run()
}

/// Emit into `out_dir` and return the unsupported list (empty = complete).
pub fn emit_crate_report(
    ast: &Ast,
    netlist: NodeId,
    files: &FileLineTable,
    opts: &EmitOptions,
    out_dir: &Path,
) -> io::Result<Vec<String>> {
    let em = emit_crate_files(ast, netlist, files, opts);
    for (rel, text) in &em.files {
        let p = out_dir.join(rel);
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d)?;
        }
        std::fs::write(&p, text)?;
    }
    Ok(em.unsupported)
}

/// Emit into `out_dir`; an error if anything was unsupported.
pub fn emit_crate(
    ast: &Ast,
    netlist: NodeId,
    files: &FileLineTable,
    opts: &EmitOptions,
    out_dir: &Path,
) -> io::Result<()> {
    let unsupported = emit_crate_report(ast, netlist, files, opts, out_dir)?;
    if unsupported.is_empty() {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "unsupported by carc-emit:\n  {}",
            unsupported.join("\n  ")
        )))
    }
}

/// How a CFunc parameter or local is reached from the body.
#[derive(Clone, Debug)]
pub(crate) struct LocalVar {
    pub ty: Ty,
    /// `&T` / `&mut T` parameter: reads and writes go through `(*name)`.
    pub by_ref: bool,
}

/// Per-function emission state.
#[derive(Default)]
pub(crate) struct FnCtx {
    pub locals: BTreeMap<NodeId, LocalVar>,
    pub local_names: BTreeMap<String, NodeId>,
    pub is_async: bool,
    pub is_static: bool,
    pub ret: Option<Ty>,
    pub name: String,
    pub in_ctor_reset: bool,
}

/// Signature of a CFunc as seen by its call sites.
#[derive(Clone, Debug)]
pub(crate) struct Sig {
    pub name: String,
    pub is_static: bool,
    pub is_async: bool,
    /// Kind per parameter: 0 = by value, 1 = `&`, 2 = `&mut`.
    pub params: Vec<(u8, Ty)>,
    pub ret: Ty,
    pub skipped: bool,
}

pub(crate) struct Gen<'a> {
    pub ast: &'a Ast,
    pub netlist: NodeId,
    pub files: &'a FileLineTable,
    pub opts: &'a EmitOptions,
    pub unsupported: BTreeSet<String>,
    pub handled: BTreeSet<String>,
    /// Root-module variables: name -> storage type.
    pub root_vars: BTreeMap<String, Ty>,
    pub fx: FnCtx,
    pub sigs: BTreeMap<NodeId, Sig>,
}

impl<'a> Gen<'a> {
    fn new(ast: &'a Ast, netlist: NodeId, files: &'a FileLineTable, opts: &'a EmitOptions) -> Self {
        Gen {
            ast,
            netlist,
            files,
            opts,
            unsupported: BTreeSet::new(),
            handled: BTreeSet::new(),
            root_vars: BTreeMap::new(),
            fx: FnCtx::default(),
            sigs: BTreeMap::new(),
        }
    }

    pub(crate) fn unsupported(&mut self, what: impl Into<String>) {
        self.unsupported.insert(what.into());
    }

    pub(crate) fn handled(&mut self, kind: NodeKind) {
        self.handled.insert(kind.name().to_string());
    }

    /// File name and line of a node (`FileLine::filename()`/`lineno()`); `tree#N` placeholder
    /// names are replaced with `EmitOptions::source_file`.
    pub(crate) fn file_line(&self, id: NodeId) -> (String, u32) {
        let fl = self.ast.fileline(id);
        let name = self.files.filename(fl);
        let name = if name.starts_with("tree#") {
            self.opts.source_file.as_str()
        } else {
            name
        };
        (name.to_string(), self.files.first_lineno(fl))
    }

    /// The root module (`V<top>___024root`).
    pub(crate) fn root_module(&self) -> Option<NodeId> {
        let mods = self.ast.op_list(self.netlist, 1);
        let mut first = None;
        for m in mods {
            if self.ast.kind(m) != NodeKind::Module {
                continue;
            }
            first.get_or_insert(m);
            if self.ast.module_data(m).name == "__024root" {
                return Some(m);
            }
        }
        first
    }

    fn run(&mut self) -> Emitted {
        let Some(m) = self.root_module() else {
            self.unsupported("no root MODULE in the netlist");
            return Emitted {
                unsupported: self.unsupported.iter().cloned().collect(),
                ..Emitted::default()
            };
        };
        let files = self.emit_all(m);
        Emitted {
            files,
            unsupported: self.unsupported.iter().cloned().collect(),
            handled: self.handled.iter().cloned().collect(),
        }
    }
}
