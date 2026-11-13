// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `carc_opt::gate`: wire substitution on hand-built single-instance designs.
mod common;
use carc_ir::*;
use carc_opt::gate::{GateInput, run};
use common::*;

/// `a -> w1 = a -> w2 = ~w1 -> o = w2 + 1`, three continuous assigns.
fn chain() -> Design {
    module(|d, def| {
        let ty = d.types.bits(8, false, true);
        let a = def.vars.push(var("a", ty));
        let w1 = def.vars.push(var("w1", ty));
        let w2 = def.vars.push(var("w2", ty));
        let o = def.vars.push(var("o", ty));
        let mut add = |d: &mut Design, f: &dyn Fn(&mut BodyBuilder) -> (Place, ValueId)| {
            let mut b = BodyBuilder::new(&mut d.types);
            let (pl, v) = f(&mut b);
            b.assign(pl, v);
            b.ret(None);
            let body = def.bodies.push(b.finish());
            def.procs.push(Process {
                kind: ProcKind::ContAssign,
                sens: Sensitivity::Implicit,
                body,
                loc: SrcLoc::NONE,
            });
        };
        add(d, &|b| (Place::Var(w1), b.read(Place::Var(a), ty)));
        add(d, &|b| {
            let r = b.read(Place::Var(w1), ty);
            (Place::Var(w2), b.un(UnOp::Not, r))
        });
        add(d, &|b| {
            let r = b.read(Place::Var(w2), ty);
            let one = b.uint(8, 1);
            (Place::Var(o), b.bin(BinOp::Add, r, one))
        });
    })
}

fn input<'a>(
    reader_ok: &'a [bool],
    writes: &'a [Vec<VarId>],
    observed: &'a [bool],
    rank: &'a [u32],
) -> GateInput<'a> {
    GateInput {
        def: DefId::new(0),
        reader_ok,
        driver_ok: reader_ok,
        rank,
        writes,
        conflict: Box::leak(Box::new(move |r: usize, p: usize| {
            // what process `p` reads: p0 reads a (v0), p1 reads w1 (v1), p2 reads w2 (v2)
            writes[r].contains(&VarId::new(p))
        })),
        observed,
        max_dup: 4,
        max_single: 200,
        whole_only: false,
        sel_arith: false,
        cap_single: false,
        keep_cap: 0,
        keep_budget: usize::MAX,
        census_only: false,
    }
}

fn writes() -> Vec<Vec<VarId>> {
    vec![
        vec![VarId::new(1)],
        vec![VarId::new(2)],
        vec![VarId::new(3)],
    ]
}

#[test]
fn chain_collapses_into_its_last_reader() {
    let mut d = chain();
    let w = writes();
    let ok = [true; 3];
    let obs = [true, false, false, true];
    let r = run(&mut d, &input(&ok, &w, &obs, &[0, 1, 2]));
    verify(&d).expect("verifies");
    assert_eq!(r.stats.substituted, 2, "{:?}", r.stats);
    assert_eq!(r.proc_map, vec![2]);
    assert_eq!(d.defs[DefId::new(0)].procs.len(), 1);
    // the survivor reads `a` and no wire
    let body = &d.defs[DefId::new(0)].bodies[d.defs[DefId::new(0)].procs[ProcId::new(0)].body];
    let mut reads = vec![];
    for blk in body.blocks.iter() {
        for &v in &blk.ops {
            if let Op::Read(Place::Var(x)) = &body.values[v].op {
                reads.push(x.index());
            }
        }
    }
    assert_eq!(reads, vec![0], "reads only a");
}

#[test]
fn observed_wire_and_dynamic_reader_keep_their_driver() {
    // w2 observed: only w1 goes
    let mut d = chain();
    let w = writes();
    let ok = [true; 3];
    let r = run(
        &mut d,
        &input(&ok, &w, &[true, false, true, true], &[0, 1, 2]),
    );
    verify(&d).expect("verifies");
    assert_eq!(r.stats.substituted, 1);
    assert_eq!(r.proc_map, vec![1, 2]);
    // the reader of w1 (process 1) is dynamic: nothing can be substituted into it, and w2 (read
    // by a static unit) still goes
    let mut d = chain();
    let r = run(
        &mut d,
        &input(
            &[true, true, false],
            &w,
            &[true, false, false, true],
            &[0, 1, 2],
        ),
    );
    verify(&d).expect("verifies");
    assert_eq!(
        r.proc_map,
        vec![1, 2],
        "w2 stays (dynamic reader), w1 folded into its driver"
    );
}

#[test]
fn reader_that_writes_an_input_of_the_expression_keeps_it() {
    let mut d = chain();
    // the last process also writes `a`, an input of w1's expression
    let mut w = writes();
    w[2].push(VarId::new(0));
    let ok = [true; 3];
    let r = run(
        &mut d,
        &input(&ok, &w, &[true, false, false, true], &[0, 1, 2]),
    );
    verify(&d).expect("verifies");
    assert_eq!(
        r.proc_map,
        vec![0, 2],
        "w1 kept for the writer of its input; w2 folded"
    );
}

#[test]
fn units_writing_only_unread_variables_are_dead() {
    // two continuous assigns drive `z` (not a single-driver wire) and nothing reads it
    let mut d = module(|d, def| {
        let ty = d.types.bits(8, false, true);
        let a = def.vars.push(var("a", ty));
        let z = def.vars.push(var("z", ty));
        for k in 0..2u64 {
            let mut b = BodyBuilder::new(&mut d.types);
            let r = b.read(Place::Var(a), ty);
            let c = b.uint(8, k);
            let v = b.bin(BinOp::Add, r, c);
            b.assign(Place::Var(z), v);
            b.ret(None);
            let body = def.bodies.push(b.finish());
            def.procs.push(Process {
                kind: ProcKind::ContAssign,
                sens: Sensitivity::Implicit,
                body,
                loc: SrcLoc::NONE,
            });
        }
    });
    let w = vec![vec![VarId::new(1)], vec![VarId::new(1)]];
    let ok = [true; 2];
    let r = run(&mut d, &input(&ok, &w, &[true, false], &[0, 1]));
    verify(&d).expect("verifies");
    assert_eq!(r.stats.dead_units, 2, "{:?}", r.stats);
    assert!(r.proc_map.is_empty());
}
