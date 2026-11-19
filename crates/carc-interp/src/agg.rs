// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Queues, dynamic arrays and associative arrays: the `Op::Agg` intrinsics (LRM 7.8 - 7.12), the
//! `with` clause runner and `Op::Build`.

use crate::bitvec::BitVec;
use crate::interp::*;
use crate::sched::Outcome;
use crate::value::*;
use carc_ir::*;
use std::cell::RefCell;
use std::cmp::Ordering;
use std::rc::Rc;

type Res<T> = Result<T, String>;

/// A container's element/index view: `(index, element)` pairs in index order.
struct Items {
    list: Vec<(Value, Value)>,
}

fn int_value(n: usize) -> Value {
    Value::Bits(BitVec::from_i64(32, n as i64))
}

impl<'d> Interp<'d> {
    /// Run a `with` body to completion with `item`, `index` and the captured values.
    fn run_with(
        &mut self,
        fr: &Frame<'d>,
        body: &'d Body,
        item: &Value,
        index: &Value,
        caps: &[Value],
    ) -> Res<Value> {
        let nf = self.fresh_frame(fr.owner, fr.inst, body);
        {
            let mut l = nf.locals.borrow_mut();
            let given = [item, index].into_iter().chain(caps);
            for (k, v) in given.enumerate() {
                if let Some(p) = body.params.get(k) {
                    l[p.index()] = coerce(&self.d.types, body.locals[*p].ty, v.clone());
                }
            }
        }
        let mut frames = vec![nf];
        match self.exec(0, &mut frames)? {
            Outcome::Done(v) => Ok(v),
            Outcome::Suspended => Err("blocking construct in a `with` clause".into()),
        }
    }

    /// Signedness of the value a body returns.
    fn body_ret_signed(&self, body: &Body) -> bool {
        body.blocks
            .iter()
            .find_map(|b| match b.term {
                Terminator::Return(Some(v)) => self.d.types.bits_info(body.values[v].ty),
                _ => None,
            })
            .is_some_and(|i| i.signed)
    }

    fn elem_ty(&self, container: TypeId) -> Option<TypeId> {
        match self.d.types.get(container) {
            Type::Queue { elem, .. }
            | Type::Dynamic { elem }
            | Type::Assoc { elem, .. }
            | Type::Unpacked { elem, .. } => Some(*elem),
            _ => None,
        }
    }

    /// `(index, element)` list of a container value.
    fn items_of(&self, container: TypeId, v: &Value) -> Items {
        let list = match v {
            Value::Map(m) => m.entries.clone(),
            Value::Array(a) => {
                let r = match self.d.types.get(container) {
                    Type::Unpacked { range, .. } => Some(*range),
                    _ => None,
                };
                a.iter()
                    .enumerate()
                    .map(|(p, e)| {
                        let idx = match r {
                            Some(r) if r.left >= r.right => i64::from(r.left) - p as i64,
                            Some(r) => i64::from(r.left) + p as i64,
                            None => p as i64,
                        };
                        (Value::Bits(BitVec::from_i64(32, idx)), e.clone())
                    })
                    .collect()
            }
            _ => Vec::new(),
        };
        Items { list }
    }

    /// `AggOp::BoxElem`: the element at `target` becomes a box (kept, if it already is one) and the
    /// box is the result.
    fn box_elem(&mut self, fr: &Frame<'d>, vd: &ValueDef, target: &Place) -> Res<Value> {
        let env = fr.env();
        let Type::Class(cls) = self.d.types.get(vd.ty) else {
            return Err("element box of a non-class type".into());
        };
        let cls = *cls;
        let make = |inner: Value| {
            let o = Rc::new(Object {
                class: cls,
                fields: Rc::new(RefCell::new(vec![inner])),
                boxed: true,
                refs: std::cell::Cell::new(1),
            });
            Value::Handle(Some(o))
        };
        LIVE_BOXES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let ety = self.d.class_fields(cls).first().map(|f| f.1);
        let Some((loc, _)) = self.resolve(&env, target)? else {
            // an element that does not exist: the callee gets a box of its own
            let d = ety.map_or(Value::Void, |t| unknown_value(&self.d.types, t));
            return Ok(make(d));
        };
        let cur = match &loc.root {
            Root::Cell(c) => get_steps_in(&self.cells[*c].value, &loc.steps, false),
            Root::Local(rc, i) => get_steps_in(&rc.borrow()[*i], &loc.steps, false),
        };
        match cur {
            Some(Value::Handle(Some(o))) if o.boxed => {
                o.refs.set(o.refs.get() + 1);
                Ok(Value::Handle(Some(o)))
            }
            Some(v) => {
                let b = make(v);
                match &loc.root {
                    Root::Cell(c) => {
                        set_steps_in(&mut self.cells[*c].value, &loc.steps, b.clone(), true)
                    }
                    Root::Local(rc, i) => {
                        set_steps_in(&mut rc.borrow_mut()[*i], &loc.steps, b.clone(), true)
                    }
                }
                Ok(b)
            }
            None => {
                let d = ety.map_or(Value::Void, |t| unknown_value(&self.d.types, t));
                Ok(make(d))
            }
        }
    }

    /// `AggOp::UnboxElem`: the reference ends; the last one puts the value back in the container.
    fn unbox_elem(&mut self, fr: &Frame<'d>, target: &Place, args: &[ValueId]) -> Res<Value> {
        let env = fr.env();
        let Value::Handle(Some(b)) = &fr.vals[args[0].index()] else {
            return Ok(Value::Void);
        };
        let b = b.clone();
        let _ = LIVE_BOXES.fetch_update(
            std::sync::atomic::Ordering::Relaxed,
            std::sync::atomic::Ordering::Relaxed,
            |n| n.checked_sub(1),
        );
        b.refs.set(b.refs.get().saturating_sub(1));
        if b.refs.get() > 0 {
            return Ok(Value::Void);
        }
        let Some((loc, _)) = self.resolve(&env, target)? else {
            return Ok(Value::Void);
        };
        let root = match &loc.root {
            Root::Cell(c) => &mut self.cells[*c].value,
            Root::Local(rc, i) => {
                let mut l = rc.borrow_mut();
                if let Some(mut cont) = get_steps_in(&l[*i], &loc.steps, false)
                    && unbox_in(&mut cont, &b)
                {
                    set_steps_in(&mut l[*i], &loc.steps, cont, true);
                }
                return Ok(Value::Void);
            }
        };
        if let Some(mut cont) = get_steps_in(root, &loc.steps, false)
            && unbox_in(&mut cont, &b)
        {
            set_steps_in(root, &loc.steps, cont, true);
        }
        Ok(Value::Void)
    }

    /// Execute one aggregate intrinsic. `Ok(Value::Void)` for the statement forms.
    pub(crate) fn exec_agg(
        &mut self,
        fr: &Frame<'d>,
        vd: &ValueDef,
        op: AggOp,
        target: &Place,
        args: &[ValueId],
        with: Option<BodyId>,
    ) -> Res<Value> {
        let env = fr.env();
        match op {
            AggOp::BoxElem => return self.box_elem(fr, vd, target),
            AggOp::UnboxElem => return self.unbox_elem(fr, target, args),
            _ => {}
        }
        let types = &self.d.types;
        let resolved = self.resolve(&env, target)?;
        let Some((loc, pty)) = resolved else {
            // Unknown or out-of-range container place: reads see the nonexistent-element value.
            return Ok(unknown_value(types, vd.ty));
        };
        let PTy::T(cty) = pty else {
            return Err("aggregate method on an untyped place".into());
        };
        let ety = self
            .elem_ty(cty)
            .ok_or_else(|| "aggregate method on a non-array place".to_string())?;
        // A queue element of an associative array that does not exist yet starts out empty
        // (`all[k].push_back(x)` creates the entry).
        let cur = match self.get_loc(&loc) {
            Value::Void if std::env::var_os("CARC_NO_ASSOC_QUEUE_PUSH").is_none() => {
                unknown_value(types, cty)
            }
            v => v,
        };
        // While an element is held by a `ref` formal its box sits in the container: the methods that
        // reorder or resize the container keep the boxes, the others see the values.
        let cur = if boxes_live()
            && !matches!(
                op,
                AggOp::PushBack
                    | AggOp::PushFront
                    | AggOp::PopBack
                    | AggOp::PopFront
                    | AggOp::Insert
                    | AggOp::Delete
                    | AggOp::DeleteAll
                    | AggOp::Reverse
                    | AggOp::Shuffle
                    | AggOp::Size
                    | AggOp::Exists
                    | AggOp::FirstKey
                    | AggOp::LastKey
                    | AggOp::NextKey
                    | AggOp::PrevKey
            ) {
            unbox_deep(&cur)
        } else {
            cur
        };
        let is_assoc = matches!(types.get(cty), Type::Assoc { .. });
        let key_signed = match types.get(cty) {
            Type::Assoc { key: Some(k), .. } => types.bits_info(*k).is_some_and(|i| i.signed),
            _ => false,
        };
        let argv = |k: usize| fr.vals[args[k].index()].clone();
        let default_elem = unknown_value(types, ety);

        // Mutating helpers write the new value back through `store`.
        macro_rules! put {
            ($v:expr) => {{
                self.store(&loc, pty, $v, None);
                return Ok(Value::Void);
            }};
        }
        let seq_len = |v: &Value| match v {
            Value::Array(a) => a.len(),
            Value::Map(m) => m.len(),
            _ => 0,
        };
        let idx_of = |v: &Value, signed: bool| v.bits().ok().and_then(|b| b.to_i64(signed));

        match op {
            AggOp::Size => Ok(int_value(seq_len(&cur))),
            AggOp::PushBack | AggOp::PushFront => {
                let Value::Array(mut a) = cur else {
                    return Err("push on a non-queue".into());
                };
                let e = coerce(types, ety, argv(0));
                if op == AggOp::PushBack {
                    a.push(e);
                } else {
                    a.insert(0, e);
                }
                put!(Value::Array(a))
            }
            AggOp::PopBack | AggOp::PopFront => {
                let Value::Array(mut a) = cur else {
                    return Err("pop on a non-queue".into());
                };
                if a.is_empty() {
                    // LRM 7.10.2.4: the value of reading a nonexistent element.
                    return Ok(default_elem);
                }
                let e = if op == AggOp::PopBack {
                    a.pop().unwrap_or(Value::Void)
                } else {
                    a.remove(0)
                };
                self.store(&loc, pty, Value::Array(a), None);
                // the popped element leaves its box behind
                Ok(if boxes_live() { unbox_deep(&e) } else { e })
            }
            AggOp::Insert => {
                let Value::Array(mut a) = cur else {
                    return Err("insert on a non-queue".into());
                };
                let signed = types
                    .bits_info(env.body.values[args[0]].ty)
                    .is_some_and(|i| i.signed);
                match idx_of(&argv(0), signed) {
                    Some(i) if i >= 0 && i as usize <= a.len() => {
                        a.insert(i as usize, coerce(types, ety, argv(1)));
                        put!(Value::Array(a))
                    }
                    _ => Ok(Value::Void), // LRM 7.10.2.2: no effect
                }
            }
            AggOp::DeleteAll => put!(if is_assoc {
                Value::Map(Default::default())
            } else {
                Value::Array(Vec::new())
            }),
            AggOp::SetDefault => match cur {
                Value::Map(mut m) => {
                    m.default = Some(Box::new(coerce(types, ety, argv(0))));
                    put!(Value::Map(m));
                    Ok(Value::Void)
                }
                _ => Ok(Value::Void),
            },
            AggOp::Delete => match cur {
                Value::Map(mut m) => {
                    if let Ok(at) = map_find(&m, &self.key_arg(&env, cty, args[0]), key_signed) {
                        m.remove(at);
                        put!(Value::Map(m))
                    }
                    Ok(Value::Void)
                }
                Value::Array(mut a) => {
                    let signed = types
                        .bits_info(env.body.values[args[0]].ty)
                        .is_some_and(|i| i.signed);
                    match idx_of(&argv(0), signed) {
                        Some(i) if i >= 0 && (i as usize) < a.len() => {
                            a.remove(i as usize);
                            put!(Value::Array(a))
                        }
                        _ => Ok(Value::Void),
                    }
                }
                _ => Ok(Value::Void),
            },
            AggOp::Exists => {
                let hit = match &cur {
                    Value::Map(m) => {
                        let k = self.key_arg(&env, cty, args[0]);
                        !matches!(&k, Value::Bits(b) if b.has_unknown())
                            && map_find(m, &k, key_signed).is_ok()
                    }
                    Value::Array(a) => {
                        let signed = types
                            .bits_info(env.body.values[args[0]].ty)
                            .is_some_and(|i| i.signed);
                        idx_of(&argv(0), signed).is_some_and(|i| i >= 0 && (i as usize) < a.len())
                    }
                    _ => false,
                };
                Ok(coerce(
                    types,
                    vd.ty,
                    Value::Bits(BitVec::from_u64(1, u64::from(hit))),
                ))
            }
            AggOp::FirstKey | AggOp::LastKey | AggOp::NextKey | AggOp::PrevKey => {
                let Value::Map(m) = &cur else {
                    return Err("key traversal of a non-associative array".into());
                };
                let k = self.key_arg(&env, cty, args[0]);
                let pick = match op {
                    AggOp::FirstKey => m.first(),
                    AggOp::LastKey => m.last(),
                    AggOp::NextKey => {
                        let at = match map_find(m, &k, key_signed) {
                            Ok(i) => i + 1,
                            Err(i) => i,
                        };
                        m.get(at)
                    }
                    _ => {
                        let at = match map_find(m, &k, key_signed) {
                            Ok(i) | Err(i) => i,
                        };
                        at.checked_sub(1).and_then(|i| m.get(i))
                    }
                };
                Ok(pick.map_or(k, |e| e.0.clone()))
            }
            AggOp::Slice => {
                let Value::Array(a) = &cur else {
                    return Err("slice of a non-queue".into());
                };
                let s0 = types
                    .bits_info(env.body.values[args[0]].ty)
                    .is_some_and(|i| i.signed);
                let s1 = types
                    .bits_info(env.body.values[args[1]].ty)
                    .is_some_and(|i| i.signed);
                // LRM 7.10.1: x/z bounds or a > b give the empty queue; a < 0 acts as 0 and
                // b > $ as $.
                let out = match (idx_of(&argv(0), s0), idx_of(&argv(1), s1)) {
                    (Some(lo), Some(hi)) if lo <= hi => {
                        let lo = lo.max(0);
                        let hi = hi.min(a.len() as i64 - 1);
                        if lo > hi {
                            Vec::new()
                        } else {
                            a[lo as usize..=hi as usize].to_vec()
                        }
                    }
                    _ => Vec::new(),
                };
                Ok(coerce(types, vd.ty, Value::Array(out)))
            }
            AggOp::Reverse | AggOp::Shuffle => {
                let Value::Array(mut a) = cur else {
                    return Err("ordering method on a non-array".into());
                };
                if op == AggOp::Reverse {
                    a.reverse();
                } else {
                    for i in (1..a.len()).rev() {
                        let j = self.ctx.urandom_range_i(i as u32, 0) as usize;
                        a.swap(i, j);
                    }
                }
                put!(Value::Array(a))
            }
            _ => {
                // Methods with a `with` clause or element-wise semantics.
                let caps: Vec<Value> = args.iter().map(|a| fr.vals[a.index()].clone()).collect();
                let wbody = with.map(|b| self.body_of(fr.owner, b));
                let elem_signed = types.bits_info(ety).is_some_and(|i| i.signed);
                let signed = wbody.map_or(elem_signed, |b| self.body_ret_signed(b));
                let items = self.items_of(cty, &cur);
                let mut keys = Vec::with_capacity(items.list.len());
                for (i, e) in &items.list {
                    keys.push(match wbody {
                        Some(b) => self.run_with(fr, b, e, i, &caps)?,
                        None => e.clone(),
                    });
                }
                let truth = |v: &Value| v.bits().is_ok_and(|b| b.is_nonzero_known());
                let n = items.list.len();
                let pick = |ix: &[usize], want_index: bool| -> Value {
                    let v: Vec<Value> = ix
                        .iter()
                        .map(|&i| {
                            if want_index {
                                items.list[i].0.clone()
                            } else {
                                items.list[i].1.clone()
                            }
                        })
                        .collect();
                    Value::Array(v)
                };
                let out = match op {
                    AggOp::Find | AggOp::FindIndex => {
                        let ix: Vec<usize> = (0..n).filter(|&i| truth(&keys[i])).collect();
                        pick(&ix, op == AggOp::FindIndex)
                    }
                    AggOp::FindFirst | AggOp::FindFirstIndex => {
                        let ix: Vec<usize> =
                            (0..n).find(|&i| truth(&keys[i])).into_iter().collect();
                        pick(&ix, op == AggOp::FindFirstIndex)
                    }
                    AggOp::FindLast | AggOp::FindLastIndex => {
                        let ix: Vec<usize> = (0..n)
                            .rev()
                            .find(|&i| truth(&keys[i]))
                            .into_iter()
                            .collect();
                        pick(&ix, op == AggOp::FindLastIndex)
                    }
                    AggOp::Min | AggOp::Max => {
                        let mut best: Option<usize> = None;
                        for i in 0..n {
                            best = match best {
                                None => Some(i),
                                Some(b) => {
                                    let c = cmp_keys(&keys[i], &keys[b], signed);
                                    let better = if op == AggOp::Min {
                                        c == Ordering::Less
                                    } else {
                                        c == Ordering::Greater
                                    };
                                    Some(if better { i } else { b })
                                }
                            };
                        }
                        pick(&best.into_iter().collect::<Vec<_>>(), false)
                    }
                    AggOp::Unique | AggOp::UniqueIndex => {
                        let mut seen: Vec<usize> = Vec::new();
                        for i in 0..n {
                            if !seen
                                .iter()
                                .any(|&j| cmp_keys(&keys[i], &keys[j], signed) == Ordering::Equal)
                            {
                                seen.push(i);
                            }
                        }
                        pick(&seen, op == AggOp::UniqueIndex)
                    }
                    AggOp::Sum | AggOp::Product | AggOp::And | AggOp::Or | AggOp::Xor => {
                        let w = types.bits_info(vd.ty).map_or(32, |i| i.width);
                        let mut acc: Option<BitVec> = None;
                        for k in &keys {
                            let b = k.bits()?.resize(w);
                            acc = Some(match (acc, op) {
                                (None, _) => b,
                                (Some(a), AggOp::Sum) => a.add(&b),
                                (Some(a), AggOp::Product) => a.mul(&b),
                                (Some(a), AggOp::And) => a.and(&b),
                                (Some(a), AggOp::Or) => a.or(&b),
                                (Some(a), _) => a.xor(&b),
                            });
                        }
                        // Verilator returns 0 for every reduction of an empty array.
                        return Ok(Value::Bits(acc.unwrap_or_else(|| BitVec::zero(w))));
                    }
                    AggOp::Sort | AggOp::Rsort => {
                        let mut order: Vec<usize> = (0..n).collect();
                        order.sort_by(|&a, &b| {
                            let c = cmp_keys(&keys[a], &keys[b], signed);
                            if op == AggOp::Sort { c } else { c.reverse() }
                        });
                        let Value::Array(a) = &cur else {
                            return Err("sort of a non-array".into());
                        };
                        put!(Value::Array(
                            order.into_iter().map(|i| a[i].clone()).collect()
                        ))
                    }
                    AggOp::Map => {
                        if is_assoc {
                            Value::Map(
                                items
                                    .list
                                    .iter()
                                    .zip(keys)
                                    .map(|((k, _), v)| (k.clone(), v))
                                    .collect(),
                            )
                        } else {
                            Value::Array(keys)
                        }
                    }
                    other => return Err(format!("unsupported aggregate method {other:?}")),
                };
                Ok(coerce(types, vd.ty, out))
            }
        }
    }

    /// The assoc key argument coerced to the key type (strings pass through).
    fn key_arg(&self, env: &Env, cty: TypeId, a: ValueId) -> Value {
        let v = env.vals[a.index()].clone();
        match (self.d.types.get(cty), v) {
            (Type::Assoc { key: Some(k), .. }, Value::Bits(b)) => {
                coerce(&self.d.types, *k, Value::Bits(b))
            }
            (_, v) => v,
        }
    }

    /// `Op::Build`: queue / dynamic-array literal or concatenation.
    pub(crate) fn exec_build(
        &self,
        fr: &Frame<'d>,
        vd: &ValueDef,
        items: &[(ValueId, bool)],
    ) -> Value {
        let types = &self.d.types;
        let ety = self.elem_ty(vd.ty);
        let mut out = Vec::new();
        for (v, spread) in items {
            let val = &fr.vals[v.index()];
            match (spread, val) {
                (true, Value::Array(a)) => out.extend(a.iter().cloned()),
                (_, v) => out.push(v.clone()),
            }
        }
        if let Some(e) = ety {
            for v in &mut out {
                *v = coerce(types, e, std::mem::replace(v, Value::Void));
            }
        }
        coerce(types, vd.ty, Value::Array(out))
    }
}
