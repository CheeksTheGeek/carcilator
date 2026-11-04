// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Well-formedness checks: ids, SSA dominance, operand types, places, control flow.

use crate::body::*;
use crate::design::*;
use crate::index::{Idx, IndexVec};
use crate::infer;
use crate::ops::*;
use crate::place::*;
use crate::types::*;

/// Check a whole design. Returns every problem found.
/// Fixed-size unpacked arrays of the same length whose elements are equivalent (LRM 6.22.2):
/// assignable to each other position by position whatever their index ranges (`[3:1]` to
/// `[0:2]`); slang inserts no conversion between them.
pub fn unpacked_equiv(types: &TypeTable, a: TypeId, b: TypeId) -> bool {
    if a == b {
        return true;
    }
    match (types.get(a), types.get(b)) {
        (
            Type::Unpacked {
                elem: ea,
                range: ra,
            },
            Type::Unpacked {
                elem: eb,
                range: rb,
            },
        ) => ra.len() == rb.len() && unpacked_equiv(types, *ea, *eb),
        _ => match (types.bits_info(a), types.bits_info(b)) {
            (Some(x), Some(y)) => x.width == y.width && x.four_state == y.four_state,
            _ => false,
        },
    }
}

pub fn verify(d: &Design) -> Result<(), Vec<String>> {
    let mut errs = Vec::new();
    for (id, df) in d.defs.iter_enumerated() {
        let sc = Scope {
            d,
            name: format!("{id} ({})", df.name),
            vars: &df.vars,
            funcs: &df.funcs,
            bodies: &df.bodies,
            def: Some(id),
        };
        sc.verify(&mut errs);
        for (pid, _) in &df.drives {
            if !df.procs.contains(*pid) || df.procs[*pid].kind != ProcKind::ContAssign {
                errs.push(format!(
                    "{} {pid}: drive strength on a process that is not a continuous assignment",
                    sc.name
                ));
            }
        }
        for (pid, p) in df.procs.iter_enumerated() {
            if !df.bodies.contains(p.body) {
                errs.push(format!("{} {pid}: body {} does not exist", sc.name, p.body));
            }
            if let Sensitivity::Explicit(e) = &p.sens {
                for t in &e.terms {
                    if let Err(m) = sc.place_ty(None, &t.place) {
                        errs.push(format!("{} {pid}: sensitivity: {m}", sc.name));
                    }
                    if let Some(b) = t.iff
                        && !df.bodies.contains(b)
                    {
                        errs.push(format!("{} {pid}: iff body {b} does not exist", sc.name));
                    }
                }
            }
        }
    }
    for (id, p) in d.packages.iter_enumerated() {
        let sc = Scope {
            d,
            name: format!("{id} ({})", p.name),
            vars: &p.vars,
            funcs: &p.funcs,
            bodies: &p.bodies,
            def: None,
        };
        sc.verify(&mut errs);
    }
    let no_vars = IndexVec::new();
    for (id, c) in d.classes.iter_enumerated() {
        if let Some(b) = c.base
            && (!d.classes.contains(b) || d.class_derives(b, id))
        {
            errs.push(format!("{id}: base class {b} is missing or cyclic"));
        }
        for (i, (k, f)) in c.vtable.iter().enumerate() {
            if d.classes.get(*k).is_none_or(|k| !k.funcs.contains(*f)) {
                errs.push(format!("{id}: vtable slot {i} names a missing method"));
            }
        }
        if let Some(k) = c.ctor
            && !c.funcs.contains(k)
        {
            errs.push(format!("{id}: constructor {k} does not exist"));
        }
        for (i, b) in &c.static_inits {
            if *i as usize >= c.statics.len() || !c.bodies.contains(*b) {
                errs.push(format!("{id}: bad static initialiser for static#{i}"));
            }
        }
        let sc = Scope {
            d,
            name: format!("{id} ({})", c.name),
            vars: &no_vars,
            funcs: &c.funcs,
            bodies: &c.bodies,
            def: None,
        };
        sc.verify(&mut errs);
    }
    for (id, inst) in d.insts.iter_enumerated() {
        if !d.defs.contains(inst.def) {
            errs.push(format!("{id}: definition {} does not exist", inst.def));
            continue;
        }
        if let Some(p) = inst.parent {
            if !d.insts.contains(p) {
                errs.push(format!("{id}: parent {p} does not exist"));
            } else if !d.insts[p].children.contains(&id) {
                errs.push(format!("{id}: parent {p} does not list it as a child"));
            }
        } else if !d.tops.contains(&id) {
            errs.push(format!("{id}: has no parent and is not a top"));
        }
        for &c in &inst.children {
            if !d.insts.contains(c) || d.insts[c].parent != Some(id) {
                errs.push(format!("{id}: child {c} does not name it as parent"));
            }
        }
        let def = &d.defs[inst.def];
        for pb in &inst.ports {
            let (port, ok) = match pb {
                PortBinding::Connect { port, conn } => {
                    let parent_bodies = inst.parent.map(|p| &d.defs[d.insts[p].def].bodies);
                    let ok = parent_bodies.is_some_and(|b| b.contains(*conn));
                    if !ok {
                        errs.push(format!(
                            "{id}: connection body {conn} not in the parent definition"
                        ));
                    }
                    (*port, true)
                }
                PortBinding::Alias { port, .. } | PortBinding::Unconnected { port } => {
                    (*port, true)
                }
            };
            if ok && !def.vars.contains(port) {
                errs.push(format!(
                    "{id}: port {port} is not a variable of {}",
                    inst.def
                ));
            }
        }
    }
    for &t in &d.tops {
        if !d.insts.contains(t) {
            errs.push(format!("top {t} does not exist"));
        }
    }
    if errs.is_empty() { Ok(()) } else { Err(errs) }
}

struct Scope<'a> {
    d: &'a Design,
    name: String,
    vars: &'a IndexVec<VarId, Var>,
    funcs: &'a IndexVec<FuncId, Func>,
    bodies: &'a IndexVec<BodyId, Body>,
    def: Option<DefId>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum PTy {
    Ty(TypeId),
    Bits(BitsInfo),
    Unknown,
}

impl Scope<'_> {
    fn verify(&self, errs: &mut Vec<String>) {
        for (vid, v) in self.vars.iter_enumerated() {
            if !self.d.types.contains(v.ty) {
                errs.push(format!("{} {vid}: type {} does not exist", self.name, v.ty));
            }
            if let Some(b) = v.init
                && !self.bodies.contains(b)
            {
                errs.push(format!("{} {vid}: init body {b} does not exist", self.name));
            }
        }
        for (fid, f) in self.funcs.iter_enumerated() {
            if !self.bodies.contains(f.body) {
                errs.push(format!(
                    "{} {fid}: body {} does not exist",
                    self.name, f.body
                ));
            }
        }
        // Which function (if any) a body belongs to, for Return checking.
        for (bid, body) in self.bodies.iter_enumerated() {
            let func = self.funcs.iter().find(|f| f.body == bid);
            self.verify_body(bid, body, func, errs);
        }
    }

    fn place_ty(&self, body: Option<&Body>, p: &Place) -> Result<PTy, String> {
        let types = &self.d.types;
        match p {
            Place::Var(v) => self
                .vars
                .get(*v)
                .map(|v| PTy::Ty(v.ty))
                .ok_or_else(|| format!("variable {v} does not exist")),
            Place::Local(l) => body
                .and_then(|b| b.locals.get(*l))
                .map(|l| PTy::Ty(l.ty))
                .ok_or_else(|| format!("local {l} does not exist")),
            Place::Pkg(pk, v) => self
                .d
                .packages
                .get(*pk)
                .and_then(|p| p.vars.get(*v))
                .map(|v| PTy::Ty(v.ty))
                .ok_or_else(|| format!("package variable {pk}.{v} does not exist")),
            Place::Hier(h, v) => {
                // Resolve through the first instance of this definition, if there is one.
                let Some(def) = self.def else {
                    return Ok(PTy::Unknown);
                };
                let Some((iid, _)) = self.d.insts.iter_enumerated().find(|(_, i)| i.def == def)
                else {
                    return Ok(PTy::Unknown);
                };
                match self.resolve_hier(iid, h) {
                    Some(target) => self.d.defs[self.d.insts[target].def]
                        .vars
                        .get(*v)
                        .map(|v| PTy::Ty(v.ty))
                        .ok_or_else(|| format!("hierarchical variable {v} does not exist")),
                    None => Err("hierarchical path does not resolve".to_string()),
                }
            }
            Place::ClassField(h, f) => {
                let ty = body.and_then(|b| b.values.get(*h)).map(|v| v.ty);
                match ty.map(|t| types.get(t)) {
                    Some(Type::Class(c)) if self.d.classes.contains(*c) => self
                        .d
                        .class_fields(*c)
                        .get(f.index())
                        .map(|(_, t)| PTy::Ty(*t))
                        .ok_or_else(|| format!("class {c} has no field {f}")),
                    Some(other) => Err(format!("class field of a non-class handle ({other:?})")),
                    None => Ok(PTy::Unknown),
                }
            }
            Place::ClassStatic(c, i) => self
                .d
                .classes
                .get(*c)
                .and_then(|c| c.statics.get(*i as usize))
                .map(|(_, t)| PTy::Ty(*t))
                .ok_or_else(|| format!("class {c} has no static #{i}")),
            Place::Index(b, i) => {
                let _ = i;
                let bt = self.place_ty(body, b)?;
                match bt {
                    PTy::Unknown => Ok(PTy::Unknown),
                    PTy::Bits(info) => Ok(PTy::Bits(BitsInfo {
                        width: 1,
                        signed: false,
                        four_state: info.four_state,
                    })),
                    PTy::Ty(t) => match types.get(t) {
                        Type::Unpacked { elem, .. }
                        | Type::Dynamic { elem }
                        | Type::Queue { elem, .. }
                        | Type::Assoc { elem, .. } => Ok(PTy::Ty(*elem)),
                        Type::Bits {
                            view: Some(PackedView::Array { elem, .. }),
                            ..
                        } => Ok(PTy::Ty(*elem)),
                        Type::Bits { four_state, .. } => Ok(PTy::Bits(BitsInfo {
                            width: 1,
                            signed: false,
                            four_state: *four_state,
                        })),
                        Type::String => Ok(PTy::Bits(BitsInfo {
                            width: 8,
                            signed: false,
                            four_state: false,
                        })),
                        other => Err(format!("cannot index a {other:?}")),
                    },
                }
            }
            Place::Slice(b, _, w, _) => {
                let bt = self.place_ty(body, b)?;
                let fs = match bt {
                    PTy::Unknown => return Ok(PTy::Unknown),
                    PTy::Bits(i) => i.four_state,
                    PTy::Ty(t) => match types.bits_info(t) {
                        Some(i) => i.four_state,
                        None => return Err("part-select of a non bit-vector".to_string()),
                    },
                };
                Ok(PTy::Bits(BitsInfo {
                    width: *w,
                    signed: false,
                    four_state: fs,
                }))
            }
            Place::Field(b, idx) => {
                let bt = self.place_ty(body, b)?;
                match bt {
                    PTy::Unknown => Ok(PTy::Unknown),
                    PTy::Bits(_) => Err("field of a bit-vector part-select".to_string()),
                    PTy::Ty(t) => match types.get(t) {
                        Type::Struct { fields } | Type::Union { fields } => fields
                            .get(*idx as usize)
                            .map(|f| PTy::Ty(f.1))
                            .ok_or_else(|| format!("field #{idx} out of range")),
                        Type::Bits {
                            view: Some(PackedView::Struct(fs) | PackedView::Union(fs)),
                            ..
                        } => fs
                            .get(*idx as usize)
                            .map(|f| PTy::Ty(f.ty))
                            .ok_or_else(|| format!("field #{idx} out of range")),
                        other => Err(format!("cannot take a field of {other:?}")),
                    },
                }
            }
            Place::Concat(ps) => {
                let mut w = 0;
                let mut fs = false;
                for p in ps {
                    match self.place_ty(body, p)? {
                        PTy::Unknown => return Ok(PTy::Unknown),
                        PTy::Bits(i) => {
                            w += i.width;
                            fs |= i.four_state;
                        }
                        PTy::Ty(t) => match types.bits_info(t) {
                            Some(i) => {
                                w += i.width;
                                fs |= i.four_state;
                            }
                            None => return Err("concatenation of a non bit-vector place".into()),
                        },
                    }
                }
                Ok(PTy::Bits(BitsInfo {
                    width: w,
                    signed: false,
                    four_state: fs,
                }))
            }
        }
    }

    fn resolve_hier(&self, from: InstId, h: &HierPath) -> Option<InstId> {
        let mut cur = match h.root {
            HierRoot::Up(n) => {
                let mut c = from;
                for _ in 0..n {
                    c = self.d.insts[c].parent?;
                }
                c
            }
            HierRoot::Top(n) => *self.d.tops.get(n as usize)?,
        };
        for &s in &h.steps {
            cur = *self.d.insts[cur].children.get(s as usize)?;
        }
        Some(cur)
    }

    fn shape_of(&self, t: TypeId) -> Option<BitsInfo> {
        self.d.types.bits_info(t)
    }

    fn verify_body(&self, bid: BodyId, body: &Body, func: Option<&Func>, errs: &mut Vec<String>) {
        let name = format!("{} {bid}", self.name);
        let mut err = |loc: String, m: String| errs.push(format!("{name} {loc}: {m}"));

        if !body.blocks.contains(body.entry) {
            err(
                "".into(),
                format!("entry block {} does not exist", body.entry),
            );
            return;
        }
        // Placement of values.
        let nvals = body.values.len();
        let mut placed: Vec<Option<(BlockId, usize)>> = vec![None; nvals];
        for (bi, blk) in body.blocks.iter_enumerated() {
            for (i, &v) in blk.ops.iter().enumerate() {
                if v.index() >= nvals {
                    err(bi.to_string(), format!("op {v} does not exist"));
                    continue;
                }
                if placed[v.index()].is_some() {
                    err(bi.to_string(), format!("{v} is placed more than once"));
                }
                placed[v.index()] = Some((bi, i));
            }
        }
        for (v, p) in placed.iter().enumerate() {
            if p.is_none() {
                err(format!("%{v}"), "value is not placed in any block".into());
            }
        }
        // Targets.
        let mut ok_targets = true;
        for (bi, blk) in body.blocks.iter_enumerated() {
            for s in blk.term.successors() {
                if !body.blocks.contains(s) {
                    err(
                        bi.to_string(),
                        format!("terminator targets missing block {s}"),
                    );
                    ok_targets = false;
                }
            }
        }
        if !ok_targets {
            return;
        }
        // Dominators (Cooper-Harvey-Kennedy).
        let nb = body.blocks.len();
        let mut rpo: Vec<BlockId> = Vec::new();
        let mut seen = vec![false; nb];
        // Iterative post-order DFS.
        let mut stack: Vec<(BlockId, usize)> = vec![(body.entry, 0)];
        seen[body.entry.index()] = true;
        while let Some(&mut (b, ref mut i)) = stack.last_mut() {
            let succ = body.blocks[b].term.successors();
            if *i < succ.len() {
                let s = succ[*i];
                *i += 1;
                if !seen[s.index()] {
                    seen[s.index()] = true;
                    stack.push((s, 0));
                }
            } else {
                rpo.push(b);
                stack.pop();
            }
        }
        rpo.reverse();
        let mut order = vec![usize::MAX; nb];
        for (i, b) in rpo.iter().enumerate() {
            order[b.index()] = i;
        }
        let mut preds: Vec<Vec<BlockId>> = vec![vec![]; nb];
        for &b in &rpo {
            for s in body.blocks[b].term.successors() {
                preds[s.index()].push(b);
            }
        }
        let mut idom: Vec<Option<BlockId>> = vec![None; nb];
        idom[body.entry.index()] = Some(body.entry);
        let mut changed = true;
        while changed {
            changed = false;
            for &b in rpo.iter().skip(1) {
                let mut new: Option<BlockId> = None;
                for &p in &preds[b.index()] {
                    if idom[p.index()].is_none() {
                        continue;
                    }
                    new = Some(match new {
                        None => p,
                        Some(cur) => {
                            let (mut a, mut c) = (cur, p);
                            while a != c {
                                while order[a.index()] > order[c.index()] {
                                    a = idom[a.index()].unwrap();
                                }
                                while order[c.index()] > order[a.index()] {
                                    c = idom[c.index()].unwrap();
                                }
                            }
                            a
                        }
                    });
                }
                if new != idom[b.index()] {
                    idom[b.index()] = new;
                    changed = true;
                }
            }
        }
        let dominates = |a: BlockId, mut b: BlockId| -> bool {
            loop {
                if a == b {
                    return true;
                }
                match idom[b.index()] {
                    Some(p) if p != b => b = p,
                    _ => return false,
                }
            }
        };

        for (bi, blk) in body.blocks.iter_enumerated() {
            if order[bi.index()] == usize::MAX {
                continue; // unreachable block: structure only
            }
            let check_use = |v: ValueId, at: usize, what: String, errs: &mut Vec<String>| {
                if v.index() >= nvals {
                    errs.push(format!("{name} {bi} {what}: operand {v} does not exist"));
                    return;
                }
                match placed[v.index()] {
                    None => {}
                    Some((db, di)) => {
                        let ok = if db == bi { di < at } else { dominates(db, bi) };
                        if !ok {
                            errs.push(format!(
                                "{name} {bi} {what}: use of {v} before its definition (defined in {db})"
                            ));
                        }
                    }
                }
                if let Some(vd) = body.values.get(v)
                    && matches!(self.d.types.get(vd.ty), Type::Void)
                {
                    errs.push(format!("{name} {bi} {what}: operand {v} has void type"));
                }
            };
            for (i, &v) in blk.ops.iter().enumerate() {
                if v.index() >= nvals {
                    continue;
                }
                let vd = &body.values[v];
                let mut ops = Vec::new();
                vd.op.operands(&mut |o| ops.push(o));
                for o in ops {
                    check_use(o, i, v.to_string(), errs);
                }
                self.check_op(&name, bi, v, vd, body, errs);
            }
            let mut tops = Vec::new();
            blk.term.operands(&mut |o| tops.push(o));
            for o in tops {
                check_use(o, blk.ops.len(), "terminator".into(), errs);
            }
            self.check_term(&name, bi, &blk.term, body, func, errs);
        }
    }

    fn check_term(
        &self,
        name: &str,
        bi: BlockId,
        t: &Terminator,
        body: &Body,
        func: Option<&Func>,
        errs: &mut Vec<String>,
    ) {
        let vty = |v: ValueId| body.values.get(v).map(|d| d.ty);
        let mut e = |m: String| errs.push(format!("{name} {bi} terminator: {m}"));
        let need_bits = |v: ValueId, what: &str, e: &mut dyn FnMut(String)| {
            if let Some(t) = vty(v)
                && !self.d.types.is_bits(t)
            {
                e(format!("{what} {v} must be a bit-vector"));
            }
        };
        match t {
            Terminator::Branch { cond, .. } | Terminator::Assert { cond, .. } => {
                need_bits(*cond, "condition", &mut e)
            }
            Terminator::Switch { value, cases, .. } => {
                need_bits(*value, "switch value", &mut e);
                for (l, _) in cases {
                    for it in &l.items {
                        match it {
                            CaseItem::Value(v) => need_bits(*v, "case item", &mut e),
                            CaseItem::Range(a, b) => {
                                need_bits(*a, "case range", &mut e);
                                need_bits(*b, "case range", &mut e);
                            }
                        }
                    }
                }
            }
            // A real amount is in time units, scaled to ticks by the consumer before rounding.
            Terminator::Delay { amount, .. } => {
                if let Some(t) = vty(*amount)
                    && !self.d.types.is_bits(t)
                    && !matches!(self.d.types.get(t), Type::Real(_))
                {
                    e(format!("delay {amount} must be a bit-vector or a real"));
                }
            }
            Terminator::WaitCond { cond_body, .. } => {
                if !self.bodies.contains(*cond_body) {
                    e(format!("condition body {cond_body} does not exist"));
                }
            }
            Terminator::Wait { event, .. } => {
                for term in &event.terms {
                    if let Err(m) = self.place_ty(Some(body), &term.place) {
                        e(format!("event place: {m}"));
                    }
                    if let Some(b) = term.iff
                        && !self.bodies.contains(b)
                    {
                        e(format!("iff body {b} does not exist"));
                    }
                }
            }
            Terminator::Return(v) => {
                if let Some(f) = func {
                    let ret_void = matches!(self.d.types.get(f.ret), Type::Void);
                    match (v, ret_void) {
                        (Some(_), true) => e("void function returns a value".into()),
                        (None, false) if f.kind == FuncKind::Function => {
                            e("non-void function returns no value".into())
                        }
                        (Some(v), false) => {
                            if let (Some(a), Some(b)) =
                                (vty(*v).and_then(|t| self.shape_of(t)), self.shape_of(f.ret))
                                && a.width != b.width
                            {
                                e(format!("return width {} != declared {}", a.width, b.width));
                            }
                        }
                        _ => {}
                    }
                }
            }
            Terminator::Fork { branches, .. } if branches.is_empty() => {
                e("fork without branches".into())
            }
            _ => {}
        }
    }

    fn check_op(
        &self,
        name: &str,
        bi: BlockId,
        v: ValueId,
        vd: &ValueDef,
        body: &Body,
        errs: &mut Vec<String>,
    ) {
        let types = &self.d.types;
        let mut e = |m: String| errs.push(format!("{name} {bi} {v}: {m}"));
        if !types.contains(vd.ty) {
            e(format!("type {} does not exist", vd.ty));
            return;
        }
        let info = |x: ValueId| body.values.get(x).and_then(|d| types.bits_info(d.ty));
        let res = types.bits_info(vd.ty);
        macro_rules! bits2 {
            ($a:expr, $b:expr) => {{
                match (info($a), info($b)) {
                    (Some(a), Some(b)) => (a, b),
                    _ => {
                        e("operands must be bit-vectors".into());
                        return;
                    }
                }
            }};
        }
        macro_rules! bits1 {
            ($a:expr) => {{
                match info($a) {
                    Some(a) => a,
                    None => {
                        e("operand must be a bit-vector".into());
                        return;
                    }
                }
            }};
        }
        let want = |expect: BitsInfo, e: &mut dyn FnMut(String)| match res {
            Some(r) if r == expect => {}
            Some(r) => e(format!(
                "result type {r:?} but the operands imply {expect:?}"
            )),
            None => e("result must be a bit-vector".into()),
        };
        match &vd.op {
            Op::Const(c) => match (c, types.get(vd.ty)) {
                (Const::Bits(b), _) => match res {
                    Some(r) if r.width == b.width => {}
                    _ => e("constant width does not match its type".into()),
                },
                (Const::Real(_), Type::Real(_)) => {}
                (Const::Str(_), Type::String) => {}
                (Const::Null, Type::Null | Type::Class(_) | Type::Chandle) => {}
                (Const::Aggregate(_), _) => {}
                (c, t) => e(format!("constant {c:?} does not fit type {t:?}")),
            },
            Op::Read(p) => match self.place_ty(Some(body), p) {
                Err(m) => e(m),
                Ok(PTy::Ty(t)) => {
                    if t != vd.ty && !(types.is_bits(t) && types.is_bits(vd.ty)) {
                        e(format!("reads {t} but is typed {}", vd.ty));
                    } else if let (Some(a), Some(b)) = (types.bits_info(t), res)
                        && a.width != b.width
                    {
                        e(format!(
                            "reads {} bits but is typed {} bits",
                            a.width, b.width
                        ));
                    }
                }
                Ok(PTy::Bits(b)) => match res {
                    Some(r) if r.width == b.width => {}
                    _ => e("part-select width does not match the result type".into()),
                },
                Ok(PTy::Unknown) => {}
            },
            Op::Write { place, value, kind } => {
                let pt = self.place_ty(Some(body), place);
                match pt {
                    Err(m) => e(m),
                    Ok(pt) => {
                        let vt = body.values.get(*value).map(|d| d.ty);
                        if let (Some(vt), false) = (vt, matches!(kind, WriteKind::Release)) {
                            match pt {
                                PTy::Ty(t) => {
                                    if t != vt {
                                        match (types.bits_info(t), types.bits_info(vt)) {
                                            (Some(a), Some(b)) if a.width == b.width => {}
                                            (Some(_), Some(_)) => {
                                                e("write width differs from place width"
                                                    .to_string())
                                            }
                                            _ if unpacked_equiv(types, t, vt) => {}
                                            _ => e(format!("writes {vt} into a place of type {t}")),
                                        }
                                    }
                                }
                                PTy::Bits(b) => match types.bits_info(vt) {
                                    Some(x) if x.width == b.width => {}
                                    _ => e("write width differs from place width".into()),
                                },
                                PTy::Unknown => {}
                            }
                        }
                    }
                }
                if let WriteKind::NonBlocking { delay: Some(d) } = kind
                    && info(*d).is_none()
                    && !matches!(
                        body.values.get(*d).map(|v| types.get(v.ty)),
                        Some(Type::Real(_))
                    )
                {
                    e("delay must be a bit-vector or a real".into());
                }
                if !matches!(types.get(vd.ty), Type::Void) {
                    e("a write must have void type".into());
                }
            }
            Op::Un(op, a) => {
                let a = bits1!(*a);
                want(infer::un_shape(*op, a), &mut e);
            }
            Op::Bin(op, a, b) => {
                let (ia, ib) = bits2!(*a, *b);
                if (op.is_arith_or_bitwise() || op.is_compare()) && ia.width != ib.width {
                    e(format!(
                        "{} operands have different widths ({} and {})",
                        op.name(),
                        ia.width,
                        ib.width
                    ));
                }
                want(infer::bin_shape(*op, ia, ib), &mut e);
            }
            Op::Concat(vs) => {
                let mut parts = Vec::new();
                for x in vs {
                    match info(*x) {
                        Some(i) => parts.push(i),
                        None => {
                            e("concat operands must be bit-vectors".into());
                            return;
                        }
                    }
                }
                want(infer::concat_shape(&parts), &mut e);
            }
            Op::Replicate(a, n) => {
                let i = bits1!(*a);
                want(
                    BitsInfo {
                        width: i.width * n,
                        signed: false,
                        four_state: i.four_state,
                    },
                    &mut e,
                );
            }
            Op::Extract { value, lsb, width } => {
                let i = bits1!(*value);
                if info(*lsb).is_none() {
                    e("extract offset must be a bit-vector".into());
                }
                want(
                    BitsInfo {
                        width: *width,
                        signed: false,
                        four_state: i.four_state,
                    },
                    &mut e,
                );
            }
            Op::ZExt(a) | Op::SExt(a) => {
                let i = bits1!(*a);
                match res {
                    Some(r) if r.width >= i.width => {}
                    _ => e("extension must not narrow".into()),
                }
            }
            Op::Trunc(a) => {
                let i = bits1!(*a);
                match res {
                    Some(r) if r.width <= i.width => {}
                    _ => e("truncation must not widen".into()),
                }
            }
            Op::Cast(a) => {
                let i = bits1!(*a);
                match res {
                    Some(r) if r.width == i.width => {}
                    _ => e("cast must keep the width".into()),
                }
            }
            Op::Mux(c, a, b) => {
                let ic = bits1!(*c);
                let (ia, ib) = bits2!(*a, *b);
                if ia.width != ib.width {
                    e("mux arms have different widths".into());
                }
                want(infer::mux_shape(ic, ia, ib), &mut e);
            }
            Op::Inside(x, _) => {
                let i = bits1!(*x);
                want(
                    BitsInfo {
                        width: 1,
                        signed: false,
                        four_state: i.four_state || true,
                    },
                    &mut |_| {},
                );
                if res.is_none_or(|r| r.width != 1) {
                    e("inside yields one bit".into());
                }
            }
            Op::Dpi(i, vs) => match self.d.imports.get(*i) {
                None => e("DPI import does not exist".into()),
                Some(imp) if imp.args.len() != vs.len() => {
                    e(format!(
                        "DPI call passes {} arguments, import takes {}",
                        vs.len(),
                        imp.args.len()
                    ));
                }
                Some(_) => {}
            },
            Op::DpiCall { import, args } => match self.d.imports.get(*import) {
                None => e("DPI import does not exist".into()),
                Some(imp) if imp.args.len() != args.len() => {
                    e(format!(
                        "DPI call passes {} arguments, import takes {}",
                        args.len(),
                        imp.args.len()
                    ));
                }
                Some(_) => {}
            },
            Op::Call { callee, args } => {
                let class_target = match callee {
                    Callee::Method(_, c, f) | Callee::Static(c, f) => Some((*c, *f)),
                    Callee::Virtual(h, slot) => {
                        match body.values.get(*h).map(|v| types.get(v.ty)) {
                            Some(Type::Class(c)) => self
                                .d
                                .classes
                                .get(*c)
                                .and_then(|k| k.vtable.get(*slot as usize))
                                .copied(),
                            _ => None,
                        }
                    }
                    _ => None,
                };
                if let Callee::Virtual(h, slot) = callee
                    && class_target.is_none()
                {
                    let what = match body.values.get(*h).map(|v| types.get(v.ty)) {
                        Some(Type::Class(c)) => format!(
                            "class {} has {} vtable slots",
                            self.d.classes.get(*c).map_or("?", |k| k.name.as_str()),
                            self.d.classes.get(*c).map_or(0, |k| k.vtable.len())
                        ),
                        Some(t) => format!("receiver type {t:?}"),
                        None => "no receiver value".into(),
                    };
                    e(format!(
                        "virtual call: receiver is not a class handle with vtable slot {slot} ({what})"
                    ));
                }
                if let Some((c, f)) = class_target {
                    match self
                        .d
                        .classes
                        .get(c)
                        .and_then(|k| k.funcs.get(f).map(|ff| (k, ff)))
                    {
                        None => e("callee does not exist".into()),
                        Some((k, ff)) => {
                            let this = usize::from(!matches!(callee, Callee::Static(..)));
                            if let Some(fb) = k.bodies.get(ff.body)
                                && fb.params.len() != args.len() + this
                            {
                                e(format!(
                                    "call passes {} arguments (plus this), callee takes {}",
                                    args.len(),
                                    fb.params.len()
                                ));
                            }
                        }
                    }
                }
                let f = match callee {
                    Callee::Func(f) => self.funcs.get(*f),
                    Callee::Pkg(p, f) => self.d.packages.get(*p).and_then(|p| p.funcs.get(*f)),
                    _ => None,
                };
                if let Some(f) = f {
                    if let Some(fb) = match callee {
                        Callee::Func(_) => self.bodies.get(f.body),
                        Callee::Pkg(p, _) => {
                            self.d.packages.get(*p).and_then(|p| p.bodies.get(f.body))
                        }
                        _ => None,
                    } && fb.params.len() != args.len()
                    {
                        e(format!(
                            "call passes {} arguments, callee takes {}",
                            args.len(),
                            fb.params.len()
                        ));
                    }
                } else if matches!(callee, Callee::Func(_) | Callee::Pkg(..)) {
                    e("callee does not exist".into());
                }
            }
            _ => {}
        }
    }
}
