// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Interpreter behaviour beyond the two required scheduler tests.
mod common;
use carc_interp::{ExitStatus, Interp, RtOptions};
use carc_ir::*;
use carcilator_rt::context::Context;
use common::*;

/// `$finish` does not terminate the process (Verilator, observed): later statements run, other
/// processes of the same time step run, and later time steps never do.
#[test]
fn finish_completes_the_time_step() {
    let d = one_initial(&[], |b, _, _| {
        b.display(DisplayKind::Display, "before", &[]);
        b.sys_finish();
        b.display(DisplayKind::Display, "after", &[]);
        let one = b.uint(32, 1);
        let next = b.new_block();
        b.delay(one, next);
        b.switch_to(next);
        b.display(DisplayKind::Display, "never", &[]);
        b.ret(None);
    });
    let (st, out) = run(&d, RtOptions::default());
    assert_eq!(st, ExitStatus::Finish);
    assert_eq!(out, "before\n- :0: Verilog $finish\nafter\n");
}

/// Edge-triggered always block driven by a clock generated in an initial block.
#[test]
fn clocked_counter() {
    let mut d = Design::new();
    let t1 = d.types.bits(1, false, true);
    let t8 = d.types.bits(8, false, true);
    let mut def = Definition::new("t", DefKind::Module);
    let clk = def.vars.push(var("clk", t1));
    let cnt = def.vars.push(var("cnt", t8));
    // initial: clk = 0; cnt = 0; repeat 3 { #1 clk = 1; #1 clk = 0 } $display(cnt)
    let mut b = BodyBuilder::new(&mut d.types);
    let z = b.uint(1, 0);
    b.assign(Place::Var(clk), z);
    let z8 = b.uint(8, 0);
    b.assign(Place::Var(cnt), z8);
    let mut cur_bb = b.cur();
    for k in 0..6 {
        let one = b.uint(32, 1);
        let next = b.new_block();
        b.delay(one, next);
        b.switch_to(next);
        let v = b.uint(1, (k % 2 == 0) as u64);
        b.assign(Place::Var(clk), v);
        cur_bb = next;
    }
    let one = b.uint(32, 1);
    let last = b.new_block();
    b.delay(one, last);
    b.switch_to(last);
    let c = b.read(Place::Var(cnt), t8);
    b.display(DisplayKind::Display, "cnt=%0d t=%0t", &[c, c]);
    let _ = cur_bb;
    b.ret(None);
    let init = def.bodies.push(b.finish());
    def.procs.push(Process {
        kind: ProcKind::Initial,
        sens: Sensitivity::None,
        body: init,
        loc: SrcLoc::NONE,
    });
    let mut b = BodyBuilder::new(&mut d.types);
    let c = b.read(Place::Var(cnt), t8);
    let one = b.uint(8, 1);
    let s = b.bin(BinOp::Add, c, one);
    b.nba(Place::Var(cnt), s);
    b.ret(None);
    let body = def.bodies.push(b.finish());
    def.procs.push(Process {
        kind: ProcKind::Always,
        sens: Sensitivity::Explicit(EventExpr {
            terms: vec![EventTerm {
                edge: Edge::Pos,
                place: Place::Var(clk),
                iff: None,
            }],
        }),
        body,
        loc: SrcLoc::NONE,
    });
    let did = d.defs.push(def);
    let inst = d.insts.push(Instance {
        name: Symbol::new("t"),
        def: did,
        parent: None,
        children: vec![],
        ports: vec![],
        loc: SrcLoc::NONE,
    });
    d.tops.push(inst);
    verify(&d).expect("verifies");
    let mut i = Interp::new(&d, RtOptions::default(), Context::for_test());
    assert_eq!(i.run(), ExitStatus::Quiescent);
    // Posedges at t=1, 3, 5 (cnt X + 1 stays X unless initialised: it is 0 here).
    let out = String::from_utf8_lossy(i.ctx.captured()).into_owned();
    assert!(out.starts_with("cnt=3 "), "{out}");
}

/// Wire resolution: conflicting known drivers give X, a single driver wins over Z.
#[test]
fn wire_resolution() {
    let mut d = Design::new();
    let t1 = d.types.bits(1, false, true);
    let mut def = Definition::new("t", DefKind::Module);
    let w = def.vars.push(Var {
        name: Symbol::new("w"),
        ty: t1,
        kind: VarKind::Net {
            resolution: Resolution::Wire,
            kind: NetKind::Wire,
        },
        init: None,
        attrs: VarAttrs::default(),
        loc: SrcLoc::NONE,
    });
    for lit in ["1'bz", "1'b1"] {
        let mut b = BodyBuilder::new(&mut d.types);
        let v = b.lit(lit);
        b.assign(Place::Var(w), v);
        b.ret(None);
        let body = def.bodies.push(b.finish());
        def.procs.push(Process {
            kind: ProcKind::ContAssign,
            sens: Sensitivity::None,
            body,
            loc: SrcLoc::NONE,
        });
    }
    let mut b = BodyBuilder::new(&mut d.types);
    let one = b.uint(32, 1);
    let next = b.new_block();
    b.delay(one, next);
    b.switch_to(next);
    let r = b.read(Place::Var(w), t1);
    b.display(DisplayKind::Display, "w=%b", &[r]);
    b.ret(None);
    let body = def.bodies.push(b.finish());
    def.procs.push(Process {
        kind: ProcKind::Initial,
        sens: Sensitivity::None,
        body,
        loc: SrcLoc::NONE,
    });
    let did = d.defs.push(def);
    let inst = d.insts.push(Instance {
        name: Symbol::new("t"),
        def: did,
        parent: None,
        children: vec![],
        ports: vec![],
        loc: SrcLoc::NONE,
    });
    d.tops.push(inst);
    verify(&d).expect("verifies");
    let (_, out) = run(&d, RtOptions::default());
    assert_eq!(out, "w=1\n");
}

/// `$display` of an unknown value renders per LRM 21.2.1.
#[test]
fn display_unknown_bits() {
    let d = one_initial(&[], |b, _, _| {
        let v = b.lit("8'b10xz_01xx");
        b.display(DisplayKind::Display, "%b %h %0d", &[v, v, v]);
        b.ret(None);
    });
    let (_, out) = run(&d, RtOptions::default());
    assert_eq!(out, "10xz01xx XX X\n");
}

/// `fork ... join`: the parent resumes after the slowest child; children end by reaching the
/// join block (documented in cir-spec section 9).
#[test]
fn fork_join_waits_for_all_children() {
    let d = one_initial(&[], |b, _, _| {
        let (c1, c1b, c2, join) = (b.new_block(), b.new_block(), b.new_block(), b.new_block());
        b.terminate(Terminator::Fork {
            branches: vec![c1, c2],
            join: JoinKind::Join,
            resume: join,
        });
        b.switch_to(c1);
        let two = b.uint(32, 2);
        b.delay(two, c1b);
        b.switch_to(c1b);
        b.display(DisplayKind::Display, "A at %0d", &[two]);
        b.jump(join);
        b.switch_to(c2);
        b.display(DisplayKind::Display, "B", &[]);
        b.jump(join);
        b.switch_to(join);
        b.display(DisplayKind::Display, "joined", &[]);
        b.ret(None);
    });
    let (st, out) = run(&d, RtOptions::default());
    assert_eq!(st, ExitStatus::Quiescent);
    assert_eq!(out, "B\nA at 2\njoined\n");
}
