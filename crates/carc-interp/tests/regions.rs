// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Scheduler semantics: region ordering and four-state branches. Expected text comes from the
//! LRM (section 4.4 regions, 12.4 `if` with an unknown condition) and was cross-checked against
//! the reference Verilator where it models the construct.
mod common;
use carc_interp::{ExitStatus, RtOptions};
use carc_ir::*;
use common::*;

#[test]
fn regions_blocking_vs_nba() {
    // initial begin
    //   a = 1; b = 2;
    //   a <= b; b <= a;            // swap through the NBA region
    //   $display("pre  a=%0d b=%0d", a, b);
    //   $strobe("strobe a=%0d b=%0d", a, b);   // postponed: sees the NBA result
    //   #1 $display("post a=%0d b=%0d", a, b);
    // end
    let d = one_initial(&[("a", 8), ("b", 8)], |b, v, t| {
        let (a, bb) = (v[0], v[1]);
        let one = b.uint(8, 1);
        b.assign(Place::Var(a), one);
        let two = b.uint(8, 2);
        b.assign(Place::Var(bb), two);
        let rb = b.read(Place::Var(bb), t[1]);
        b.nba(Place::Var(a), rb);
        let ra = b.read(Place::Var(a), t[0]);
        b.nba(Place::Var(bb), ra);
        let ra = b.read(Place::Var(a), t[0]);
        let rb = b.read(Place::Var(bb), t[1]);
        b.display(DisplayKind::Display, "pre  a=%0d b=%0d", &[ra, rb]);
        b.display(DisplayKind::Strobe, "strobe a=%0d b=%0d", &[ra, rb]);
        let delay = b.uint(32, 1);
        let next = b.new_block();
        b.delay(delay, next);
        b.switch_to(next);
        let ra = b.read(Place::Var(a), t[0]);
        let rb = b.read(Place::Var(bb), t[1]);
        b.display(DisplayKind::Display, "post a=%0d b=%0d", &[ra, rb]);
        b.ret(None);
    });
    let (st, out) = run(&d, RtOptions::default());
    assert_eq!(st, ExitStatus::Quiescent);
    assert_eq!(out, "pre  a=1 b=2\nstrobe a=2 b=1\npost a=2 b=1\n");
}

fn if_x(x_is: XBranch) -> String {
    let d = one_initial(&[], |b, _, _| {
        let x = b.lit("1'bx");
        let (then_, else_) = (b.new_block(), b.new_block());
        b.terminate(Terminator::Branch {
            cond: x,
            then_,
            else_,
            x_is,
        });
        b.switch_to(then_);
        b.display(DisplayKind::Display, "then", &[]);
        b.ret(None);
        b.switch_to(else_);
        b.display(DisplayKind::Display, "else", &[]);
        b.ret(None);
    });
    run(&d, RtOptions::default()).1
}

#[test]
fn four_state_if_x_takes_else() {
    // LRM 12.4: an unknown condition is false, so `if (x)` runs the else branch.
    assert_eq!(if_x(XBranch::Else), "else\n");
    // The other CIR variant (used by constructs whose LRM rule picks the first arm).
    assert_eq!(if_x(XBranch::Then), "then\n");
}
