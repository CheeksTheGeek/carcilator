// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Directed oracle tests: each design runs in `carc-interp` before and after optimisation and
//! must print the same bytes and end the same way, under both `x_initial` policies.
mod common;
use carc_ir::*;
use common::*;

#[test]
fn fold_constant_arithmetic() {
    let d = one_initial(&[], |b, _, _| {
        let a = b.uint(8, 200);
        let c = b.uint(8, 100);
        for op in [
            BinOp::Add,
            BinOp::Sub,
            BinOp::Mul,
            BinOp::Div,
            BinOp::Mod,
            BinOp::Shl,
            BinOp::Shr,
            BinOp::Lt,
            BinOp::Eq,
        ] {
            let r = b.bin(op, a, c);
            show(b, r);
        }
        let z = b.uint(8, 0);
        let q = b.bin(BinOp::Div, a, z);
        show(b, q);
        let n = b.sint(8, -3);
        let m = b.sint(8, 2);
        let r = b.bin(BinOp::AShr, n, m);
        show(b, r);
        let e = b.sext(n, 20);
        show(b, e);
        let t = b.trunc(e, 3);
        show(b, t);
        b.ret(None);
    });
    let (s, o) = check(&d, "fold_constant_arithmetic");
    assert!(s.folded > 5, "{s:?}");
    assert!(count_ops(&o) < count_ops(&d));
}

#[test]
fn four_state_identities_are_x_exact() {
    let d = one_initial(&[("u", 8)], |b, vars, tys| {
        let z = b.lit("8'bzzzz_1010");
        let x = b.lit("8'bxxxx_0101");
        let ones = b.lit("8'hff");
        let zero = b.lit("8'h00");
        let uninit = b.read(Place::Var(vars[0]), tys[0]);
        for v in [z, x, uninit] {
            let r = b.bin(BinOp::And, v, ones);
            show(b, r);
            let r = b.bin(BinOp::Or, v, zero);
            show(b, r);
            let r = b.bin(BinOp::Add, v, zero);
            show(b, r);
            let r = b.bin(BinOp::Xor, v, v);
            show(b, r);
            let r = b.bin(BinOp::Eq, v, v);
            show(b, r);
            let r = b.bin(BinOp::CaseEq, v, v);
            show(b, r);
            let r = b.bin(BinOp::And, v, zero);
            show(b, r);
            let r = b.bin(BinOp::Or, v, ones);
            show(b, r);
            let r = b.bin(BinOp::Sub, v, v);
            show(b, r);
            let r = b.bin(BinOp::Mul, v, zero);
            show(b, r);
            let r = b.bin(BinOp::Shl, v, zero);
            show(b, r);
            let r = b.un(UnOp::Not, v);
            let r2 = b.un(UnOp::Not, r);
            show(b, r2);
            let c1 = b.lit("1'bz");
            let m = b.mux(c1, v, v);
            show(b, m);
            let c2 = b.lit("1'bx");
            let m = b.mux(c2, v, v);
            show(b, m);
            let lo = b.extract(v, zero, 4);
            let c = b.concat(&[v, lo]);
            let e = b.zext(c, 24);
            show(b, e);
        }
        b.ret(None);
    });
    let (s, o) = check(&d, "four_state_identities");
    eprintln!(
        "four_state: {} -> {} ops, {s:?}",
        count_ops(&d),
        count_ops(&o)
    );
    assert!(count_ops(&o) < count_ops(&d));
}

#[test]
fn case_equality_with_x_literal_folds_only_on_binary_operands() {
    // `bin === 8'bxxxx_0101` is 0 and `!==` is 1 when `bin` has no X/Z bit (two-state storage
    // widened to four-state); the same comparison of a value that may be X must stay.
    let d = one_initial(&[("u", 8)], |b, vars, tys| {
        let uninit = b.read(Place::Var(vars[0]), tys[0]);
        let two = b.cast(uninit, false, false);
        let bin = b.cast(two, false, true);
        for lit in ["8'bxxxx_0101", "8'bzzzz_zzzz", "8'b0000_000x"] {
            let k = b.lit(lit);
            for v in [bin, uninit] {
                let r = b.bin(BinOp::CaseEq, v, k);
                show(b, r);
                let r = b.bin(BinOp::CaseNe, k, v);
                show(b, r);
            }
        }
        b.ret(None);
    });
    let (s, o) = check(&d, "case_eq_x_literal");
    assert!(s.simplified >= 6, "{s:?}");
    assert!(count_ops(&o) < count_ops(&d));
}

#[test]
fn const_branch_with_x_condition() {
    for (then_x, name) in [(XBranch::Else, "else"), (XBranch::Then, "then")] {
        let d = one_initial(&[], |b, _, _| {
            let c = b.lit("1'bx");
            let t = b.new_block();
            let e = b.new_block();
            b.terminate(Terminator::Branch {
                cond: c,
                then_: t,
                else_: e,
                x_is: then_x,
            });
            b.switch_to(t);
            b.display(DisplayKind::Display, "then", &[]);
            b.ret(None);
            b.switch_to(e);
            b.display(DisplayKind::Display, "else", &[]);
            b.ret(None);
        });
        let (s, _) = check(&d, &format!("const_branch_x_{name}"));
        assert!(s.branches_folded >= 1);
    }
}

#[test]
fn const_switch_casez_casex() {
    for mode in [
        CaseMode::Case,
        CaseMode::CaseZ,
        CaseMode::CaseX,
        CaseMode::Inside,
    ] {
        for sel in ["4'b1z0x", "4'b1000", "4'bxxxx", "4'b0000"] {
            let d = one_initial(&[], |b, _, _| {
                let v = b.lit(sel);
                let l1 = b.lit("4'b1?0?");
                let l2 = b.lit("4'bxxxx");
                let l3 = b.lit("4'b0000");
                let bs: Vec<BlockId> = (0..4).map(|_| b.new_block()).collect();
                b.terminate(Terminator::Switch {
                    value: v,
                    cases: vec![
                        (
                            CaseLabel {
                                items: vec![CaseItem::Value(l1)],
                            },
                            bs[0],
                        ),
                        (
                            CaseLabel {
                                items: vec![CaseItem::Value(l2), CaseItem::Value(l3)],
                            },
                            bs[1],
                        ),
                        (
                            CaseLabel {
                                items: vec![CaseItem::Value(v)],
                            },
                            bs[2],
                        ),
                    ],
                    default: bs[3],
                    mode,
                    check: UniqPrio::None,
                });
                for (i, blk) in bs.iter().enumerate() {
                    b.switch_to(*blk);
                    b.display(DisplayKind::Display, &format!("arm{i}"), &[]);
                    b.ret(None);
                }
            });
            check(&d, &format!("const_switch_{mode:?}_{sel}"));
        }
    }
}

/// local k counts 0..6; each iteration picks a value in a diamond and joins.
#[test]
fn mem2reg_diamond_and_loop() {
    let d = one_initial(&[], |b, _, _| {
        let t32 = b.types().bits(32, false, false);
        let k = b.local("k", t32);
        let l = b.local("l", t32);
        let zero = b.uint(32, 0);
        b.assign(Place::Local(k), zero);
        let head = b.new_block();
        let body = b.new_block();
        let th = b.new_block();
        let el = b.new_block();
        let join = b.new_block();
        let exit = b.new_block();
        b.jump(head);
        b.switch_to(head);
        let kv = b.read(Place::Local(k), t32);
        let six = b.uint(32, 6);
        let c = b.bin(BinOp::Lt, kv, six);
        b.branch(c, body, exit);
        b.switch_to(body);
        let kv2 = b.read(Place::Local(k), t32);
        let one = b.uint(32, 1);
        let bit = b.bin(BinOp::And, kv2, one);
        b.branch(bit, th, el);
        b.switch_to(th);
        let a = b.uint(32, 111);
        b.assign(Place::Local(l), a);
        b.jump(join);
        b.switch_to(el);
        let a = b.uint(32, 222);
        b.assign(Place::Local(l), a);
        b.jump(join);
        b.switch_to(join);
        let lv = b.read(Place::Local(l), t32);
        let kv3 = b.read(Place::Local(k), t32);
        b.display(DisplayKind::Display, "%0d %0d", &[kv3, lv]);
        let one = b.uint(32, 1);
        let nk = b.bin(BinOp::Add, kv3, one);
        b.assign(Place::Local(k), nk);
        b.jump(head);
        b.switch_to(exit);
        let lv = b.read(Place::Local(l), t32);
        show(b, lv);
        b.ret(None);
    });
    let (s, _) = check(&d, "mem2reg_diamond_and_loop");
    assert!(s.forwarded > 0, "{s:?}");
}

/// Same value stored on both arms of a diamond is forwarded past the join.
#[test]
fn mem2reg_forwards_agreeing_arms() {
    let d = one_initial(&[("v", 8)], |b, vars, tys| {
        let t8 = b.types().bits(8, false, true);
        let l = b.local("l", t8);
        let c = b.read(Place::Var(vars[0]), tys[0]);
        let s = b.lit("8'bx1z0_1111");
        let th = b.new_block();
        let el = b.new_block();
        let join = b.new_block();
        let bit = b.extract(c, c, 1);
        b.branch(bit, th, el);
        b.switch_to(th);
        b.assign(Place::Local(l), s);
        b.jump(join);
        b.switch_to(el);
        b.assign(Place::Local(l), s);
        b.jump(join);
        b.switch_to(join);
        let r = b.read(Place::Local(l), t8);
        show(b, r);
        b.ret(None);
    });
    let (s, _) = check(&d, "mem2reg_agreeing_arms");
    // `s` dominates both arms but is defined before the branch, so both stores agree.
    assert!(s.forwarded >= 1, "{s:?}");
}

#[test]
fn cse_and_read_invalidation() {
    let d = one_initial(&[("v", 8), ("w", 8)], |b, vars, tys| {
        let five = b.uint(8, 5);
        b.assign(Place::Var(vars[0]), five);
        let r1 = b.read(Place::Var(vars[0]), tys[0]);
        let r1b = b.read(Place::Var(vars[0]), tys[0]);
        let s1 = b.bin(BinOp::Add, r1, r1b);
        let s2 = b.bin(BinOp::Add, r1b, r1);
        show(b, s1);
        show(b, s2);
        let nine = b.uint(8, 9);
        b.assign(Place::Var(vars[0]), nine);
        let r2 = b.read(Place::Var(vars[0]), tys[0]);
        show(b, r2);
        show(b, r1);
        // write to the other variable must not invalidate v's cached read, writing v must.
        let rw = b.read(Place::Var(vars[1]), tys[1]);
        let one = b.uint(8, 1);
        b.assign(Place::Var(vars[1]), one);
        let r3 = b.read(Place::Var(vars[0]), tys[0]);
        show(b, r3);
        show(b, rw);
        b.ret(None);
    });
    let (s, _) = check(&d, "cse_and_read_invalidation");
    assert!(s.cse >= 2, "{s:?}");
}

#[test]
fn dead_storage_is_removed_but_read_storage_stays() {
    let d = one_initial(&[("dead", 8), ("live", 8)], |b, vars, tys| {
        let a = b.uint(8, 3);
        b.assign(Place::Var(vars[0]), a);
        b.assign(Place::Var(vars[1]), a);
        let r = b.read(Place::Var(vars[1]), tys[1]);
        show(b, r);
        b.ret(None);
    });
    let (s, o) = check(&d, "dead_storage");
    assert_eq!(s.dead_var_writes, 1, "{s:?}");
    assert!(count_ops(&o) < count_ops(&d));
}

#[test]
fn dead_storage_respects_public_and_trace() {
    let mut d = one_initial(&[("dead", 8)], |b, vars, _| {
        let a = b.uint(8, 3);
        b.assign(Place::Var(vars[0]), a);
        b.ret(None);
    });
    d.defs[DefId::new(0)].vars[VarId::new(0)].attrs.public = true;
    let (s, _) = check(&d, "dead_storage_public");
    assert_eq!(s.dead_var_writes, 0);
    d.defs[DefId::new(0)].vars[VarId::new(0)].attrs.public = false;
    let opts = carc_opt::Options {
        trace: true,
        ..Default::default()
    };
    let (s, _) = check_opts(&d, "dead_storage_traced", &opts);
    assert_eq!(s.dead_var_writes, 0, "traced variables are observable");
}

/// A dead read in an Implicit process defines its sensitivity; deleting it would drop wakeups.
#[test]
fn implicit_sensitivity_read_is_kept() {
    let d = module(|d, def| {
        let t8 = d.types.bits(8, false, true);
        let a = def.vars.push(var("a", t8));
        let mut b = BodyBuilder::new(&mut d.types);
        let one = b.uint(32, 1);
        let b1 = b.new_block();
        let b2 = b.new_block();
        b.delay(one, b1);
        b.switch_to(b1);
        let five = b.uint(8, 5);
        b.assign(Place::Var(a), five);
        b.delay(one, b2);
        b.switch_to(b2);
        let six = b.uint(8, 6);
        b.assign(Place::Var(a), six);
        b.ret(None);
        let init = def.bodies.push(b.finish());
        def.procs.push(Process {
            kind: ProcKind::Initial,
            sens: Sensitivity::None,
            body: init,
            loc: SrcLoc::NONE,
        });
        let mut b = BodyBuilder::new(&mut d.types);
        let _dead = b.read(Place::Var(a), t8);
        b.display(DisplayKind::Display, "run", &[]);
        b.ret(None);
        let comb = def.bodies.push(b.finish());
        def.procs.push(Process {
            kind: ProcKind::AlwaysComb,
            sens: Sensitivity::Implicit,
            body: comb,
            loc: SrcLoc::NONE,
        });
    });
    let (_, o) = check(&d, "implicit_sensitivity");
    let n = o.defs[DefId::new(0)].bodies[BodyId::new(1)].blocks[BlockId::new(0)]
        .ops
        .len();
    assert_eq!(n, 2, "the dead read must survive in an implicit process");
    let (st, out) = run(&o, carc_interp::XInitial::Zero);
    assert_eq!(st, carc_interp::ExitStatus::Quiescent);
    assert!(out.matches("run").count() >= 2, "{out}");
}

fn func_design(lifetime: Lifetime) -> Design {
    module(|d, def| {
        let t8 = d.types.bits(8, false, true);
        let mut f = BodyBuilder::new(&mut d.types);
        let cnt = f.local("cnt", t8);
        let cur = f.read(Place::Local(cnt), t8);
        let one = f.uint(8, 1);
        let nx = f.bin(BinOp::Add, cur, one);
        f.assign(Place::Local(cnt), nx);
        f.ret(Some(nx));
        let fb = def.bodies.push(f.finish());
        let fid = def.funcs.push(Func {
            name: Symbol::new("f"),
            kind: FuncKind::Function,
            ret: t8,
            lifetime,
            body: fb,
            loc: SrcLoc::NONE,
        });
        let mut b = BodyBuilder::new(&mut d.types);
        for _ in 0..3 {
            let r = b.emit(
                t8,
                Op::Call {
                    callee: Callee::Func(fid),
                    args: vec![],
                },
            );
            show(&mut b, r);
        }
        b.ret(None);
        let body = def.bodies.push(b.finish());
        def.procs.push(Process {
            kind: ProcKind::Initial,
            sens: Sensitivity::None,
            body,
            loc: SrcLoc::NONE,
        });
    })
}

#[test]
fn static_function_locals_persist_across_calls() {
    let d = func_design(Lifetime::Static);
    let (_, _) = check(&d, "static_func");
    let (_, out) = run(&d, carc_interp::XInitial::Zero);
    assert_eq!(out, "00000001\n00000010\n00000011\n");
}

#[test]
fn automatic_function_locals_are_fresh() {
    let d = func_design(Lifetime::Automatic);
    check(&d, "automatic_func");
}

#[test]
fn output_argument_store_is_not_dead() {
    let d = module(|d, def| {
        let t8 = d.types.bits(8, false, true);
        let mut f = BodyBuilder::new(&mut d.types);
        let o = f.param("o", t8, ArgDir::Output);
        let seven = f.uint(8, 7);
        f.assign(Place::Local(o), seven);
        f.ret(None);
        let mut fbody = f.finish();
        fbody.params = vec![o];
        let fb = def.bodies.push(fbody);
        let void = d.types.void();
        let fid = def.funcs.push(Func {
            name: Symbol::new("g"),
            kind: FuncKind::Function,
            ret: void,
            lifetime: Lifetime::Automatic,
            body: fb,
            loc: SrcLoc::NONE,
        });
        let mut b = BodyBuilder::new(&mut d.types);
        let tmp = b.local("tmp", t8);
        b.emit(
            void,
            Op::Call {
                callee: Callee::Func(fid),
                args: vec![Arg::Place(Place::Local(tmp))],
            },
        );
        let r = b.read(Place::Local(tmp), t8);
        show(&mut b, r);
        b.ret(None);
        let body = def.bodies.push(b.finish());
        def.procs.push(Process {
            kind: ProcKind::Initial,
            sens: Sensitivity::None,
            body,
            loc: SrcLoc::NONE,
        });
    });
    check(&d, "output_arg");
    let (_, out) = run(&d, carc_interp::XInitial::Zero);
    assert_eq!(out, "00000111\n");
}

#[test]
fn fork_shared_local_is_not_forwarded() {
    let d = one_initial(&[], |b, _, _| {
        let t8 = b.types().bits(8, false, true);
        let l = b.local("l", t8);
        let one = b.uint(8, 1);
        b.assign(Place::Local(l), one);
        let child = b.new_block();
        let resume = b.new_block();
        b.terminate(Terminator::Fork {
            branches: vec![child],
            join: JoinKind::Join,
            resume,
        });
        b.switch_to(child);
        let two = b.uint(8, 2);
        b.assign(Place::Local(l), two);
        b.ret(None);
        b.switch_to(resume);
        let r = b.read(Place::Local(l), t8);
        show(b, r);
        b.ret(None);
    });
    check(&d, "fork_shared_local");
}

#[test]
fn partial_write_kills_forwarding() {
    let d = one_initial(&[], |b, _, _| {
        let t8 = b.types().bits(8, false, true);
        let l = b.local("l", t8);
        let a = b.lit("8'b1010_xz01");
        b.assign(Place::Local(l), a);
        let idx = b.uint(32, 2);
        let bit = b.lit("1'bx");
        b.assign(BodyBuilder::index(Place::Local(l), idx), bit);
        let r = b.read(Place::Local(l), t8);
        show(b, r);
        b.ret(None);
    });
    check(&d, "partial_write");
}

#[test]
fn unreachable_and_thread_cfg() {
    let d = one_initial(&[], |b, _, _| {
        let hop1 = b.new_block();
        let hop2 = b.new_block();
        let dead = b.new_block();
        let end = b.new_block();
        b.display(DisplayKind::Display, "start", &[]);
        b.jump(hop1);
        b.switch_to(hop1);
        b.jump(hop2);
        b.switch_to(hop2);
        b.jump(end);
        b.switch_to(dead);
        b.display(DisplayKind::Display, "dead", &[]);
        b.jump(end);
        b.switch_to(end);
        b.display(DisplayKind::Display, "end", &[]);
        b.ret(None);
    });
    let (s, o) = check(&d, "cfg_thread");
    assert!(s.blocks_removed + s.blocks_merged >= 3, "{s:?}");
    assert_eq!(o.defs[DefId::new(0)].bodies[BodyId::new(0)].blocks.len(), 1);
}

/// Regression from the fuzzer: a signed constant `lsb` with the top bit set is a negative index
/// (reads X), not a large positive one.
#[test]
fn extract_with_negative_signed_lsb() {
    let d = one_initial(&[("v", 16)], |b, vars, tys| {
        let v = b.read(Place::Var(vars[0]), tys[0]);
        let neg = b.sint(15, -1);
        let e = b.extract(v, neg, 4);
        show(b, e);
        let c = b.concat(&[e, v]);
        let t = b.trunc(c, 3);
        show(b, t);
        b.ret(None);
    });
    check(&d, "extract_negative_lsb");
}
