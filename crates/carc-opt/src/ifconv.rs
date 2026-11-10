// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! If-conversion (lane v8-bpperf3): a diamond or triangle of blocking stores becomes one `Mux`
//! and one store, so the generated code selects with a conditional move instead of a branch.
//!
//! # Why
//!
//! On BlackParrot and Vortex the generated simulator mispredicts 2.3 to 2.5 times as often as
//! Verilator's (89 M against 32 M, 181 M against 67 M branch misses), and over half of the
//! mispredicts are *indirect* branches: the jump tables LLVM builds from `case` chains (see
//! `docs/spikes/v8-bpperf3.md`). Turning those tables into compare chains only moves the misses
//! (the selector is data and genuinely unpredictable); a select has no branch to miss.
//!
//! # The rewrite
//!
//! For a block `B` ending in `br c, T, E` where `T` and `E` have `B` as only predecessor and
//!
//! * both jump to one block `J` (diamond), or one of them jumps to the other (triangle, the join is
//!   the arm that is jumped to), and
//! * every op of an arm is a read, a constant or a pure op of at most 128 bits (nothing that can
//!   report, trap, suspend, call out or loop), at most `CARC_IFCONV_MAX` (default 16) per arm, and
//!   the arm's blocking stores to a variable or a local come last, each place stored once, and
//! * the arms store to the same places, or a place stored by one arm only also has a store of its
//!   own in `B` (the `x = default; if (c) x = v;` shape) whose value is the one the other path
//!   keeps, with nothing in between that could have changed it,
//!
//! the pure ops of both arms move into `B`, and the stores become `x = c ? a : b`. When `J` has no
//! other predecessor it is merged into `B`, so a chain of `else if` arms folds from the inside out
//! in one run.
//!
//! # Exactness
//!
//! * `c` has a two-state type: an unknown condition would take the `x_is` side of the branch,
//!   where `Mux` would merge the arms bitwise.
//! * Moving reads above the stores is exact because an arm's stores come after all its reads, and
//!   the other arm's stores are not executed on the same path.
//! * The unit's reads and writes do not change: every moved read was already an op of the body,
//!   and a store is only added to a place the body already writes. (A store of an unchanged
//!   value on the other path is what the original `x = default` did; change detection compares
//!   values.)
//! * Non-blocking, forced, released and procedural-assign stores, calls, system tasks, `Agg` and
//!   class places keep their branches.
//!
//! Off by default (`Options::ifconv`, `CARC_IFCONV=1` turns it on): measured on VeeR-EL2 dhry it adds 0.7 %
//! instructions and moves no cycles. `CARC_IFCONV_LOG=1` prints the number of conversions per
//! body.

use crate::{Cx, Pass, Stats};
use carc_ir::*;
use std::collections::HashMap;

/// The pass.
pub struct IfConv;

fn max_ops() -> usize {
    std::env::var("CARC_IFCONV_MAX")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(16)
}

fn two_state(cx: &Cx, body: &Body, v: ValueId) -> bool {
    matches!(cx.types.bits_info(body.values[v].ty), Some(i) if !i.four_state)
}

/// A value of at most 128 bits (a scalar select), in any state.
fn narrow(cx: &Cx, body: &Body, v: ValueId) -> bool {
    matches!(cx.types.bits_info(body.values[v].ty), Some(i) if i.width <= 128)
}

fn place_ok(p: &Place) -> bool {
    match p {
        Place::Var(_) | Place::Local(_) => true,
        Place::Index(b, _) | Place::Slice(b, ..) | Place::Field(b, _) => place_ok(b),
        _ => false,
    }
}

fn root_of(p: &Place) -> Option<&Place> {
    match p {
        Place::Var(_) | Place::Local(_) => Some(p),
        Place::Index(b, _) | Place::Slice(b, ..) | Place::Field(b, _) => root_of(b),
        _ => None,
    }
}

/// What an arm moves.
struct Arm {
    /// The pure ops, in order.
    pure: Vec<ValueId>,
    /// The stores `(place, value)`, in order.
    stores: Vec<(Place, ValueId)>,
}

fn why(r: &str) {
    if std::env::var("CARC_IFCONV_LOG").is_ok_and(|v| v == "2") {
        eprintln!("ifconv-why: {r}");
    }
}

fn parse_arm(cx: &Cx, body: &Body, b: BlockId, limit: usize) -> Option<Arm> {
    let r = parse_arm_(cx, body, b, limit);
    if r.is_none() {
        why("arm");
    }
    r
}

fn parse_arm_(cx: &Cx, body: &Body, b: BlockId, limit: usize) -> Option<Arm> {
    let mut pure = Vec::new();
    let mut stores: Vec<(Place, ValueId)> = Vec::new();
    for &o in &body.blocks[b].ops {
        let vd = &body.values[o];
        match &vd.op {
            Op::Write {
                place,
                value,
                kind: WriteKind::Blocking,
            } => {
                if !place_ok(place) || stores.iter().any(|(p, _)| p == place) {
                    why("blocking store: place or repeat");
                    return None;
                }
                stores.push((place.clone(), *value));
            }
            Op::Read(p) => {
                if !place_ok(p) || !narrow(cx, body, o) {
                    return None;
                }
                // a read after a store of the same variable would see the store
                if let Some(r) = root_of(p)
                    && stores.iter().any(|(q, _)| root_of(q) == Some(r))
                {
                    why("read of a stored variable");
                    return None;
                }
                pure.push(o);
            }
            Op::Const(Const::Bits(_)) => pure.push(o),
            Op::Un(..)
            | Op::Concat(_)
            | Op::Replicate(..)
            | Op::Extract { .. }
            | Op::ZExt(_)
            | Op::SExt(_)
            | Op::Trunc(_)
            | Op::Cast(_)
            | Op::Mux(..) => {
                if !narrow(cx, body, o) {
                    return None;
                }
                pure.push(o);
            }
            Op::Bin(op, ..) => {
                if matches!(op, BinOp::Div | BinOp::Mod | BinOp::Pow) || !narrow(cx, body, o) {
                    return None;
                }
                pure.push(o);
            }
            Op::Write { kind, .. } => {
                why(&format!(
                    "store kind {}",
                    format!("{kind:?}")
                        .split(['(', ' ', '{'])
                        .next()
                        .unwrap_or("")
                ));
                return None;
            }
            other => {
                why(&format!(
                    "op {}",
                    format!("{other:?}")
                        .split(['(', ' ', '{'])
                        .next()
                        .unwrap_or("")
                ));
                return None;
            }
        }
        if pure.len() > limit {
            why("too many ops");
            return None;
        }
    }
    Some(Arm { pure, stores })
}

fn same_places(a: &Arm, b: &Arm) -> bool {
    a.stores.len() == b.stores.len()
        && a.stores
            .iter()
            .all(|(p, _)| b.stores.iter().any(|(q, _)| q == p))
}

impl IfConv {
    /// The value `place` holds on entry to the branch of `b`: the last blocking store to exactly
    /// `place` in `b`, with no store to the same variable and no effect after it.
    fn last_store(body: &Body, b: BlockId, place: &Place) -> Option<ValueId> {
        let root = root_of(place)?;
        for &o in body.blocks[b].ops.iter().rev() {
            match &body.values[o].op {
                Op::Write {
                    place: p,
                    value,
                    kind,
                } => {
                    if p == place {
                        return matches!(kind, WriteKind::Blocking).then_some(*value);
                    }
                    match root_of(p) {
                        Some(r) if r != root => {}
                        _ => return None,
                    }
                }
                op if op.has_effect() => return None,
                _ => {}
            }
        }
        None
    }

    /// The value `place` keeps on the path that does not store to it: the last store of `b` to
    /// it, else a read of it (only a place the body already reads, so the unit's read set does
    /// not change; a whole local always).
    fn keep_value(
        body: &mut Body,
        b: BlockId,
        place: &Place,
        pre: &mut Vec<ValueId>,
    ) -> Option<ValueId> {
        if let Some(v) = Self::last_store(body, b, place) {
            return Some(v);
        }
        let ty = match place {
            Place::Local(l) => body.locals[*l].ty,
            _ => body
                .blocks
                .iter()
                .flat_map(|bl| bl.ops.iter())
                .find(|o| matches!(&body.values[**o].op, Op::Read(q) if q == place))
                .map(|o| body.values[*o].ty)?,
        };
        let loc = body.blocks[b].term_loc;
        let id = body.values.push(ValueDef {
            ty,
            op: Op::Read(place.clone()),
            loc,
        });
        pre.push(id);
        Some(id)
    }

    /// Try to convert the branch of `b`. Returns the join block when it did.
    #[allow(clippy::too_many_arguments)]
    fn convert_(
        cx: &Cx,
        body: &mut Body,
        preds: &mut [Vec<BlockId>],
        b: BlockId,
        limit: usize,
    ) -> bool {
        let Terminator::Branch {
            cond, then_, else_, ..
        } = body.blocks[b].term.clone()
        else {
            return false;
        };
        let (t, e) = (then_, else_);
        if t == e || t == b || e == b || !two_state(cx, body, cond) {
            if !two_state(cx, body, cond) {
                why("cond not two-state");
            }
            return false;
        }
        let only_b = |x: BlockId, preds: &[Vec<BlockId>]| preds[x.index()] == [b];
        let jump_of = |x: BlockId, body: &Body| match body.blocks[x].term {
            Terminator::Jump(j) => Some(j),
            _ => None,
        };
        // (then arm, else arm, join)
        let (ta, ea, j): (Option<BlockId>, Option<BlockId>, BlockId) = if only_b(t, preds)
            && only_b(e, preds)
            && jump_of(t, body).is_some()
            && jump_of(t, body) == jump_of(e, body)
        {
            (Some(t), Some(e), jump_of(t, body).unwrap_or(t))
        } else if only_b(t, preds) && jump_of(t, body) == Some(e) {
            (Some(t), None, e)
        } else if only_b(e, preds) && jump_of(e, body) == Some(t) {
            (None, Some(e), t)
        } else {
            if std::env::var("CARC_IFCONV_LOG").is_ok_and(|v| v == "2") {
                let k = |x: BlockId| match &body.blocks[x].term {
                    Terminator::Jump(j) => format!("jump(same={})", Some(*j) == jump_of(t, body)),
                    Terminator::Branch { .. } => "branch".to_string(),
                    Terminator::Switch { .. } => "switch".to_string(),
                    o => format!("{o:?}").chars().take(10).collect(),
                };
                why(&format!(
                    "shape detail: then({} preds,{}) else({} preds,{}) jt_in_e={} je_in_t={}",
                    preds[t.index()].len(),
                    k(t),
                    preds[e.index()].len(),
                    k(e),
                    jump_of(t, body) == Some(e),
                    jump_of(e, body) == Some(t)
                ));
            }
            why("shape");
            return false;
        };
        if j == b || j == body.entry {
            return false;
        }
        let empty = Arm {
            pure: Vec::new(),
            stores: Vec::new(),
        };
        let at = match ta {
            Some(x) => match parse_arm(cx, body, x, limit) {
                Some(a) => a,
                None => return false,
            },
            None => Arm {
                pure: Vec::new(),
                stores: Vec::new(),
            },
        };
        let ae = match ea {
            Some(x) => match parse_arm(cx, body, x, limit) {
                Some(a) => a,
                None => return false,
            },
            None => empty,
        };
        if at.stores.is_empty() && ae.stores.is_empty() {
            return false;
        }
        // the merged stores: (place, value when c, value when !c)
        let mut pre: Vec<ValueId> = Vec::new();
        let mut merged: Vec<(Place, ValueId, ValueId)> = Vec::new();
        if same_places(&at, &ae) {
            for (p, a) in &at.stores {
                let Some((_, bv)) = ae.stores.iter().find(|(q, _)| q == p) else {
                    return false;
                };
                merged.push((p.clone(), *a, *bv));
            }
        } else {
            // a place stored by one arm only keeps the value `b` stored to it before the branch
            for (p, a) in &at.stores {
                match ae.stores.iter().find(|(q, _)| q == p) {
                    Some((_, bv)) => merged.push((p.clone(), *a, *bv)),
                    None => match Self::keep_value(body, b, p, &mut pre) {
                        Some(d) => merged.push((p.clone(), *a, d)),
                        None => {
                            why("no prior store");
                            return false;
                        }
                    },
                }
            }
            for (p, bv) in &ae.stores {
                if at.stores.iter().any(|(q, _)| q == p) {
                    continue;
                }
                match Self::keep_value(body, b, p, &mut pre) {
                    Some(d) => merged.push((p.clone(), d, *bv)),
                    None => {
                        why("no prior store");
                        return false;
                    }
                }
            }
        }
        // the types of a select agree, and no moved place address is defined inside an arm
        // (the pure ops move to `b`, so every address value dominates the stores)
        for (_, a, bv) in &merged {
            if body.values[*a].ty != body.values[*bv].ty {
                return false;
            }
        }
        // apply
        let loc = body.blocks[b].term_loc;
        let mut moved: Vec<ValueId> = pre;
        moved.extend(at.pure.iter().copied());
        moved.extend(ae.pure.iter().copied());
        let void = [ta, ea]
            .iter()
            .flatten()
            .flat_map(|x| body.blocks[*x].ops.iter())
            .find(|o| matches!(body.values[**o].op, Op::Write { .. }))
            .map(|o| body.values[*o].ty);
        let Some(void) = void else {
            return false;
        };
        for (p, a, bv) in merged {
            let ty = body.values[a].ty;
            let m = body.values.push(ValueDef {
                ty,
                op: Op::Mux(cond, a, bv),
                loc,
            });
            moved.push(m);
            let w = body.values.push(ValueDef {
                ty: void,
                op: Op::Write {
                    place: p,
                    value: m,
                    kind: WriteKind::Blocking,
                },
                loc,
            });
            moved.push(w);
        }
        body.blocks[b].ops.extend(moved);
        body.blocks[b].term = Terminator::Jump(j);
        for x in [ta, ea].into_iter().flatten() {
            body.blocks[x].ops.clear();
            body.blocks[x].term = Terminator::Unreachable;
            preds[x.index()].clear();
        }
        // predecessors of the join: the arms are gone, `b` is one
        let pj = &mut preds[j.index()];
        pj.retain(|p| Some(*p) != ta && Some(*p) != ea && *p != b);
        pj.push(b);
        Self::merge_join(body, preds, b, j);
        true
    }
}

impl IfConv {
    /// Try to convert the `switch` of `b` (constant two-state items) into a chain of selects.
    fn convert_switch_(
        cx: &Cx,
        body: &mut Body,
        preds: &mut [Vec<BlockId>],
        b: BlockId,
        limit: usize,
    ) -> bool {
        let Terminator::Switch {
            value,
            cases,
            default,
            check,
            mode,
        } = body.blocks[b].term.clone()
        else {
            why("sw1");
            return false;
        };
        // a `unique`/`priority` check stays as a switch whose arms are all the join (the report
        // on "no item matched" is rare and predictable); an overlap check that could fire stays
        // as it is
        if check.checks_overlap() && carc_ir::switch_may_overlap(body, &cases, mode) {
            why("sw-overlap");
            return false;
        }
        let residual = check.reports_no_match();
        if cases.iter().all(|(_, t)| *t == default) {
            return false;
        }
        if cases.len() > switch_max() {
            why(&format!("sw-len {}", cases.len().min(40) / 8 * 8));
            return false;
        }
        if !two_state(cx, body, value) || !narrow(cx, body, value) {
            why("sw3");
            return false;
        }
        let vty = body.values[value].ty;
        let Some(bit) = util_find_bit(cx) else {
            why("sw4");
            return false;
        };
        // the items: plain two-state constants of the selector's own type
        let mut item_vals: Vec<Vec<ValueId>> = Vec::new();
        for (label, _) in &cases {
            if label.items.is_empty() {
                why("sw5");
                return false;
            }
            let mut v = Vec::new();
            for it in &label.items {
                let CaseItem::Value(i) = it else {
                    why("sw6");
                    return false;
                };
                if body.values[*i].ty != vty
                    || !matches!(&body.values[*i].op, Op::Const(Const::Bits(c)) if !c.has_unknown())
                {
                    why("sw7");
                    return false;
                }
                v.push(*i);
            }
            item_vals.push(v);
        }
        // the arms: every target has `b` as its only predecessor and jumps to the join `j`; a
        // target that is the join itself has no arm
        let jump_of = |x: BlockId, body: &Body| match body.blocks[x].term {
            Terminator::Jump(j) => Some(j),
            _ => None,
        };
        let mut targets: Vec<BlockId> = cases.iter().map(|c| c.1).collect();
        targets.push(default);
        let mut j: Option<BlockId> = None;
        for &x in &targets {
            if x == b || preds[x.index()] != [b] {
                continue;
            }
            match (jump_of(x, body), j) {
                (Some(n), None) => j = Some(n),
                (Some(n), Some(o)) if n == o => {}
                _ => return false,
            }
        }
        let Some(j) = j else {
            why("sw8");
            return false;
        };
        if j == b || j == body.entry {
            why("sw9");
            return false;
        }
        // a target that is not an arm must be the join
        let is_arm = |x: BlockId, preds: &[Vec<BlockId>]| x != b && preds[x.index()] == [b];
        for &x in &targets {
            if !is_arm(x, preds) && x != j {
                why("sw10");
                return false;
            }
        }
        let mut arms: HashMap<BlockId, Arm> = HashMap::new();
        for &x in &targets {
            if is_arm(x, preds) && !arms.contains_key(&x) {
                match parse_arm(cx, body, x, limit) {
                    Some(a) => {
                        arms.insert(x, a);
                    }
                    None => return false,
                }
            }
        }
        let empty = Arm {
            pure: Vec::new(),
            stores: Vec::new(),
        };
        let arm_of = |x: BlockId| arms.get(&x).unwrap_or(&empty);
        // the places stored anywhere, in first-seen order
        let mut places: Vec<Place> = Vec::new();
        for &x in &targets {
            for (p, _) in &arm_of(x).stores {
                if !places.contains(p) {
                    places.push(p.clone());
                }
            }
        }
        if places.is_empty() {
            why("sw11");
            return false;
        }
        // per place: the value on each case, then the default
        let mut pre: Vec<ValueId> = Vec::new();
        let mut chains: Vec<(Place, Vec<ValueId>, ValueId)> = Vec::new();
        for p in &places {
            let keep = Self::keep_value(body, b, p, &mut pre);
            let pick = |x: BlockId| -> Option<ValueId> {
                match arm_of(x).stores.iter().find(|(q, _)| q == p) {
                    Some((_, v)) => Some(*v),
                    None => keep,
                }
            };
            let mut vals = Vec::new();
            for (_, t) in &cases {
                match pick(*t) {
                    Some(v) => vals.push(v),
                    None => return false,
                }
            }
            let Some(d) = pick(default) else {
                why("sw12");
                return false;
            };
            if vals.iter().any(|v| body.values[*v].ty != body.values[d].ty) {
                why("sw13");
                return false;
            }
            chains.push((p.clone(), vals, d));
        }
        let void = targets
            .iter()
            .flat_map(|x| body.blocks[*x].ops.iter())
            .find(|o| matches!(body.values[**o].op, Op::Write { .. }))
            .map(|o| body.values[*o].ty);
        let Some(void) = void else {
            why("sw14");
            return false;
        };
        // apply
        let loc = body.blocks[b].term_loc;
        let mut moved: Vec<ValueId> = pre;
        let mut seen_arm: Vec<BlockId> = Vec::new();
        for &x in &targets {
            if let Some(a) = arms.get(&x)
                && !seen_arm.contains(&x)
            {
                seen_arm.push(x);
                moved.extend(a.pure.iter().copied());
            }
        }
        // one condition per label
        let mut conds: Vec<ValueId> = Vec::new();
        for items in &item_vals {
            let mut acc: Option<ValueId> = None;
            for &i in items {
                let e = body.values.push(ValueDef {
                    ty: bit,
                    op: Op::Bin(BinOp::Eq, value, i),
                    loc,
                });
                moved.push(e);
                acc = Some(match acc {
                    None => e,
                    Some(a) => {
                        let o = body.values.push(ValueDef {
                            ty: bit,
                            op: Op::Bin(BinOp::Or, a, e),
                            loc,
                        });
                        moved.push(o);
                        o
                    }
                });
            }
            conds.push(acc.expect("a label has an item"));
        }
        for (p, vals, d) in chains {
            let ty = body.values[d].ty;
            let mut cur = d;
            for (c, v) in conds.iter().zip(vals.iter()).rev() {
                let m = body.values.push(ValueDef {
                    ty,
                    op: Op::Mux(*c, *v, cur),
                    loc,
                });
                moved.push(m);
                cur = m;
            }
            let w = body.values.push(ValueDef {
                ty: void,
                op: Op::Write {
                    place: p,
                    value: cur,
                    kind: WriteKind::Blocking,
                },
                loc,
            });
            moved.push(w);
        }
        body.blocks[b].ops.extend(moved);
        if residual {
            body.blocks[b].term = Terminator::Switch {
                value,
                cases: cases.iter().map(|(l, _)| (l.clone(), j)).collect(),
                default: j,
                mode,
                check,
            };
        } else {
            body.blocks[b].term = Terminator::Jump(j);
        }
        for &x in &seen_arm {
            body.blocks[x].ops.clear();
            body.blocks[x].term = Terminator::Unreachable;
            preds[x.index()].clear();
        }
        let pj = &mut preds[j.index()];
        pj.retain(|p| !seen_arm.contains(p) && *p != b);
        pj.push(b);
        if !residual {
            Self::merge_join(body, preds, b, j);
        }
        true
    }

    fn convert(
        cx: &Cx,
        body: &mut Body,
        preds: &mut [Vec<BlockId>],
        b: BlockId,
        limit: usize,
    ) -> bool {
        let mark = body.values.len();
        let r = Self::convert_(cx, body, preds, b, limit);
        if !r {
            body.values.truncate(mark);
        }
        r
    }

    fn convert_switch(
        cx: &Cx,
        body: &mut Body,
        preds: &mut [Vec<BlockId>],
        b: BlockId,
        limit: usize,
    ) -> bool {
        let mark = body.values.len();
        let r = Self::convert_switch_(cx, body, preds, b, limit);
        if !r {
            body.values.truncate(mark);
        }
        r
    }

    fn merge_join(body: &mut Body, preds: &mut [Vec<BlockId>], b: BlockId, j: BlockId) {
        if preds[j.index()] == [b] {
            let ops = std::mem::take(&mut body.blocks[j].ops);
            let term = std::mem::replace(&mut body.blocks[j].term, Terminator::Unreachable);
            let tl = body.blocks[j].term_loc;
            body.blocks[b].ops.extend(ops);
            body.blocks[b].term = term;
            body.blocks[b].term_loc = tl;
            preds[j.index()].clear();
            let mut succ = Vec::new();
            body.blocks[b]
                .term
                .for_each_successor(&mut |s| succ.push(s));
            for s in succ {
                for p in preds[s.index()].iter_mut() {
                    if *p == j {
                        *p = b;
                    }
                }
            }
        }
    }
}

fn switch_max() -> usize {
    std::env::var("CARC_IFCONV_SWITCH_MAX")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(16)
}

fn util_find_bit(cx: &Cx) -> Option<TypeId> {
    crate::util::find_bits(cx.types, 1, false, false)
}

impl Pass for IfConv {
    fn name(&self) -> &'static str {
        "ifconv"
    }

    fn run(&self, body: &mut Body, cx: &Cx, stats: &mut Stats) -> bool {
        if crate::cfg::has_fork(body) || body.blocks.len() < 3 {
            return false;
        }
        let limit = max_ops();
        let cfg = crate::cfg::Cfg::new(body);
        let mut preds = cfg.preds.clone();
        let mut changed = false;
        let mut n = 0u64;
        // post-order: the innermost diamonds first
        for &b in cfg.rpo.iter().rev() {
            while !matches!(body.blocks[b].term, Terminator::Unreachable)
                && (Self::convert(cx, body, &mut preds, b, limit)
                    || Self::convert_switch(cx, body, &mut preds, b, limit))
            {
                changed = true;
                n += 1;
            }
        }
        if changed {
            stats.if_converted += n;
            if std::env::var_os("CARC_IFCONV_LOG").is_some() {
                eprintln!("ifconv: {n} conversions");
            }
            crate::simplify_cfg::remove_unreachable(body);
        }
        changed
    }
}
