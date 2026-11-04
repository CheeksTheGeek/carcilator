// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The guarded scan: `for (i = a; i < N; i++) if (X == i) { body }` runs the body for the one `i`
//! that equals `X`, if there is one. It is the read multiplexer of a table written as a loop
//! (the BTB read mux of VeeR EL2: 256 entries, two loops, evaluated on every fetch).
//!
//! The loop is kept (its blocks, the guard, the latch are emitted as before) but starts at the
//! match and leaves after the body:
//!
//! * the preheader sets the loop variable to `X` when `a <= X < N`, else to `N` (the loop then
//!   runs no iteration);
//! * a jump of the body to the latch (`i += 1`) leaves the loop instead.
//!
//! Exactness. Let `f(i)` be `i` through `trunc`/`zext`/`cast` and `N <= 2^w` for the narrowest
//! truncation `w`: `f` is injective on `[a, N)`, so the guard `X == f(i)` holds for at most one
//! `i`, namely `i == X` when `a <= X < N` (the compare is on the bit pattern of `w` bits, the
//! range test on the same pattern as an unsigned number). Every other iteration evaluates the
//! guard (pure reads of `X` and of `i`), takes the miss edge and increments `i`: no effect but the
//! loop variable. The body runs once, for `i == X`, with the same `i`; the iterations after it
//! are all misses again (the body writes neither `i`, nor the variable `X` reads, and calls
//! nothing), so leaving right after the body is the same as running them. The loop variable is
//! not read outside the loop (its final value differs), which is checked on the whole body.
//!
//! Verilator code read: none (`V3Unroll` unrolls such a loop, `V3Table` does not recognise it).

use super::*;
use carc_opt::util::{op_places, place_locals};

/// A guarded scan found in a unit.
#[derive(Clone)]
pub(super) struct ScanPlan {
    /// The block that jumps into the loop (gets the start statement).
    pub pre: usize,
    /// The loop variable (`l<N>`) and the Rust type of its local.
    pub local: usize,
    pub lty: &'static str,
    /// The scanned value: a whole variable, its width.
    pub x_place: Place,
    pub xw: u32,
    /// Range `[a, n)` of the loop variable.
    pub a: u64,
    pub n: u64,
    /// The blocks of the body (reached from the guard's hit edge).
    pub hit: std::collections::HashSet<usize>,
    /// The latch block and the block after the loop.
    pub latch: usize,
    pub exit: usize,
}

impl Fast<'_> {
    /// The local a value reads (through width-preserving or widening conversions), with the
    /// narrowest truncation width on the way (`u32::MAX`: none).
    fn scan_local_of(&self, mut v: ValueId) -> Option<(usize, u32)> {
        let mut minw = u32::MAX;
        loop {
            match &self.body.values[v].op {
                Op::Read(Place::Local(l)) => return Some((l.index(), minw)),
                Op::Trunc(a) => {
                    minw = minw.min(self.vwd(v).ok()?.0);
                    v = *a;
                }
                Op::ZExt(a) | Op::Cast(a) => v = *a,
                _ => return None,
            }
        }
    }

    fn scan_is_plain(op: &Op) -> bool {
        matches!(
            op,
            Op::Read(_)
                | Op::Write { .. }
                | Op::Const(_)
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
                | Op::Mux(..)
        )
    }

    /// The guarded scans of a laid-out unit.
    pub(super) fn find_scans(&mut self, lay: &layout::Layout) -> Vec<ScanPlan> {
        if std::env::var_os("CARC_NO_SCAN").is_some() {
            return Vec::new();
        }
        let mut out = Vec::new();
        for &(lo, hi) in &lay.loops {
            if let Some(p) = self.find_scan(lay, lo, hi) {
                out.push(p);
            }
        }
        out
    }

    fn succs(&self, b: usize) -> Vec<usize> {
        match &self.body.blocks[BlockId::new(b)].term {
            t @ (Terminator::Jump(_) | Terminator::Branch { .. } | Terminator::Switch { .. }) => {
                t.successors().into_iter().map(|x| x.index()).collect()
            }
            _ => Vec::new(),
        }
    }

    fn find_scan(&mut self, lay: &layout::Layout, lo: usize, hi: usize) -> Option<ScanPlan> {
        let body = self.body;
        let blk = |b: usize| &body.blocks[BlockId::new(b)];
        let members: std::collections::HashSet<usize> =
            lay.order[lo..=hi].iter().copied().collect();
        let h = lay.order[lo];
        // header: `i < N`, taken into the guard, left to the exit
        let Terminator::Branch {
            cond, then_, else_, ..
        } = &blk(h).term
        else {
            return None;
        };
        let (g, exit) = (then_.index(), else_.index());
        if !members.contains(&g) || members.contains(&exit) {
            return None;
        }
        let Op::Bin(carc_ir::BinOp::Lt, iv, nv) = &body.values[*cond].op else {
            return None;
        };
        let n = body.const_value(*nv)?;
        let (local, _) = self.scan_local_of(*iv)?;
        let lw = self.vwd(*iv).ok()?;
        let wi = w_of(self.d, body.locals[carc_ir::LocalId::new(local)].ty)
            .ok()?
            .0;
        if n == 0 || n >= (1u64 << (wi.min(63) - 1)) {
            return None;
        }
        let _ = lw;
        // the header and the latch compute nothing else
        for v in &blk(h).ops {
            if !matches!(
                &body.values[*v].op,
                Op::Read(Place::Local(_))
                    | Op::Const(_)
                    | Op::Cast(_)
                    | Op::ZExt(_)
                    | Op::Trunc(_)
                    | Op::Bin(carc_ir::BinOp::Lt, ..)
            ) {
                return None;
            }
        }
        // latch: the one member that jumps back, `i = i + 1`
        let latches: Vec<usize> = members
            .iter()
            .copied()
            .filter(|m| self.succs(*m).contains(&h))
            .collect();
        let [t] = latches[..] else { return None };
        if !matches!(blk(t).term, Terminator::Jump(x) if x.index() == h) {
            return None;
        }
        let mut saw_write = false;
        for v in &blk(t).ops {
            match &body.values[*v].op {
                Op::Write {
                    place: Place::Local(l),
                    value,
                    kind: WriteKind::Blocking,
                } if l.index() == local && !saw_write => {
                    let Op::Bin(carc_ir::BinOp::Add, a, b) = &body.values[*value].op else {
                        return None;
                    };
                    if self.scan_local_of(*a)?.0 != local || body.const_value(*b) != Some(1) {
                        return None;
                    }
                    saw_write = true;
                }
                Op::Read(Place::Local(l)) if l.index() == local => {}
                Op::Const(_)
                | Op::Cast(_)
                | Op::ZExt(_)
                | Op::Trunc(_)
                | Op::Bin(carc_ir::BinOp::Add, ..) => {}
                _ => return None,
            }
        }
        if !saw_write {
            return None;
        }
        // the guard: `X == f(i)` taken to the body, else to the latch
        let Terminator::Branch {
            cond: gc,
            then_: hitb,
            else_: miss,
            ..
        } = &blk(g).term
        else {
            return None;
        };
        if miss.index() != t || !members.contains(&hitb.index()) || g == t {
            return None;
        }
        let Op::Bin(carc_ir::BinOp::Eq, ea, eb) = &body.values[*gc].op else {
            return None;
        };
        let (xv, fv) = match (self.scan_local_of(*ea), self.scan_local_of(*eb)) {
            (None, Some(_)) => (*ea, *eb),
            (Some(_), None) => (*eb, *ea),
            _ => return None,
        };
        // `X` itself: a read of a variable behind width-preserving casts and zero extensions
        let mut xin = xv;
        let mut widened = false;
        loop {
            match &body.values[xin].op {
                Op::Cast(a) => xin = *a,
                Op::ZExt(a) => {
                    widened = true;
                    xin = *a;
                }
                _ => break,
            }
        }
        // the narrowest width the loop variable passes through (its own width when nothing
        // truncates it): `f` is injective on `[a, n)` when `n` fits, and a zero-extended `X` is
        // compared with an untruncated variable only (the patterns then agree on every bit)
        let (fl, minw) = self.scan_local_of(fv)?;
        let lim = if minw == u32::MAX { wi } else { minw };
        if fl != local || lim > 127 || n > (1u64 << lim.min(63)) || (widened && minw != u32::MAX) {
            return None;
        }
        let (xw_outer, _) = self.vwd(xv).ok()?;
        let (xw, _) = self.vwd(xin).ok()?;
        if self.vwd(fv).ok()?.0 != xw_outer || xw > 64 || self.is_q(xin) {
            return None;
        }
        // `X` is one read of a whole variable; the guard computes nothing else
        let mut x_place = None;
        for v in &blk(g).ops {
            match &body.values[*v].op {
                Op::Read(Place::Local(l)) if l.index() == local => {}
                Op::Read(p @ Place::Var(_)) if *v == xin && x_place.is_none() => {
                    x_place = Some(p.clone());
                }
                Op::Const(_) | Op::Cast(_) | Op::ZExt(_) | Op::Trunc(_) => {}
                Op::Bin(carc_ir::BinOp::Eq, ..) if *v == *gc => {}
                _ => return None,
            }
        }
        let x_place = x_place?;
        let xl = self.resolve(&x_place).ok()?;
        let Root::Field(xpre, xvar, _) = xl.root else {
            return None;
        };
        if xl.off != Off::Const(0) || xl.w != xl.root_w {
            return None;
        }
        // the body: reached from the hit edge without the latch, plain operations, no write to
        // the loop variable or to what `X` reads, no edge into it but the guard's
        let mut hit: std::collections::HashSet<usize> = std::collections::HashSet::new();
        let mut work = vec![hitb.index()];
        while let Some(b) = work.pop() {
            if b == t || b == h || b == g || !members.contains(&b) {
                continue;
            }
            if hit.insert(b) {
                if !matches!(
                    blk(b).term,
                    Terminator::Jump(_)
                        | Terminator::Branch { .. }
                        | Terminator::Switch { .. }
                        | Terminator::Return(_)
                ) {
                    return None;
                }
                work.extend(self.succs(b));
            }
        }
        let others: std::collections::HashSet<usize> = [h, g, t].into_iter().collect();
        if members.len() != hit.len() + 3
            || members
                .iter()
                .any(|m| !hit.contains(m) && !others.contains(m))
        {
            return None;
        }
        for m in &members {
            if hit.contains(m) {
                continue;
            }
            for s in self.succs(*m) {
                if hit.contains(&s) && !(*m == g && s == hitb.index()) {
                    return None;
                }
            }
        }
        let mut written: Vec<Place> = Vec::new();
        for b in &hit {
            for v in &blk(*b).ops {
                let vd = &body.values[*v];
                if !Self::scan_is_plain(&vd.op) {
                    return None;
                }
                let mut bad = false;
                op_places(&vd.op, &mut |p| {
                    place_locals(p, &mut |l| bad |= l.index() == local);
                });
                if bad {
                    return None;
                }
                if let Op::Write { place, .. } = &vd.op {
                    written.push(place.clone());
                }
            }
        }
        for p in &written {
            let mut ps = vec![p];
            while let Some(p) = ps.pop() {
                match p {
                    Place::Concat(qs) => ps.extend(qs.iter()),
                    p => match self.resolve(p).ok()?.root {
                        Root::Field(pre, v, _) | Root::QF(pre, v, _) | Root::Arr(pre, v, _, _)
                            if pre == xpre && v == xvar =>
                        {
                            return None;
                        }
                        Root::Cell(_) | Root::Const(_) => return None,
                        _ => {}
                    },
                }
            }
        }
        // the preheader: the one outside predecessor, `i = a` its only mention of the variable
        let mut pres: Vec<usize> = Vec::new();
        for (b, _) in body.blocks.iter_enumerated() {
            if !members.contains(&b.index())
                && lay.pos.contains_key(&b.index())
                && self.succs(b.index()).contains(&h)
            {
                pres.push(b.index());
            }
        }
        let [pre] = pres[..] else { return None };
        if !matches!(blk(pre).term, Terminator::Jump(x) if x.index() == h) {
            return None;
        }
        let mut a: Option<u64> = None;
        for v in &blk(pre).ops {
            let mut mentions = false;
            op_places(&body.values[*v].op, &mut |p| {
                place_locals(p, &mut |l| mentions |= l.index() == local);
            });
            if mentions {
                let Op::Write {
                    place: Place::Local(_),
                    value,
                    kind: WriteKind::Blocking,
                } = &body.values[*v].op
                else {
                    return None;
                };
                if a.is_some() {
                    return None;
                }
                a = Some(body.const_value(*value)?);
            }
        }
        let a = a?;
        if a >= n {
            return None;
        }
        // nothing outside the loop and its preheader mentions the variable
        for (b, bl) in body.blocks.iter_enumerated() {
            if members.contains(&b.index()) {
                continue;
            }
            for v in &bl.ops {
                if b.index() == pre {
                    continue;
                }
                let mut mentions = false;
                op_places(&body.values[*v].op, &mut |p| {
                    place_locals(p, &mut |l| mentions |= l.index() == local);
                });
                if mentions {
                    return None;
                }
            }
        }
        // no value computed inside the loop is used outside it
        let mut inner: std::collections::HashSet<ValueId> = std::collections::HashSet::new();
        for m in &members {
            inner.extend(blk(*m).ops.iter().copied());
        }
        for (b, bl) in body.blocks.iter_enumerated() {
            if members.contains(&b.index()) {
                continue;
            }
            let mut leak = false;
            for v in &bl.ops {
                body.values[*v]
                    .op
                    .operands(&mut |x| leak |= inner.contains(&x));
            }
            bl.term.operands(&mut |x| leak |= inner.contains(&x));
            if leak {
                return None;
            }
        }
        let lty = ty(wi);
        Some(ScanPlan {
            pre,
            local,
            lty,
            x_place,
            xw,
            a,
            n,
            hit,
            latch: t,
            exit,
        })
    }
}
