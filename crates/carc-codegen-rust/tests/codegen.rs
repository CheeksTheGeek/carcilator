// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `rust_equals_interp`: the generated Rust model prints exactly what `carc-interp` prints.
mod common;
use carc_ir::*;
use common::*;

#[test]
fn counter_display() {
    let d = one_initial(&[("a", 8)], |b, vars, tys| {
        let one = b.uint(8, 1);
        let a = b.read(Place::Var(vars[0]), tys[0]);
        let s = b.bin(BinOp::Add, a, one);
        b.assign(Place::Var(vars[0]), s);
        let a2 = b.read(Place::Var(vars[0]), tys[0]);
        show(b, a2);
        b.sys_finish();
    });
    rust_equals_interp(&d, "counter_display");
}
