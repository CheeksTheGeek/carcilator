// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Can the fast body of a unit (or of a function it calls) read a four-state local before the local
//! was assigned? An automatic variable starts as X (LRM 6.8), so such a read is an X-birth site and
//! the unit keeps only its four-state body. If every read sees bits an earlier assignment wrote, the
//! initial X is dead and the local is an ordinary integer.
//!
//! A forward must-analysis over the blocks: the state of a block is, per four-state local of at most
//! 128 bits, the mask of the bits every path to it has assigned (a whole write, or a write of a
//! constant part or bit; an input or inout argument is assigned at entry). A read needs the bits it
//! reads in the mask (a read at a run time offset needs the whole local); so does the copy-out of an
//! output argument at a return. The fast body runs only on known inputs, so a `case` whose items are
//! the constants of every value of its (known) selector has no way to reach its default arm: that
//! edge is not followed (`unique case ({a, b}) 2'b00: ..; .. 2'b11: ..; default: ;`).

use super::*;
use carc_ir::{CaseItem, CaseMode, PackedView};

/// Bits `[lo, lo + w)` of the local `l` that a place names, when it names them exactly.
struct Bits {
    l: carc_ir::LocalId,
    lo: u32,
    w: u32,
    /// The type of the place, when it is a struct or union (for a member select).
    ty: Option<carc_ir::TypeId>,
}

fn full(w: u32) -> u128 {
    if w >= 128 { !0 } else { (1u128 << w) - 1 }
}

fn const_of(body: &Body, v: ValueId) -> Option<u64> {
    match &body.values[v].op {
        Op::Const(Const::Bits(c)) if !c.has_unknown() => Some(c.low_u64()),
        Op::ZExt(a) | Op::Cast(a) => const_of(body, *a),
        Op::Bin(carc_ir::BinOp::Add, a, b) => const_of(body, *a)?.checked_add(const_of(body, *b)?),
        Op::Bin(carc_ir::BinOp::Mul, a, b) => const_of(body, *a)?.checked_mul(const_of(body, *b)?),
        _ => None,
    }
}

/// The root local of a place and the bits it names (`None`: a select at a run time offset or of a
/// shape this analysis does not follow; the root is then returned in `.0` for a conservative use).
fn bits(d: &Design, body: &Body, p: &Place) -> Result<Bits, Option<carc_ir::LocalId>> {
    match p {
        Place::Local(l) => {
            let t = body.locals[*l].ty;
            let w = d.types.bits_info(t).map_or(0, |i| i.width);
            Ok(Bits {
                l: *l,
                lo: 0,
                w,
                ty: Some(t),
            })
        }
        Place::Slice(b, lsb, w, _) => {
            let base = bits(d, body, b)?;
            let Some(c) = const_of(body, *lsb) else {
                return Err(Some(base.l));
            };
            let lo = base.lo.checked_add(c as u32).filter(|_| c < 1 << 20);
            match lo {
                Some(lo) if lo + w <= base.lo + base.w => Ok(Bits {
                    l: base.l,
                    lo,
                    w: *w,
                    ty: None,
                }),
                _ => Err(Some(base.l)),
            }
        }
        Place::Index(b, i) => {
            let base = bits(d, body, b)?;
            let plain = base
                .ty
                .is_some_and(|t| matches!(d.types.get(t), Type::Bits { view: None, .. }));
            match const_of(body, *i) {
                // `v[i]` of a plain vector: bit offset `i` (a packed array dimension is not followed)
                Some(c) if plain && c < u64::from(base.w) => Ok(Bits {
                    l: base.l,
                    lo: base.lo + c as u32,
                    w: 1,
                    ty: None,
                }),
                _ => Err(Some(base.l)),
            }
        }
        Place::Field(b, k) => {
            let base = bits(d, body, b)?;
            let Some(t) = base.ty else {
                return Err(Some(base.l));
            };
            match d.types.get(t) {
                Type::Bits {
                    view: Some(PackedView::Struct(fs) | PackedView::Union(fs)),
                    ..
                } => {
                    let f = &fs[*k as usize];
                    let w = d.types.bits_info(f.ty).map_or(0, |i| i.width);
                    Ok(Bits {
                        l: base.l,
                        lo: base.lo + f.lsb,
                        w,
                        ty: Some(f.ty),
                    })
                }
                _ => Err(Some(base.l)),
            }
        }
        _ => Err(None),
    }
}

/// The blocks a `Switch` can reach when its selector is known: the default arm is dropped when the
/// items of a plain `case` are the constants of all values of a selector of at most 12 bits.
fn switch_succ(
    d: &Design,
    body: &Body,
    value: ValueId,
    cases: &[(carc_ir::CaseLabel, BlockId)],
    default: BlockId,
    mode: CaseMode,
) -> Vec<BlockId> {
    let mut out: Vec<BlockId> = cases.iter().map(|(_, b)| *b).collect();
    let exhaustive = mode == CaseMode::Case
        && d.types.bits_info(body.values[value].ty).is_some_and(|i| {
            (1..=12).contains(&i.width) && {
                let mut seen = std::collections::HashSet::new();
                for (label, _) in cases {
                    for it in &label.items {
                        match it {
                            CaseItem::Value(v) => match const_of(body, *v) {
                                Some(c) if c < 1u64 << i.width => {
                                    seen.insert(c);
                                }
                                _ => return false,
                            },
                            CaseItem::Range(..) => return false,
                        }
                    }
                }
                seen.len() as u64 == 1u64 << i.width
            }
        });
    if !exhaustive {
        out.push(default);
    }
    out
}

/// Does no read of a four-state local of `body` see a bit that some path to it has not assigned?
pub(super) fn locals_read_defined(d: &Design, body: &Body) -> bool {
    let four = |l: carc_ir::LocalId| {
        d.types
            .bits_info(body.locals[l].ty)
            .is_some_and(|i| i.four_state)
    };
    let nl = body.locals.len();
    let width = |l: usize| {
        d.types
            .bits_info(body.locals[carc_ir::LocalId::new(l)].ty)
            .map_or(0, |i| i.width)
    };
    // a four-state local of more than 128 bits (or an array) is not followed: not provably defined
    for (id, l) in body.locals.iter_enumerated() {
        if four(id)
            && (width(id.index()) > 128 || matches!(d.types.get(l.ty), Type::Unpacked { .. }))
        {
            return false;
        }
    }
    let top: Vec<u128> = (0..nl).map(|l| full(width(l))).collect();
    let mut entry: Vec<u128> = vec![0; nl];
    for (id, l) in body.locals.iter_enumerated() {
        let input = body.params.contains(&id)
            && matches!(l.dir, None | Some(ArgDir::Input) | Some(ArgDir::Inout));
        if input || !four(id) {
            entry[id.index()] = full(width(id.index()));
        }
    }
    let nb = body.blocks.len();
    let mut state: Vec<Option<Vec<u128>>> = vec![None; nb];
    state[body.entry.index()] = Some(entry);
    let mut work = vec![body.entry];
    let mut guard = 0usize;
    while let Some(b) = work.pop() {
        guard += 1;
        if guard > 200 * nb + 1000 {
            return false;
        }
        let Some(mut st) = state[b.index()].clone() else {
            continue;
        };
        let blk = &body.blocks[b];
        for v in &blk.ops {
            match &body.values[*v].op {
                Op::Write { place, kind, .. } => {
                    if matches!(kind, WriteKind::Blocking | WriteKind::ProcAssign)
                        && let Ok(bi) = bits(d, body, place)
                        && four(bi.l)
                    {
                        st[bi.l.index()] |= full(bi.w) << bi.lo;
                    }
                    // an index or slice offset reads values, not locals: nothing to check
                }
                Op::Read(Place::Concat(_)) if (0..nl).any(|l| four(carc_ir::LocalId::new(l))) => {
                    return false;
                }
                Op::Read(place) => match bits(d, body, place) {
                    Ok(bi) if four(bi.l) => {
                        let need = full(bi.w) << bi.lo;
                        if st[bi.l.index()] & need != need {
                            return false;
                        }
                    }
                    Err(Some(l)) if four(l) && st[l.index()] != top[l.index()] => {
                        return false;
                    }
                    _ => {}
                },
                Op::Call { args, .. } | Op::DpiCall { args, .. } | Op::SysCall(_, args) => {
                    for a in args {
                        if let Arg::Place(p) = a {
                            match bits(d, body, p) {
                                Ok(bi) if four(bi.l) => {
                                    let need = full(bi.w) << bi.lo;
                                    if st[bi.l.index()] & need != need {
                                        return false;
                                    }
                                }
                                Err(Some(l)) if four(l) && st[l.index()] != top[l.index()] => {
                                    return false;
                                }
                                _ => {}
                            }
                        }
                    }
                }
                Op::Trigger(p)
                | Op::NbTrigger(p)
                | Op::Triggered(p)
                | Op::Agg { target: p, .. } => {
                    if let Ok(bi) = bits(d, body, p)
                        && four(bi.l)
                    {
                        return false;
                    }
                }
                _ => {}
            }
        }
        let succ: Vec<BlockId> = match &blk.term {
            Terminator::Switch {
                value,
                cases,
                default,
                mode,
                ..
            } => switch_succ(d, body, *value, cases, *default, *mode),
            Terminator::Return(_) => {
                // the copy-out of an output or inout argument reads the whole local
                for (id, l) in body.locals.iter_enumerated() {
                    if matches!(l.dir, Some(ArgDir::Output | ArgDir::Inout))
                        && four(id)
                        && st[id.index()] != top[id.index()]
                    {
                        return false;
                    }
                }
                Vec::new()
            }
            t => t.successors(),
        };
        for s in succ {
            let merged = match &state[s.index()] {
                None => st.clone(),
                Some(o) => o.iter().zip(&st).map(|(a, b)| a & b).collect(),
            };
            if state[s.index()].as_ref() != Some(&merged) {
                state[s.index()] = Some(merged);
                work.push(s);
            }
        }
    }
    true
}

// ---- module variables: can the unit be redone? ----------------------------------------------------------------

/// Bits `[lo, lo + w)` of the module variable `v` that a place names exactly.
struct VBits {
    v: carc_ir::VarId,
    lo: u32,
    w: u32,
    ty: Option<carc_ir::TypeId>,
}

fn vbits(d: &Design, def: DefId, body: &Body, p: &Place) -> Result<VBits, Option<carc_ir::VarId>> {
    match p {
        Place::Var(v) => {
            let t = d.defs[def].vars[*v].ty;
            match d.types.bits_info(t) {
                Some(i) if !matches!(d.types.get(t), Type::Unpacked { .. }) => Ok(VBits {
                    v: *v,
                    lo: 0,
                    w: i.width,
                    ty: Some(t),
                }),
                _ => Err(Some(*v)),
            }
        }
        Place::Slice(b, lsb, w, _) => {
            let base = vbits(d, def, body, b)?;
            match const_of(body, *lsb) {
                Some(c) if c < 1 << 20 && base.lo + c as u32 + w <= base.lo + base.w => Ok(VBits {
                    v: base.v,
                    lo: base.lo + c as u32,
                    w: *w,
                    ty: None,
                }),
                _ => Err(Some(base.v)),
            }
        }
        Place::Index(b, i) => {
            let base = vbits(d, def, body, b)?;
            let (Some(t), Some(c)) = (base.ty, const_of(body, *i)) else {
                return Err(Some(base.v));
            };
            match d.types.get(t) {
                Type::Bits { view: None, .. } if c < u64::from(base.w) => Ok(VBits {
                    v: base.v,
                    lo: base.lo + c as u32,
                    w: 1,
                    ty: None,
                }),
                Type::Bits {
                    view: Some(PackedView::Array { range, elem }),
                    ..
                } => {
                    let ew = d.types.bits_info(*elem).map_or(0, |i| i.width);
                    let (lo, hi, desc) = if range.left >= range.right {
                        (i64::from(range.right), i64::from(range.left), true)
                    } else {
                        (i64::from(range.left), i64::from(range.right), false)
                    };
                    let c = c as i64;
                    if c < lo || c > hi || ew == 0 {
                        return Err(Some(base.v));
                    }
                    let k = if desc { c - lo } else { hi - c } as u32;
                    Ok(VBits {
                        v: base.v,
                        lo: base.lo + k * ew,
                        w: ew,
                        ty: Some(*elem),
                    })
                }
                _ => Err(Some(base.v)),
            }
        }
        Place::Field(b, k) => {
            let base = vbits(d, def, body, b)?;
            let Some(t) = base.ty else {
                return Err(Some(base.v));
            };
            match d.types.get(t) {
                Type::Bits {
                    view: Some(PackedView::Struct(fs) | PackedView::Union(fs)),
                    ..
                } => {
                    let f = &fs[*k as usize];
                    Ok(VBits {
                        v: base.v,
                        lo: base.lo + f.lsb,
                        w: d.types.bits_info(f.ty).map_or(0, |i| i.width),
                        ty: Some(f.ty),
                    })
                }
                _ => Err(Some(base.v)),
            }
        }
        _ => Err(None),
    }
}

/// A set of bit positions of one variable.
#[derive(Clone, PartialEq, Eq)]
struct BitSet(Vec<u64>);

impl BitSet {
    fn new(n: u32) -> BitSet {
        BitSet(vec![0; (n as usize).div_ceil(64).max(1)])
    }
    fn full(n: u32) -> BitSet {
        let mut b = BitSet::new(n);
        b.fill(0, n);
        b
    }
    fn fill(&mut self, lo: u32, w: u32) {
        for i in lo..lo + w {
            self.0[(i / 64) as usize] |= 1 << (i % 64);
        }
    }
    /// Is every bit of `[lo, lo + w)` that `stored` holds also in `self`?
    fn covers_stored(&self, stored: &BitSet, lo: u32, w: u32) -> bool {
        (lo..lo + w).all(|i| {
            let (k, b) = ((i / 64) as usize, i % 64);
            stored.0[k] >> b & 1 == 0 || self.0[k] >> b & 1 == 1
        })
    }
    fn and(&self, o: &BitSet) -> BitSet {
        BitSet(self.0.iter().zip(&o.0).map(|(a, b)| a & b).collect())
    }
}

/// Is every variable that `body` both stores to and reads stored (in the bits read) by the same run
/// before it is read, on every path (the unit can then be run again over its own partial result: the
/// reads see the second run's stores, never what the first one left)? `None` when so, else the name of
/// a variable that may be read before its store.
pub(super) fn vars_stored_before_read(d: &Design, def: DefId, body: &Body) -> Option<String> {
    use std::collections::{BTreeMap, BTreeSet};
    let root_of = |p: &Place| match p.root() {
        Some(Place::Var(x)) => Some(*x),
        _ => None,
    };
    let mut written: BTreeSet<carc_ir::VarId> = BTreeSet::new();
    let mut read: BTreeSet<carc_ir::VarId> = BTreeSet::new();
    for vd in body.values.iter() {
        match &vd.op {
            // (a non-blocking store changes no read of the run: the commit pass applies it later)
            Op::Write { place, kind, .. } if !matches!(kind, WriteKind::NonBlocking { .. }) => {
                written.extend(root_of(place))
            }
            Op::Read(p) => read.extend(root_of(p)),
            _ => {}
        }
    }
    let tracked: Vec<carc_ir::VarId> = written.intersection(&read).copied().collect();
    if tracked.is_empty() {
        return None;
    }
    let name = |v: carc_ir::VarId| d.defs[def].vars[v].name.as_str().to_string();
    let mut width: BTreeMap<carc_ir::VarId, u32> = BTreeMap::new();
    for v in &tracked {
        match d.types.bits_info(d.defs[def].vars[*v].ty) {
            Some(i) if !matches!(d.types.get(d.defs[def].vars[*v].ty), Type::Unpacked { .. }) => {
                width.insert(*v, i.width);
            }
            _ => return Some(name(*v)),
        }
    }
    // the bits of each tracked variable that some store of the body may write: bits no store names keep the
    // value the first run saw, so a read of them is the same in a second run
    let mut stored: BTreeMap<carc_ir::VarId, BitSet> =
        width.iter().map(|(v, w)| (*v, BitSet::new(*w))).collect();
    for vd in body.values.iter() {
        let Op::Write { place, kind, .. } = &vd.op else {
            continue;
        };
        if matches!(kind, WriteKind::NonBlocking { .. }) {
            continue;
        }
        match vbits(d, def, body, place) {
            Ok(bi) => {
                if let Some(s) = stored.get_mut(&bi.v) {
                    s.fill(bi.lo, bi.w);
                }
            }
            Err(Some(v)) => {
                if let Some(s) = stored.get_mut(&v) {
                    s.fill(0, width[&v]);
                }
            }
            Err(None) => {}
        }
    }
    type St = BTreeMap<carc_ir::VarId, BitSet>;
    let entry: St = width.iter().map(|(v, w)| (*v, BitSet::new(*w))).collect();
    let nb = body.blocks.len();
    let mut state: Vec<Option<St>> = vec![None; nb];
    state[body.entry.index()] = Some(entry);
    let mut work = vec![body.entry];
    let mut guard = 0usize;
    while let Some(b) = work.pop() {
        guard += 1;
        if guard > 200 * nb + 1000 {
            return Some("loop too deep".into());
        }
        let Some(mut st) = state[b.index()].clone() else {
            continue;
        };
        let blk = &body.blocks[b];
        for v in &blk.ops {
            match &body.values[*v].op {
                Op::Write {
                    place,
                    kind: WriteKind::Blocking,
                    ..
                } => {
                    if let Ok(bi) = vbits(d, def, body, place)
                        && let Some(s) = st.get_mut(&bi.v)
                    {
                        s.fill(bi.lo, bi.w);
                    }
                }
                Op::Read(place) => match vbits(d, def, body, place) {
                    Ok(bi) => {
                        if let Some(s) = st.get(&bi.v)
                            && !s.covers_stored(&stored[&bi.v], bi.lo, bi.w)
                        {
                            return Some(format!(
                                "{} (read of bits {}+{})",
                                name(bi.v),
                                bi.lo,
                                bi.w
                            ));
                        }
                    }
                    Err(Some(v)) => {
                        // a read at a run time position needs the whole variable stored
                        if let Some(s) = st.get(&v)
                            && !s.covers_stored(&stored[&v], 0, width[&v])
                        {
                            return Some(
                                format!(
                                    "{} (read at a position that is not constant: {:?})",
                                    name(v),
                                    place
                                )
                                .chars()
                                .take(200)
                                .collect(),
                            );
                        }
                    }
                    // a body local (re-initialised by every run) or another root, which the caller excludes
                    Err(None) => {}
                },
                _ => {}
            }
        }
        let succ: Vec<BlockId> = match &blk.term {
            Terminator::Switch {
                value,
                cases,
                default,
                mode,
                ..
            } => switch_succ(d, body, *value, cases, *default, *mode),
            t => t.successors(),
        };
        for s in succ {
            let merged = match &state[s.index()] {
                None => st.clone(),
                Some(o) => o.iter().map(|(v, a)| (*v, a.and(&st[v]))).collect(),
            };
            if state[s.index()].as_ref() != Some(&merged) {
                state[s.index()] = Some(merged);
                work.push(s);
            }
        }
    }
    let _ = BitSet::full;
    None
}
