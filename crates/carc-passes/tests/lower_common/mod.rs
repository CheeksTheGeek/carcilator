// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Shared helpers of the p2-lower pass-equivalence tests.
#![allow(dead_code)]

use carc_ast::{Ast, NodeId};
use carc_passes::Ctx;
use carc_passtest::{DiffOptions, check_pass};
use std::path::PathBuf;

/// `fixtures/<pass>/<name>/{before,after}.tree` (regenerate with `fixtures/regen.sh`).
pub fn fixture(pass: &str, name: &str) -> (PathBuf, PathBuf) {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(pass)
        .join(name);
    (dir.join("before.tree"), dir.join("after.tree"))
}

/// A context with the options of a default `verilator --cc` run (`-O1`-style defaults).
pub fn ctx() -> Ctx {
    Ctx::for_test()
}

/// A context whose options were parsed from `args` (e.g. `["-O0"]`).
pub fn ctx_with(args: &[&str]) -> Ctx {
    let mut c = Ctx::for_test();
    let mut full: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    full.push("--cc".into());
    c.opts = carc_options::options::Options::parse(&full).expect("options parse");
    c
}

/// Run `pass` on the fixture and compare with the reference (`strict` also compares
/// attributes, link targets and full dtype descriptions).
pub fn check(
    pass: &str,
    name: &str,
    strict: bool,
    ctx: &mut Ctx,
    run: impl FnOnce(&mut Ast, NodeId, &mut Ctx),
) -> Result<(), String> {
    let (before, after) = fixture(pass, name);
    let opts = DiffOptions {
        strict,
        ..DiffOptions::default()
    };
    // CARC_DUMP_OURS=<dir> writes our post-pass tree to <dir>/<pass>_<name>.tree
    check_pass(before, after, &opts, ctx, |ast, root, ctx| {
        run(ast, root, ctx);
        if let Ok(dir) = std::env::var("CARC_DUMP_OURS") {
            let text = ast.dump_tree_file(root, &ctx.diag.files);
            let _ = std::fs::write(format!("{dir}/{pass}_{name}.tree"), text);
        }
    })
}

/// Number of differences in a strict comparison (0 when equal), printed for the report.
pub fn strict_count(
    pass: &str,
    name: &str,
    ctx: &mut Ctx,
    run: impl FnOnce(&mut Ast, NodeId, &mut Ctx),
) -> usize {
    let n = match check(pass, name, true, ctx, run) {
        Ok(()) => 0,
        Err(e) => {
            if std::env::var("CARC_STRICT_VERBOSE").is_ok() {
                eprintln!("{}", e.lines().take(6).collect::<Vec<_>>().join("\n"));
            }
            e.split_whitespace()
                .next()
                .and_then(|w| w.parse().ok())
                .unwrap_or_else(|| panic!("strict check failed to run: {e}"))
        }
    };
    eprintln!("STRICT {pass}/{name}: {n} difference(s)");
    n
}

/// Tree dumps do not print `AstVar::attrSplitVar`, so the loader cannot recover it; restore
/// the `/* verilator split_var */` attribute of the named variables from the design source.
pub fn mark_split_var(ast: &mut Ast, root: NodeId, names: &[&str]) {
    struct V<'a>(&'a [&'a str]);
    impl carc_ast::Visitor for V<'_> {
        fn visit_var(&mut self, ast: &mut Ast, id: NodeId) {
            if self.0.contains(&ast.var_data(id).name.as_str()) {
                ast.var_data_mut(id).attr_split_var = true;
            }
        }
    }
    ast.accept(&mut V(names), root);
}
