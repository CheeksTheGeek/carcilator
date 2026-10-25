//! Shared helpers for the pass-equivalence tests.
#![allow(dead_code)]

use std::path::PathBuf;

use carc_ast::{Ast, NodeId};
use carc_passes::Ctx;
use carc_passtest::{DiffOptions, check_pass};

/// `tests/fixtures/<pass>/<case>/{before,after}.tree`.
pub fn fixture(pass: &str, case: &str) -> (PathBuf, PathBuf) {
    let d = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(pass)
        .join(case);
    (d.join("before.tree"), d.join("after.tree"))
}

/// Run `pass` on the `before` dump and diff against `after` (default, non-strict
/// diff). `setup` adjusts the options to what the reference run used. Also runs the
/// strict diff and prints its difference count (`strict-diffs <pass>/<case>: N`)
/// so it shows up with `--nocapture`.
pub fn equiv(
    pass: &str,
    case: &str,
    setup: impl Fn(&mut Ctx),
    run: impl Fn(&mut Ast, NodeId, &mut Ctx),
) {
    let (before, after) = fixture(pass, case);
    let mut ctx = Ctx::for_test();
    setup(&mut ctx);
    let strict = DiffOptions {
        strict: true,
        max_diffs: 8,
        ..DiffOptions::default()
    };
    let mut sctx = Ctx::for_test();
    setup(&mut sctx);
    let dump_dir = std::env::var("CARC_DUMP_OUT").ok();
    let run = |ast: &mut Ast, root: NodeId, ctx: &mut Ctx| {
        run(ast, root, ctx);
        if let Some(d) = &dump_dir {
            let _ = std::fs::create_dir_all(d);
            let txt = ast.dump_tree_file(root, &ctx.diag.files);
            std::fs::write(format!("{d}/{pass}-{}.tree", case.replace('/', "_")), txt).unwrap();
        }
    };
    let sres = check_pass(&before, &after, &strict, &mut sctx, &run);
    let n = match &sres {
        Ok(()) => 0,
        Err(s) => s
            .split(" difference(s)")
            .next()
            .and_then(|x| x.parse::<usize>().ok())
            .unwrap_or(usize::MAX),
    };
    eprintln!("strict-diffs {pass}/{case}: {n}");
    if let Err(s) = &sres {
        eprintln!("{s}");
    }
    if let Err(e) = check_pass(&before, &after, &DiffOptions::default(), &mut ctx, &run) {
        panic!("{pass}/{case}: {e}");
    }
}
