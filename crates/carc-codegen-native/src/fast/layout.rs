// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Structured control flow for the blocks of a unit: a linear order in which every forward jump
//! is a `break` out of a labelled block and every backward jump is a `continue` of a `loop`.
//!
//! A unit with a loop used to run as `loop { match blk { 0 => { .. blk = 3; continue } .. } }`: the
//! dispatch (a compare chain or an indirect jump) ran on every block of every iteration and hid
//! the loop from the optimiser. Here a reducible graph (every loop has one entry, its header) is
//! laid out as
//!
//! ```text
//! 'l9: { 'l7: { b0 } b7 'L3: loop { 'l5: { b3  b4 } b5 } } b9
//! ```
//!
//! * the order is a topological order of the forward edges in which the blocks of a loop are
//!   contiguous, header first (the WebAssembly "CFG sort" of LLVM `WebAssemblyCFGSort` and
//!   Ramsey, "Beyond Relooper", 2022, section on loops);
//! * a forward jump to the block at position `q` is `break 'l<q>`: the label is opened at the
//!   start of the innermost loop body that holds `q` (or the function) and closed right before
//!   block `q`; labels of one scope are nested with the largest position outermost;
//! * a backward jump to the header at position `h` is `continue 'L<h>`;
//! * no block falls through into the next one: every terminator ends in a jump or a return, so a
//!   loop body never reaches its closing brace.
//!
//! Verilator code read: `V3EmitCFunc.h` `visit(AstLoop)` (lines 1311-1342) prints a loop from a tree
//! node as `while (cond) {..}`, `do {..} while (cond)` or `while (true) {.. break ..}`; `V3Unroll.cpp`
//! (`UnrollOneVisitor`, lines ~148-420) replaces a loop with a constant trip count up to
//! `--unroll-count` by its copies. Departures: CIR is a CFG, so the loops have to be recovered from
//! the graph (natural loops of the back edges, a block order that keeps each loop contiguous)
//! instead of being kept from the source tree; and a loop is not unrolled here (the BTB read mux
//! of VeeR EL2 is 256 iterations, `--unroll-count` 512 would unroll it into 256 compares): the
//! guarded scans of `scan.rs` start it at the match instead.
//!
//! Only a reducible graph is accepted (checked, not assumed): an edge into the middle of a loop,
//! two partly overlapping loops or a loop whose blocks cannot be made contiguous give `None`, and
//! the caller keeps the `match blk` dispatch for that unit.

use std::collections::{BTreeSet, HashMap, HashSet};

/// The order and the loop ranges of a structured unit.
#[derive(Debug)]
pub(crate) struct Layout {
    /// Block ids in code order, entry first.
    pub order: Vec<usize>,
    /// Position of every block id.
    pub pos: HashMap<usize, usize>,
    /// Loops as (header position, last position), outermost first.
    pub loops: Vec<(usize, usize)>,
    /// Positions that are the target of a forward jump, with the position of the loop header
    /// whose body holds the label (`None`: the function level).
    pub labels: Vec<(usize, Option<usize>)>,
}

impl Layout {
    /// Does a jump from the block at `from` to the block at `to` go backwards (a `continue`)?
    pub fn is_back(&self, from: usize, to: usize) -> bool {
        to <= from
    }
}

/// Lay out the blocks reachable from `entry` (`succ` gives the jump targets of a block).
pub(crate) fn structured(entry: usize, succ: &dyn Fn(usize) -> Vec<usize>) -> Option<Layout> {
    // reachable blocks and DFS back edges (an edge to a block on the DFS stack)
    let mut seen: HashSet<usize> = HashSet::new();
    let mut on_stack: HashSet<usize> = HashSet::new();
    let mut back: HashSet<(usize, usize)> = HashSet::new();
    let mut stack: Vec<(usize, Vec<usize>, usize)> = Vec::new();
    seen.insert(entry);
    on_stack.insert(entry);
    stack.push((entry, succ(entry), 0));
    while let Some((b, ss, k)) = stack.pop() {
        if k < ss.len() {
            let t = ss[k];
            stack.push((b, ss, k + 1));
            if on_stack.contains(&t) {
                back.insert((b, t));
            } else if seen.insert(t) {
                on_stack.insert(t);
                let s = succ(t);
                stack.push((t, s, 0));
            }
        } else {
            on_stack.remove(&b);
        }
    }
    // natural loop of every header: the header and what reaches a back edge's source without
    // passing the header
    let mut preds: HashMap<usize, Vec<usize>> = HashMap::new();
    for &b in &seen {
        for t in succ(b) {
            preds.entry(t).or_default().push(b);
        }
    }
    let mut members: HashMap<usize, HashSet<usize>> = HashMap::new();
    for &(u, h) in &back {
        let m = members.entry(h).or_default();
        m.insert(h);
        let mut work = vec![u];
        while let Some(x) = work.pop() {
            if m.insert(x)
                && let Some(ps) = preds.get(&x)
            {
                work.extend(ps.iter().copied());
            }
        }
    }
    // topological order of the forward edges, a loop's blocks first once its header is placed
    let mut indeg: HashMap<usize, usize> = seen.iter().map(|b| (*b, 0)).collect();
    for &b in &seen {
        for t in succ(b) {
            if !back.contains(&(b, t)) {
                *indeg.get_mut(&t)? += 1;
            }
        }
    }
    if indeg[&entry] != 0 {
        return None;
    }
    let mut rem: HashMap<usize, usize> = members.iter().map(|(h, m)| (*h, m.len())).collect();
    let mut active: Vec<usize> = Vec::new();
    let mut ready: BTreeSet<usize> = BTreeSet::new();
    ready.insert(entry);
    let mut order: Vec<usize> = Vec::new();
    loop {
        while let Some(&h) = active.last() {
            if rem[&h] == 0 {
                active.pop();
            } else {
                break;
            }
        }
        let pick = match active.last() {
            Some(h) => {
                let m = &members[h];
                ready.iter().copied().find(|b| m.contains(b))
            }
            None => ready.iter().next().copied(),
        };
        let Some(b) = pick else { break };
        ready.remove(&b);
        order.push(b);
        for (h, m) in &members {
            if m.contains(&b) {
                *rem.get_mut(h)? -= 1;
            }
        }
        if members.contains_key(&b) {
            active.push(b);
        }
        for t in succ(b) {
            if back.contains(&(b, t)) {
                continue;
            }
            let c = indeg.get_mut(&t)?;
            *c -= 1;
            if *c == 0 {
                ready.insert(t);
            }
        }
    }
    if order.len() != seen.len() {
        return None;
    }
    let pos: HashMap<usize, usize> = order.iter().enumerate().map(|(q, b)| (*b, q)).collect();
    // loops must be contiguous, header first, and properly nested
    let mut loops: Vec<(usize, usize)> = Vec::new();
    for (h, m) in &members {
        let lo = pos[h];
        let hi = m.iter().map(|b| pos[b]).max()?;
        if m.iter().map(|b| pos[b]).min()? != lo || hi + 1 - lo != m.len() {
            return None;
        }
        loops.push((lo, hi));
    }
    loops.sort_by_key(|&(lo, hi)| (lo, std::cmp::Reverse(hi)));
    let mut open: Vec<usize> = Vec::new();
    for &(lo, hi) in &loops {
        while open.last().is_some_and(|e| *e < lo) {
            open.pop();
        }
        if open.last().is_some_and(|e| hi > *e) {
            return None;
        }
        open.push(hi);
    }
    // every edge: backward ones go to the header of a loop that holds the source; forward ones
    // enter a loop only through its header
    let loop_of = |q: usize, l: &(usize, usize)| l.0 <= q && q <= l.1;
    let mut targets: BTreeSet<usize> = BTreeSet::new();
    for &b in &seen {
        for t in succ(b) {
            let (pb, pt) = (pos[&b], pos[&t]);
            if pt <= pb {
                if !loops.iter().any(|l| l.0 == pt && loop_of(pb, l)) {
                    return None;
                }
            } else {
                for l in &loops {
                    if loop_of(pt, l) && !loop_of(pb, l) && l.0 != pt {
                        return None;
                    }
                }
                targets.insert(pt);
            }
        }
    }
    // the scope of a label: the innermost loop that holds the position (other than the loop it
    // is the header of)
    let labels = targets
        .into_iter()
        .map(|q| {
            let sc = loops
                .iter()
                .filter(|l| loop_of(q, l) && l.0 != q)
                .min_by_key(|l| l.1 - l.0)
                .map(|l| l.0);
            (q, sc)
        })
        .collect();
    Some(Layout {
        order,
        pos,
        loops,
        labels,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn g(edges: &[(usize, &[usize])]) -> impl Fn(usize) -> Vec<usize> {
        let m: HashMap<usize, Vec<usize>> = edges.iter().map(|(a, b)| (*a, b.to_vec())).collect();
        move |b| m.get(&b).cloned().unwrap_or_default()
    }

    #[test]
    fn a_dag_keeps_the_lowest_index_first_order() {
        // 0 -> 2,1 ; 1 -> 3 ; 2 -> 3
        let s = g(&[(0, &[2, 1]), (1, &[3]), (2, &[3])]);
        let l = structured(0, &s).unwrap();
        assert_eq!(l.order, [0, 1, 2, 3]);
        assert!(l.loops.is_empty());
        assert_eq!(l.labels, [(1, None), (2, None), (3, None)]);
    }

    #[test]
    fn a_while_loop_is_one_contiguous_range() {
        // for (i = 0; i < n; i++) body:  0 -> 2 ; 2 -> 3,5 ; 3 -> 6,4 ; 6 -> 4 ; 4 -> 2 ; 5 exit
        let s = g(&[
            (0, &[2]),
            (2, &[3, 5]),
            (3, &[6, 4]),
            (6, &[4]),
            (4, &[2]),
            (5, &[]),
        ]);
        let l = structured(0, &s).unwrap();
        // the exit block 5 comes after every block of the loop
        let (h, e) = l.loops[0];
        assert_eq!(l.order[h], 2);
        let inside: HashSet<usize> = l.order[h..=e].iter().copied().collect();
        assert_eq!(inside, [2, 3, 4, 6].into_iter().collect());
        assert_eq!(*l.order.last().unwrap(), 5);
        assert!(l.is_back(l.pos[&4], l.pos[&2]));
    }

    #[test]
    fn nested_loops_nest() {
        // 0 -> 1 ; 1 -> 2,6 ; 2 -> 3 ; 3 -> 4,5 ; 4 -> 3 ; 5 -> 1 ; 6 exit
        let s = g(&[
            (0, &[1]),
            (1, &[2, 6]),
            (2, &[3]),
            (3, &[4, 5]),
            (4, &[3]),
            (5, &[1]),
            (6, &[]),
        ]);
        let l = structured(0, &s).unwrap();
        assert_eq!(l.loops.len(), 2);
        let (a, b) = (l.loops[0], l.loops[1]);
        assert!(a.0 < b.0 && b.1 <= a.1);
        assert_eq!(l.order[a.0], 1);
        assert_eq!(l.order[b.0], 3);
    }

    #[test]
    fn a_self_loop_is_a_loop() {
        let s = g(&[(0, &[1]), (1, &[1, 2]), (2, &[])]);
        let l = structured(0, &s).unwrap();
        assert_eq!(l.loops, [(1, 1)]);
        assert!(l.is_back(1, 1));
    }

    #[test]
    fn an_irreducible_graph_is_refused() {
        // 0 -> 1,2 ; 1 -> 2 ; 2 -> 1 : two entries into the cycle
        let s = g(&[(0, &[1, 2]), (1, &[2]), (2, &[1])]);
        assert!(structured(0, &s).is_none());
    }

    #[test]
    fn a_loop_exit_in_the_middle_of_the_order_still_closes_the_loop_first() {
        // the exit (9) has a lower index than a loop block (3): it must wait
        let s = g(&[(0, &[1]), (1, &[9, 3]), (3, &[1]), (9, &[])]);
        let l = structured(0, &s).unwrap();
        assert_eq!(l.order, [0, 1, 3, 9]);
    }
}
