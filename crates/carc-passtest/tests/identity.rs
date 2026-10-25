// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! A no-op "pass" must reproduce its input dump; a real change must be reported.

use carc_passes::Ctx;
use carc_passtest::{DiffOptions, check_pass, stage};

const DIR: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../carc-ast/tests/fixtures/trees/counter"
);

#[test]
fn noop_pass_matches_its_own_dump() {
    let f = stage(DIR, "final", 0);
    check_pass(
        &f,
        &f,
        &DiffOptions::default(),
        &mut Ctx::for_test(),
        |_, _, _| {},
    )
    .unwrap();
}

#[test]
fn deleting_a_module_is_reported() {
    let f = stage(DIR, "final", 0);
    let r = check_pass(
        &f,
        &f,
        &DiffOptions::default(),
        &mut Ctx::for_test(),
        |ast, root, _| {
            let m = ast.op1p(root).expect("netlist has a module");
            let (m, relinker) = ast.unlink_fr_back(m);
            relinker.discard();
            ast.delete_tree(m);
        },
    );
    assert!(r.is_err(), "removing a module must produce differences");
}
