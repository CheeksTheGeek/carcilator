// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Cluster fusion: the comb units of one cluster emitted as straight-line code over locals.
//!
//! A unit is a separate function over the state struct, so a value one unit computes for the next
//! one in the same cluster is stored into the struct, reloaded by the reader, and (for a value
//! that leaves the cluster) snapshotted, compared and marked. LLVM inlines the small units into
//! the cluster function but cannot drop a store into the struct. Here the text of a unit body is
//! placed into the cluster function and the variables that never leave the cluster become Rust
//! locals: no store, no reload through memory, no snapshot, no compare, no mark.
//!
//! Exactness (the rule of `/mnt/bulk/carc-scratch-ia/aggressive-skipping.md`, trick 1): a value
//! nobody but the cluster's own units can observe need not exist outside the cluster function.
//! A variable is a local only when all of these hold (checked in `stat.rs`):
//! * one static unit writes it, a unit of this cluster, and defines it on every path before
//!   anything reads it (`defined_vars`: a "latch" write that keeps the old value is not a local);
//! * every static reader is a unit of this cluster that runs after the writer;
//! * no clocked unit, trigger, event-driven process, port, `$display` argument of such a process,
//!   initialiser, watched input or output notification reads or writes it;
//! * the model is not traced and has no VPI (those read every variable's storage).
//!
//! Verilator code read for this: none (`V3Gate` substitutes wires design-wide; fusing inside a
//! cluster keeps the value-change cutoff at the cluster boundary, which design-wide substitution
//! loses).

use carc_ir::{Body, Idx, Op, Place, Terminator, WriteKind};
use std::collections::{BTreeSet, HashMap};

/// True when cluster fusion is off for this generation (`CARC_NO_FUSE=1`).
pub(crate) fn disabled() -> bool {
    std::env::var_os("CARC_NO_FUSE").is_some()
}

/// `CARC_FUSE_ORDER`: 0 (default) keeps the schedule's step order, 2 is the cone order (measured
/// +4 % instructions on E902: the better locality does not pay for the longer dependence chains).
pub(crate) fn order_mode() -> u32 {
    std::env::var("CARC_FUSE_ORDER")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0)
}

/// A topological order of the steps that keeps the relative order of every two steps that share
/// a variable (one writes what the other reads or writes, in the original order: RAW, WAR, WAW),
/// and places the producers of a step (depth first over the dependences) right before it, so a
/// wire read by one step tends to be written next to it. `rw[i]` = (variables read, written) of
/// step `i`, in the original order; the result lists the step indices.
pub(crate) fn cone_order(rw: &[(Vec<usize>, Vec<usize>)], nvars: usize) -> Vec<usize> {
    let n = rw.len();
    let preds = step_preds(rw, nvars);
    let mut seen = vec![false; n];
    let mut out = Vec::with_capacity(n);
    let roots: Vec<usize> = if order_mode() == 2 {
        (0..n).rev().collect()
    } else {
        (0..n).collect()
    };
    for r in roots {
        if seen[r] {
            continue;
        }
        // iterative post-order over the predecessors
        let mut stack: Vec<(usize, usize)> = vec![(r, 0)];
        seen[r] = true;
        while let Some((x, k)) = stack.pop() {
            if k < preds[x].len() {
                stack.push((x, k + 1));
                let p = preds[x][k];
                if !seen[p] {
                    seen[p] = true;
                    stack.push((p, 0));
                }
            } else {
                out.push(x);
            }
        }
    }
    out
}

/// The steps a step must run after (RAW, WAR and WAW against the earlier steps of `rw`).
fn step_preds(rw: &[(Vec<usize>, Vec<usize>)], nvars: usize) -> Vec<Vec<usize>> {
    let n = rw.len();
    let mut preds: Vec<Vec<usize>> = vec![Vec::new(); n];
    // per variable: the last writer and the readers since it
    let mut last_w: Vec<Option<usize>> = vec![None; nvars];
    let mut readers: Vec<Vec<usize>> = vec![Vec::new(); nvars];
    for (i, (r, w)) in rw.iter().enumerate() {
        for &v in r {
            if let Some(a) = last_w[v] {
                preds[i].push(a);
            }
        }
        for &v in w {
            if let Some(a) = last_w[v] {
                preds[i].push(a);
            }
            preds[i].extend(readers[v].iter().copied());
        }
        for &v in r {
            readers[v].push(i);
        }
        for &v in w {
            last_w[v] = Some(i);
            readers[v].clear();
        }
        preds[i].retain(|a| *a != i);
        preds[i].sort_unstable();
        preds[i].dedup();
    }
    preds
}

/// `CARC_PGO=<file>`: a profile of the comb steps, one `u<def>_<unit> <wakes>` line per step (the
/// first unit names it; the wake count is how often the step's cluster ran in a profiling build
/// with `CARC_CLUSTER=1 CARC_PROF_CL=<map>`, joined by `tools/pgo_profile.py`).
pub(crate) fn pgo_profile() -> Option<HashMap<(usize, usize), u64>> {
    let path = std::env::var_os("CARC_PGO")?;
    let text = std::fs::read_to_string(&path).ok()?;
    let mut m = HashMap::new();
    for l in text.lines() {
        let mut it = l.split_whitespace();
        let (Some(k), Some(n)) = (it.next(), it.next()) else {
            continue;
        };
        let Some((d, u)) = k.strip_prefix('u').and_then(|k| k.split_once('_')) else {
            continue;
        };
        if let (Ok(d), Ok(u), Ok(n)) = (d.parse(), u.parse(), n.parse()) {
            m.insert((d, u), n);
        }
    }
    Some(m)
}

/// Activity class of a step from its wake count: 0 never woken, then one class per power of two.
pub(crate) fn activity_class(wakes: u64) -> u32 {
    if wakes == 0 { 0 } else { 1 + wakes.ilog2() }
}

/// Another topological order of the steps (same dependences as [`cone_order`]) that fills each
/// cluster of `cs` consecutive steps with steps of one activity class (`class[i]`): a cluster
/// runs whenever any of its steps has something new to read, and runs them all, so a rarely
/// woken step next to a hot one costs a run per wake of the hot one. Greedy list scheduling: a
/// cluster is started by the ready step that comes first in the original order and filled with
/// the ready steps of its class, the nearest class when none is ready, steps of one class
/// in the original order.
pub(crate) fn activity_order(
    rw: &[(Vec<usize>, Vec<usize>)],
    nvars: usize,
    class: &[u32],
    cs: usize,
) -> Vec<usize> {
    use std::collections::BTreeSet;
    let n = rw.len();
    let preds = step_preds(rw, nvars);
    let mut succs: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut missing: Vec<usize> = preds.iter().map(Vec::len).collect();
    for (i, ps) in preds.iter().enumerate() {
        for &p in ps {
            succs[p].push(i);
        }
    }
    // ready steps per class, ordered by original index
    let mut ready: std::collections::BTreeMap<u32, BTreeSet<usize>> = Default::default();
    let mut first_ready: BTreeSet<usize> = BTreeSet::new();
    for (i, m) in missing.iter().enumerate() {
        if *m == 0 {
            ready.entry(class[i]).or_default().insert(i);
            first_ready.insert(i);
        }
    }
    let mut out = Vec::with_capacity(n);
    while out.len() < n {
        let Some(&head) = first_ready.iter().next() else {
            break;
        };
        let want = class[head];
        for _ in 0..cs {
            if first_ready.is_empty() {
                break;
            }
            // the nearest class with a ready step
            let cls = ready
                .iter()
                .filter(|(_, s)| !s.is_empty())
                .min_by_key(|(c, _)| (c.abs_diff(want), **c))
                .map(|(c, _)| *c)
                .expect("a ready step");
            let i = *ready[&cls].iter().next().expect("non-empty");
            ready.get_mut(&cls).map(|s| s.remove(&i));
            first_ready.remove(&i);
            out.push(i);
            for &s in &succs[i] {
                missing[s] -= 1;
                if missing[s] == 0 {
                    ready.entry(class[s]).or_default().insert(s);
                    first_ready.insert(s);
                }
            }
        }
    }
    out
}

thread_local! {
    /// The model's variables are observed by something that reads their storage (a trace, VPI).
    static OBSERVED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Set by the design emitter: the model is traced or has VPI, so no variable may be a local.
pub(crate) fn set_observed(on: bool) {
    OBSERVED.with(|c| c.set(on));
}

pub(crate) fn observed() -> bool {
    OBSERVED.with(|c| c.get())
}

/// Variables of the Definition the body assigns as a whole on every path, before anything reads
/// them (or writes part of them): the body defines their value from its inputs alone, so nothing
/// of the previous value survives. Empty for a body with anything the analysis does not model
/// (calls, system tasks, non-blocking or forced writes, places outside the Definition, loops).
pub(crate) fn defined_vars(body: &Body) -> BTreeSet<usize> {
    let none = BTreeSet::new();
    if body.may_suspend() {
        return none;
    }
    // reachable blocks, in discovery order; only the plain CFG terminators are understood
    let mut reach: Vec<carc_ir::BlockId> = Vec::new();
    let mut seen: BTreeSet<usize> = BTreeSet::new();
    let mut work = vec![body.entry];
    while let Some(b) = work.pop() {
        if !seen.insert(b.index()) {
            continue;
        }
        reach.push(b);
        match &body.blocks[b].term {
            Terminator::Jump(_)
            | Terminator::Branch { .. }
            | Terminator::Switch { .. }
            | Terminator::Return(None) => work.extend(body.blocks[b].term.successors()),
            _ => return none,
        }
    }
    // the ops: reads and writes of the Definition's variables, and pure value operations
    for b in &reach {
        for &v in &body.blocks[*b].ops {
            match &body.values[v].op {
                Op::Read(p) | Op::Write { place: p, .. } => match p.root() {
                    Some(Place::Var(_)) | Some(Place::Local(_)) => {}
                    _ => return none,
                },
                Op::Const(_)
                | Op::Un(..)
                | Op::Bin(..)
                | Op::Inside(..)
                | Op::Concat(_)
                | Op::Replicate(..)
                | Op::Extract { .. }
                | Op::ZExt(_)
                | Op::SExt(_)
                | Op::Trunc(_)
                | Op::Cast(_)
                | Op::Mux(..) => {}
                _ => return none,
            }
        }
    }
    // writes of whole variables per block, in order
    let whole_write = |v: carc_ir::ValueId| -> Option<usize> {
        match &body.values[v].op {
            Op::Write {
                place: Place::Var(x),
                kind: WriteKind::Blocking,
                ..
            } => Some(x.index()),
            _ => None,
        }
    };
    // forward must-analysis: the variables defined on every path into each block (`None` = all)
    let mut inn: HashMap<usize, Option<BTreeSet<usize>>> = HashMap::new();
    let mut out: HashMap<usize, Option<BTreeSet<usize>>> = HashMap::new();
    for b in &reach {
        inn.insert(b.index(), None);
        out.insert(b.index(), None);
    }
    inn.insert(body.entry.index(), Some(BTreeSet::new()));
    let mut preds: HashMap<usize, Vec<usize>> = HashMap::new();
    for b in &reach {
        for s in body.blocks[*b].term.successors() {
            preds.entry(s.index()).or_default().push(b.index());
        }
    }
    let mut changed = true;
    let mut rounds = 0;
    while changed {
        changed = false;
        rounds += 1;
        if rounds > 10_000 {
            return none;
        }
        for b in &reach {
            let bi = b.index();
            if bi != body.entry.index() {
                // intersection of the predecessors' outs (`None` is the identity)
                let mut acc: Option<BTreeSet<usize>> = None;
                for p in preds.get(&bi).into_iter().flatten() {
                    if let Some(o) = &out[p] {
                        acc = Some(match acc {
                            None => o.clone(),
                            Some(a) => a.intersection(o).copied().collect(),
                        });
                    }
                }
                if acc != inn[&bi] {
                    inn.insert(bi, acc);
                    changed = true;
                }
            }
            let Some(mut cur) = inn[&bi].clone() else {
                continue;
            };
            for &v in &body.blocks[*b].ops {
                if let Some(x) = whole_write(v) {
                    cur.insert(x);
                }
            }
            if out[&bi].as_ref() != Some(&cur) {
                out.insert(bi, Some(cur));
                changed = true;
            }
        }
    }
    // a read, or a partial or other kind of write, of a variable not yet defined there
    let mut bad: BTreeSet<usize> = BTreeSet::new();
    let mut exit: Option<BTreeSet<usize>> = None;
    for b in &reach {
        let Some(mut cur) = inn[&b.index()].clone() else {
            continue;
        };
        for &v in &body.blocks[*b].ops {
            match &body.values[v].op {
                Op::Read(p) => {
                    if let Some(Place::Var(x)) = p.root()
                        && !cur.contains(&x.index())
                    {
                        bad.insert(x.index());
                    }
                }
                Op::Write { place, .. } => {
                    if let Some(x) = whole_write(v) {
                        cur.insert(x);
                    } else if let Some(Place::Var(x)) = place.root()
                        && !cur.contains(&x.index())
                    {
                        // part of the variable, or a non-blocking/forced store: not a definition
                        bad.insert(x.index());
                    }
                }
                _ => {}
            }
        }
        if matches!(body.blocks[*b].term, Terminator::Return(_)) {
            exit = Some(match exit {
                None => cur,
                Some(e) => e.intersection(&cur).copied().collect(),
            });
        }
    }
    let mut res = exit.unwrap_or_default();
    for x in &bad {
        res.remove(x);
    }
    res
}

/// A unit body ready to be placed into a cluster function.
pub(crate) struct UnitBody {
    /// The text between the function's braces.
    pub text: String,
    /// The variables it names as `s.v<N>`.
    pub vars: BTreeSet<usize>,
}

fn is_ident(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

/// The `s.v<N>` accesses of `text`, and `None` when `s` is used any other way (passed to a
/// function, another field): the unit then reaches state this scan cannot see.
pub(crate) fn state_vars(text: &str) -> Option<BTreeSet<usize>> {
    let b = text.as_bytes();
    let mut vars = BTreeSet::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b's' && (i == 0 || !(is_ident(b[i - 1]) || b[i - 1] == b'.')) {
            // a whole identifier `s`?
            if i + 1 < b.len() && is_ident(b[i + 1]) {
                // another identifier (`sum`)
                while i < b.len() && is_ident(b[i]) {
                    i += 1;
                }
                continue;
            }
            if b.get(i + 1) == Some(&b'.') && b.get(i + 2) == Some(&b'v') {
                let d = b[i + 3..].iter().take_while(|c| c.is_ascii_digit()).count();
                let end = i + 3 + d;
                if d > 0 && (end >= b.len() || !is_ident(b[end])) {
                    vars.insert(text[i + 3..end].parse::<usize>().ok()?);
                    i = end;
                    continue;
                }
            }
            return None;
        }
        if is_ident(b[i]) {
            // skip the rest of an identifier that does not start at `s`
            while i < b.len() && is_ident(b[i]) {
                i += 1;
            }
            continue;
        }
        i += 1;
    }
    Some(vars)
}

/// The body of the unit function `name` over `s: &mut D<def>` as text between the braces, or
/// `None` when the function is not a plain single-function unit (a wrapper, a context argument,
/// extra items, a value return) or uses the state in a way `state_vars` cannot follow.
pub(crate) fn unit_body(text: &str, name: &str, def: usize) -> Option<UnitBody> {
    let head = format!("pub fn {name}(s: &mut D{def}) {{\n");
    let at = text.find(&head)?;
    if text.matches("fn ").count() != 1 || !text.ends_with("}\n\n") {
        return None;
    }
    let body = &text[at + head.len()..text.len() - "}\n\n".len()];
    if body.matches("return").count() != body.matches("return;").count() {
        return None;
    }
    let vars = state_vars(body)?;
    Some(UnitBody {
        text: body.to_string(),
        vars,
    })
}

/// `text` with every `s.v<N>` of `locals` replaced by its local, `return;` by `break '<label>;`.
pub(crate) fn rewrite(text: &str, locals: &HashMap<usize, String>, label: &str) -> String {
    let t = text.replace("return;", &format!("break '{label};"));
    if locals.is_empty() {
        return t;
    }
    let b = t.as_bytes();
    let mut out = String::with_capacity(t.len());
    let mut last = 0;
    let mut i = 0;
    while i + 3 < b.len() {
        if b[i] == b's'
            && b[i + 1] == b'.'
            && b[i + 2] == b'v'
            && (i == 0 || !(is_ident(b[i - 1]) || b[i - 1] == b'.'))
        {
            let d = b[i + 3..].iter().take_while(|c| c.is_ascii_digit()).count();
            let end = i + 3 + d;
            if d > 0
                && (end >= b.len() || !is_ident(b[end]))
                && let Some(l) = t[i + 3..end]
                    .parse::<usize>()
                    .ok()
                    .and_then(|v| locals.get(&v))
            {
                out.push_str(&t[last..i]);
                out.push_str(l);
                last = end;
                i = end;
                continue;
            }
        }
        i += 1;
    }
    out.push_str(&t[last..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_state_variables_and_refuses_other_uses() {
        let t = "let v0: u8 = s.v14623;\nlet sum = 3;\ns.v7 = v0;\nreturn;\n";
        assert_eq!(
            state_vars(t).unwrap(),
            [7usize, 14623].into_iter().collect::<BTreeSet<_>>()
        );
        assert!(state_vars("f0_3(s, 1);").is_none());
        assert!(state_vars("s.dm[0] |= 1;").is_none());
        assert!(state_vars("let x = s.v1x;").is_none());
        assert!(state_vars("let x = w.s.v1;").is_some());
    }

    #[test]
    fn activity_order_groups_classes_and_keeps_dependences() {
        // two interleaved chains: hot steps 0,2,4,6 (class 9) read the previous one, cold steps
        // 1,3,5,7 (class 1) likewise; with clusters of 4 each cluster holds one class
        let mut rw = Vec::new();
        for i in 0..8usize {
            let prev = if i >= 2 { vec![i - 2] } else { vec![] };
            rw.push((prev, vec![i]));
        }
        let class: Vec<u32> = (0..8).map(|i| if i % 2 == 0 { 9 } else { 1 }).collect();
        let o = activity_order(&rw, 8, &class, 4);
        assert_eq!(o.len(), 8);
        let at = |x: usize| o.iter().position(|y| *y == x).unwrap();
        for i in 2..8 {
            assert!(at(i - 2) < at(i), "dependence {} -> {}", i - 2, i);
        }
        assert!(o[..4].iter().all(|i| class[*i] == class[o[0]]), "{o:?}");
        assert!(o[4..].iter().all(|i| class[*i] == class[o[4]]), "{o:?}");
        // the original order interleaves them
        let o0 = cone_order(&rw, 8);
        assert!(!o0[..4].iter().all(|i| class[*i] == class[o0[0]]));
    }

    #[test]
    fn activity_class_is_logarithmic() {
        assert_eq!(activity_class(0), 0);
        assert_eq!(activity_class(1), 1);
        assert_eq!(activity_class(1000), 10);
    }

    #[test]
    fn cone_order_keeps_conflicting_pairs_in_order() {
        // 0 writes a; 1 writes b; 2 reads a (+ writes c); 3 reads b, c; 4 rewrites a
        let rw = vec![
            (vec![], vec![0]),
            (vec![], vec![1]),
            (vec![0], vec![2]),
            (vec![1, 2], vec![3]),
            (vec![], vec![0]),
        ];
        let o = cone_order(&rw, 4);
        let at = |x: usize| o.iter().position(|y| *y == x).unwrap();
        assert_eq!(o.len(), 5);
        assert!(at(0) < at(2) && at(2) < at(3) && at(1) < at(3));
        // the second writer of `a` stays after the reader of the first value (WAR) and the first writer (WAW)
        assert!(at(2) < at(4) && at(0) < at(4));
    }

    #[test]
    fn rewrites_only_the_named_locals() {
        let l: HashMap<usize, String> = [(7usize, "fv7".to_string())].into_iter().collect();
        let t = "s.v7 = s.v70 + s.v7; return;";
        assert_eq!(rewrite(t, &l, "u3"), "fv7 = s.v70 + fv7; break 'u3;");
    }

    #[test]
    fn unit_body_needs_a_plain_function() {
        let t = "#[allow(unused_variables)]\n#[inline]\npub fn u0_1(s: &mut D0) {\nlet v0: u8 = s.v1;\ns.v2 = v0;\nreturn;\n}\n\n";
        let b = unit_body(t, "u0_1", 0).unwrap();
        assert!(b.text.contains("s.v2 = v0;"));
        assert_eq!(b.vars.len(), 2);
        let wrapped = format!("{t}pub fn u0_1_b(s: &mut D0) {{\n}}\n\n");
        assert!(unit_body(&wrapped, "u0_1", 0).is_none());
        assert!(unit_body(t, "u0_2", 0).is_none());
    }
}
