// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Static X-live steps (lane v8-xlive): the combinational fan-out of the variables that are X sources by construction.
//!
//! At the LRM default a four-state design that starts with X keeps X in some places for the whole run, and the steps that read
//! them take their four-state bodies in nearly every run: the RAM macros of VeeR-EL2 (`Q <= 'x` on a write, `Q <= mem[ADR]` of
//! contents nothing wrote) feed the I-cache, ICCM and DCCM read cones, which are 28 clusters and 12 % of the run's instructions. A
//! cluster that takes its slow sequence runs every unit of it, so those steps belong in clusters of their own (`CARC_XLIVE_STEPS`)
//! away from the steps that take their fast branch, which then fill larger clusters (`v8-xbody` measured the same split from a
//! profile). This module finds them without one.
//!
//! * **Seeds**: a variable some process assigns a value that can be X *by construction*: a constant with an unknown bit, or (through
//!   extensions, selects, concatenations, muxes and operators) an element of an unpacked array, whose contents are X until written
//!   (LRM 6.8).
//! * **Closure**: a step that reads a tainted variable is live and taints what it writes. Only combinational steps are walked: a
//!   clocked unit's outputs are not tainted by its inputs (a register fed by masked X holds a known value in a working design), so
//!   the cone stops at the flops, which is where the RAM macros' own outputs are the seeds.
//!
//! The set is a superset of what takes the slow path (a seed that is written with known data early stays tainted) and a subset of
//! it where X is born some other way (an out-of-range index, an undriven net, a register nothing resets): a wrong guess costs
//! cluster layout only, never a result.

use carc_ir::{Const, Design, Idx, Op, Place, Type, VarId};
use std::collections::BTreeSet;

/// Variables of definition `def` assigned a value that can be X by construction (see the module doc).
pub(crate) fn x_seeds(d: &Design, def: carc_ir::DefId) -> BTreeSet<usize> {
    let dd = &d.defs[def];
    let is_arr = |v: VarId| matches!(d.types.get(dd.vars[v].ty), Type::Unpacked { .. });
    let mut seeds = BTreeSet::new();
    for body in dd.bodies.iter() {
        // per value: can it be X by construction (memoised: bodies are DAGs, a shared value is visited once)
        let mut memo: Vec<Option<bool>> = vec![None; body.values.len()];
        fn xsrc(
            body: &carc_ir::Body,
            v: carc_ir::ValueId,
            memo: &mut Vec<Option<bool>>,
            is_arr: &dyn Fn(VarId) -> bool,
        ) -> bool {
            if let Some(r) = memo[v.index()] {
                return r;
            }
            memo[v.index()] = Some(false);
            let r = match &body.values[v].op {
                Op::Const(Const::Bits(cb)) => cb.unknown.iter().any(|w| *w != 0),
                Op::Read(p) => matches!(p.root(), Some(Place::Var(x)) if is_arr(*x))
                    && matches!(p, Place::Index(..)),
                Op::Un(_, a)
                | Op::ZExt(a)
                | Op::SExt(a)
                | Op::Trunc(a)
                | Op::Cast(a)
                | Op::Replicate(a, _) => xsrc(body, *a, memo, is_arr),
                Op::Extract { value, .. } => xsrc(body, *value, memo, is_arr),
                Op::Bin(_, a, b) => xsrc(body, *a, memo, is_arr) || xsrc(body, *b, memo, is_arr),
                Op::Concat(vs) => vs.iter().any(|x| xsrc(body, *x, memo, is_arr)),
                Op::Mux(_, a, b) => xsrc(body, *a, memo, is_arr) || xsrc(body, *b, memo, is_arr),
                _ => false,
            };
            memo[v.index()] = Some(r);
            r
        }
        for blk in body.blocks.iter() {
            for &o in &blk.ops {
                if let Op::Write { place, value, .. } = &body.values[o].op
                    && let Some(Place::Var(x)) = place.root()
                    && xsrc(body, *value, &mut memo, &is_arr)
                {
                    seeds.insert(x.index());
                }
            }
        }
    }
    seeds
}

/// The steps in the cone of `seeds` with their depth (1 + the smallest depth of a tainted variable they read; a seed is 0):
/// `rw[i]` are the variables step `i` reads and writes, in topological order.
pub(crate) fn cone_depth(
    seeds: &BTreeSet<usize>,
    rw: &[(Vec<usize>, Vec<usize>)],
) -> Vec<Option<u32>> {
    let mut vd: std::collections::HashMap<usize, u32> = seeds.iter().map(|v| (*v, 0)).collect();
    let mut sd: Vec<Option<u32>> = vec![None; rw.len()];
    loop {
        let mut changed = false;
        for (i, (r, w)) in rw.iter().enumerate() {
            let Some(m) = r.iter().filter_map(|v| vd.get(v)).min().copied() else {
                continue;
            };
            let d = m + 1;
            if sd[i].is_none_or(|old| d < old) {
                sd[i] = Some(d);
                changed = true;
            }
            for v in w {
                if vd.get(v).is_none_or(|old| d < *old) {
                    vd.insert(*v, d);
                    changed = true;
                }
            }
        }
        if !changed {
            return sd;
        }
    }
}

/// Which steps are live: the steps of the cone of `seeds` at most `max_depth` combinational steps from a seed.
pub(crate) fn live_steps(
    seeds: &BTreeSet<usize>,
    rw: &[(Vec<usize>, Vec<usize>)],
    max_depth: u32,
) -> Vec<bool> {
    cone_depth(seeds, rw)
        .into_iter()
        .map(|d| d.is_some_and(|d| d <= max_depth))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cone_walks_steps_in_order_and_stops_at_what_nothing_taints() {
        // step 0 reads 1 and writes 2; step 1 reads 2 writes 3; step 2 reads 9 writes 4; step 3 reads 4 writes 5
        let rw = vec![
            (vec![1], vec![2]),
            (vec![2], vec![3]),
            (vec![9], vec![4]),
            (vec![4], vec![5]),
        ];
        let seeds: BTreeSet<usize> = [1].into_iter().collect();
        assert_eq!(live_steps(&seeds, &rw, 99), vec![true, true, false, false]);
        assert_eq!(live_steps(&seeds, &rw, 1), vec![true, false, false, false]);
        // a seed of the later chain, and a step that precedes its producer in the list is still found
        let rw2 = vec![(vec![3], vec![4]), (vec![1], vec![3])];
        let seeds: BTreeSet<usize> = [1].into_iter().collect();
        assert_eq!(live_steps(&seeds, &rw2, 99), vec![true, true]);
        assert_eq!(live_steps(&BTreeSet::new(), &rw, 99), vec![false; 4]);
    }
}
