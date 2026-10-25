// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Small helpers shared by the passes: use rewriting, compaction, place walking.

use carc_ir::*;

/// Resolve a replacement chain.
pub fn resolve(repl: &[Option<ValueId>], mut v: ValueId) -> ValueId {
    while let Some(Some(n)) = repl.get(v.index()) {
        if *n == v {
            break;
        }
        v = *n;
    }
    v
}

/// Rewrite every operand (ops placed in blocks, and terminators) through `repl`.
pub fn replace_uses(body: &mut Body, repl: &[Option<ValueId>]) {
    if repl.iter().all(Option::is_none) {
        return;
    }
    let Body { blocks, values, .. } = body;
    for b in blocks.iter_mut() {
        for &v in &b.ops {
            values[v]
                .op
                .operands_mut(&mut |o| *o = resolve(repl, *o));
        }
        b.term.operands_mut(&mut |o| *o = resolve(repl, *o));
    }
}

/// Visit every place an op reads or writes through.
pub fn op_places<'a>(op: &'a Op, f: &mut impl FnMut(&'a Place)) {
    match op {
        Op::Read(p) | Op::Trigger(p) | Op::NbTrigger(p) | Op::Triggered(p) => f(p),
        Op::Write { place, .. } => f(place),
        Op::Agg { target, .. } => f(target),
        Op::Call { args, .. } | Op::SysCall(_, args) => {
            for a in args {
                if let Arg::Place(p) = a {
                    f(p)
                }
            }
        }
        _ => {}
    }
}

/// Every local that appears anywhere in `p` (as a root, also under `Concat`).
pub fn place_locals(p: &Place, f: &mut impl FnMut(LocalId)) {
    match p {
        Place::Local(l) => f(*l),
        Place::Index(b, _) | Place::Slice(b, ..) | Place::Field(b, _) => place_locals(b, f),
        Place::Concat(ps) => ps.iter().for_each(|p| place_locals(p, f)),
        _ => {}
    }
}

/// The root variable of a place, if it has exactly one (`None` for `Concat`).
pub fn place_root(p: &Place) -> Option<&Place> {
    p.root()
}

/// Every `Var` of this definition mentioned anywhere in `p`.
pub fn place_vars(p: &Place, f: &mut impl FnMut(VarId)) {
    match p {
        Place::Var(v) => f(*v),
        Place::Index(b, _) | Place::Slice(b, ..) | Place::Field(b, _) => place_vars(b, f),
        Place::Concat(ps) => ps.iter().for_each(|p| place_vars(p, f)),
        _ => {}
    }
}

/// Places watched by a terminator.
pub fn term_places(t: &Terminator, f: &mut impl FnMut(&Place)) {
    if let Terminator::Wait { event, .. } = t {
        for term in &event.terms {
            f(&term.place);
        }
    }
}

/// Bits info of a type, if it is a `Bits` type.
pub fn info(types: &TypeTable, ty: TypeId) -> Option<BitsInfo> {
    types.bits_info(ty)
}

/// Look up an existing plain `Bits` type.
pub fn find_bits(types: &TypeTable, width: u32, signed: bool, four_state: bool) -> Option<TypeId> {
    types.find(&Type::Bits {
        width,
        signed,
        four_state,
        view: None,
    })
}

/// Drop values that are not placed in any block, and renumber the rest preserving order.
pub fn compact_values(body: &mut Body) {
    let n = body.values.len();
    let mut keep = vec![false; n];
    for b in body.blocks.iter() {
        for &v in &b.ops {
            keep[v.index()] = true;
        }
    }
    if keep.iter().all(|k| *k) {
        return;
    }
    let mut map = vec![u32::MAX; n];
    let mut next = 0u32;
    for (i, k) in keep.iter().enumerate() {
        if *k {
            map[i] = next;
            next += 1;
        }
    }
    let mut new: IndexVec<ValueId, ValueDef> = IndexVec::new();
    for (i, vd) in body.values.as_mut_slice().iter_mut().enumerate() {
        if keep[i] {
            let dummy = ValueDef {
                ty: vd.ty,
                op: Op::Const(Const::Null),
                loc: vd.loc,
            };
            new.push(std::mem::replace(vd, dummy));
        }
    }
    body.values = new;
    let remap = |v: &mut ValueId| {
        let m = map[v.index()];
        debug_assert!(m != u32::MAX, "operand {v} refers to a dropped value");
        *v = ValueId::new(m as usize);
    };
    for vd in body.values.iter_mut() {
        vd.op.operands_mut(&mut |o| remap(o));
    }
    for b in body.blocks.iter_mut() {
        for v in b.ops.iter_mut() {
            remap(v);
        }
        b.term.operands_mut(&mut |o| remap(o));
    }
}

/// True if `op` is a pure value computation: no effect, no state read.
pub fn is_pure(op: &Op) -> bool {
    !op.has_effect() && !matches!(op, Op::Read(_) | Op::Triggered(_))
}
