// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Round-trip tests for `carc_ast::load::load_tree`: every real reference-Verilator
//! `--dump-tree-addrids --dumpi-tree 9` stage dump must load and re-dump byte for byte.
//!
//! * `fixtures_roundtrip` runs the committed stages under `tests/fixtures/trees/<design>/`.
//! * `reference_roundtrip` runs every stage of every design found under `$CARC_TREE_DIR`
//!   (default `/dev/shm/carc-tmp-t10l`, one sub-directory per design) and prints the per-stage
//!   pass rate. It is skipped when that directory does not exist. Generate it with
//!   `verilator --cc --no-skip-identical --dumpi-tree 9 --dump-tree-addrids -Mdir D design.sv`.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use carc_ast::load::load_tree;
use carc_util::FileLineTable;

/// `Ok(())` when load + dump reproduces `text`; otherwise the first differing line.
fn roundtrip(text: &str) -> Result<(), String> {
    let mut fls = FileLineTable::new();
    let (ast, root) = load_tree(text, &mut fls)?;
    let out = ast.dump_tree_file(root, &fls);
    if out == text {
        return Ok(());
    }
    let mut a = text.lines();
    let mut b = out.lines();
    let mut n = 1;
    loop {
        match (a.next(), b.next()) {
            (Some(x), Some(y)) if x == y => n += 1,
            (x, y) => {
                return Err(format!(
                    "line {n} differs\n  want: {}\n  got:  {}",
                    x.unwrap_or("<eof>"),
                    y.unwrap_or("<eof>")
                ));
            }
        }
    }
}

fn trees_in(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|x| x == "tree"))
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

fn designs_in(root: &Path) -> Vec<(String, Vec<PathBuf>)> {
    let mut v = Vec::new();
    let Ok(rd) = std::fs::read_dir(root) else {
        return v;
    };
    for e in rd.filter_map(|e| e.ok()) {
        let p = e.path();
        if p.is_dir() {
            let t = trees_in(&p);
            if !t.is_empty() {
                v.push((e.file_name().to_string_lossy().into_owned(), t));
            }
        }
    }
    v.sort();
    v
}

/// Run all `files` of one design; returns (passes, report of failures).
fn run_design(name: &str, files: &[PathBuf]) -> (usize, String) {
    let mut pass = 0;
    let mut report = String::new();
    for f in files {
        let text = std::fs::read_to_string(f).unwrap();
        match roundtrip(&text) {
            Ok(()) => pass += 1,
            Err(e) => {
                let _ = writeln!(
                    report,
                    "{name}/{}: {e}",
                    f.file_name().unwrap().to_string_lossy()
                );
            }
        }
    }
    (pass, report)
}

fn check_root(root: &Path, must_be_perfect: &[&str]) {
    let mut bad = String::new();
    for (name, files) in designs_in(root) {
        let (pass, report) = run_design(&name, &files);
        eprintln!("{name}: {pass}/{} stages round-trip", files.len());
        if must_be_perfect.contains(&name.as_str()) {
            bad.push_str(&report);
        } else if !report.is_empty() {
            let n = if std::env::var("CARC_RT_VERBOSE").is_ok() {
                usize::MAX
            } else {
                6
            };
            eprintln!("{}", report.lines().take(n).collect::<Vec<_>>().join("\n"));
        }
    }
    assert!(bad.is_empty(), "round-trip failures:\n{bad}");
}

#[test]
fn fixtures_roundtrip() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/trees");
    check_root(&root, &["counter", "alu", "hier", "func", "timing"]);
}

#[test]
fn reference_roundtrip() {
    let root =
        std::env::var("CARC_TREE_DIR").unwrap_or_else(|_| "/dev/shm/carc-tmp-t10l".to_string());
    check_root(
        Path::new(&root),
        &["counter", "alu", "hier", "func", "timing"],
    );
}

/// Debug aid: `CARC_RT_FILE=path/to/x.tree cargo test -p carc-ast --test load single_file`.
#[test]
fn single_file() {
    let Ok(f) = std::env::var("CARC_RT_FILE") else {
        return;
    };
    let text = std::fs::read_to_string(f).unwrap();
    if let Err(e) = roundtrip(&text) {
        panic!("{e}");
    }
}

/// The loaded graph is a real AST, not just text: kinds, op slots, links and constants.
#[test]
fn loaded_structure() {
    use carc_ast::NodeKind;
    let p = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/trees/counter/Vcounter_990_final.tree");
    let text = std::fs::read_to_string(p).unwrap();
    let mut fls = FileLineTable::new();
    let (ast, root) = load_tree(&text, &mut fls).unwrap();
    assert_eq!(ast.kind(root), NodeKind::Netlist);
    let mut n_var_ref = 0;
    let mut linked = 0;
    let mut consts = 0;
    let mut stack = vec![root];
    while let Some(n) = stack.pop() {
        match ast.kind(n) {
            NodeKind::VarRef => {
                n_var_ref += 1;
                let d = ast.var_ref_data(n);
                if d.var_scopep.is_some() || d.varp.is_some() {
                    linked += 1;
                }
            }
            NodeKind::Const => {
                consts += 1;
                assert!(ast.dtype(n).is_some(), "Const without dtype");
            }
            _ => {}
        }
        for slot in 1..=4 {
            stack.extend(ast.op_list(n, slot));
        }
    }
    assert!(
        n_var_ref > 0 && linked > 0,
        "VarRefs must link their Var/VarScope"
    );
    assert!(consts > 0);
    assert!(ast.netlist_data(root).type_tablep.is_some());
}
