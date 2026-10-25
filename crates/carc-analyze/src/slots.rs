// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Storage roots ("slots") of one Definition and the walk that discovers them.
//!
//! A slot is the unit the access model addresses: each variable of the Definition (slot id equals
//! the `VarId`), each distinct hierarchical variable reached through `Place::Hier`, each package
//! variable and one slot for the class heap. Hierarchical places are resolved against the first
//! instance of the Definition (all instances of a Definition share their IR, so they share
//! structure). A hierarchical place that lands on the instance itself maps to its own variable,
//! and a child port that is an `Alias` is canonicalised to the aliased storage, so the two names
//! of one cell are one slot.

use crate::access::SlotId;
use crate::layout::Layout;
use carc_ir::*;
use std::collections::HashMap;

/// What a slot stands for.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum SlotKind {
    /// A variable of the Definition itself.
    Var(VarId),
    /// A variable of another instance, reached hierarchically.
    Hier {
        /// The instance, when the path resolved.
        inst: Option<InstId>,
        /// Unresolved path, kept for display when `inst` is `None`.
        path: HierPath,
        /// The variable within that instance's Definition.
        var: VarId,
    },
    /// A package variable.
    Pkg(PkgId, VarId),
    /// Every class-object field (one conservative cell).
    Heap,
}

/// One slot.
#[derive(Clone, Debug)]
pub struct SlotInfo {
    /// What it is.
    pub kind: SlotKind,
    /// Size in bits of the address space of this slot.
    pub bits: u64,
    /// True when the storage is a constant (parameter) and so never changes.
    pub constant: bool,
    /// Net or variable (as declared); `None` for heap and unresolved cells.
    pub var_kind: Option<VarKind>,
}

/// Where a body lives, which decides what `Place::Var` means inside it.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Ctx {
    /// A body of the Definition under analysis.
    Def,
    /// A body of a package: `Place::Var` names a package variable.
    Pkg(PkgId),
}

/// The slots of one Definition.
#[derive(Clone, Debug)]
pub struct SlotTable {
    /// All slots; the first `nvars` are the Definition's own variables.
    pub slots: IndexVec<SlotId, SlotInfo>,
    nvars: usize,
    hier: HashMap<HierPath, Vec<(VarId, SlotId)>>,
    keyed: HashMap<(InstId, VarId), SlotId>,
    pkg: HashMap<(PkgId, VarId), SlotId>,
    heap: Option<SlotId>,
    rep: Option<InstId>,
}

impl SlotTable {
    /// Table holding the Definition's own variables.
    pub fn new(d: &Design, layout: &Layout, def: DefId) -> Self {
        let mut slots = IndexVec::new();
        for (_, v) in d.defs[def].vars.iter_enumerated() {
            slots.push(SlotInfo {
                kind: SlotKind::Var(VarId::new(slots.len())),
                bits: layout.bits(v.ty),
                constant: matches!(v.kind, VarKind::Param { .. }),
                var_kind: Some(v.kind.clone()),
            });
        }
        let rep = d
            .insts
            .iter_enumerated()
            .find(|(_, i)| i.def == def)
            .map(|(i, _)| i);
        SlotTable {
            nvars: slots.len(),
            slots,
            hier: HashMap::new(),
            keyed: HashMap::new(),
            pkg: HashMap::new(),
            heap: None,
            rep,
        }
    }

    /// The representative instance used to resolve hierarchical places.
    pub fn rep(&self) -> Option<InstId> {
        self.rep
    }

    /// Slot of an own variable.
    #[inline]
    pub fn var(&self, v: VarId) -> SlotId {
        SlotId::new(v.index())
    }

    /// Number of slots.
    pub fn len(&self) -> usize {
        self.slots.len()
    }

    /// True if there are no slots.
    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    /// Own variable behind a slot, if it is one.
    pub fn as_var(&self, s: SlotId) -> Option<VarId> {
        (s.index() < self.nvars).then(|| VarId::new(s.index()))
    }

    /// Slot of the class heap, if any class access was seen.
    pub fn heap(&self) -> Option<SlotId> {
        self.heap
    }

    /// Slot of `Place::Pkg`/package-body variable.
    pub fn pkg_slot(&self, p: PkgId, v: VarId) -> Option<SlotId> {
        self.pkg.get(&(p, v)).copied()
    }

    /// Slot of a hierarchical root.
    pub fn hier_slot(&self, path: &HierPath, v: VarId) -> Option<SlotId> {
        self.hier
            .get(path)
            .and_then(|l| l.iter().find(|(x, _)| *x == v))
            .map(|(_, s)| *s)
    }

    /// Resolve the root of a place (a `Var`, `Hier`, `Pkg` or `ClassField`) to a slot.
    /// `None` for locals and for what the prepass never saw.
    pub fn root_slot(&self, ctx: Ctx, root: &Place) -> Option<SlotId> {
        match root {
            Place::Var(v) => match ctx {
                Ctx::Def => Some(self.var(*v)),
                Ctx::Pkg(p) => self.pkg_slot(p, *v),
            },
            Place::Hier(path, v) => self.hier_slot(path, *v),
            Place::Pkg(p, v) => self.pkg_slot(*p, *v),
            Place::ClassField(..) => self.heap,
            _ => None,
        }
    }

    /// Intern the slot for the root of `p` (no-op for locals and own variables).
    pub fn intern_root(&mut self, d: &Design, layout: &Layout, def: DefId, ctx: Ctx, p: &Place) {
        let Some(root) = p.root() else { return };
        match root {
            Place::Var(v) => {
                if let Ctx::Pkg(pk) = ctx {
                    self.intern_pkg(d, layout, pk, *v);
                }
            }
            Place::Pkg(pk, v) => self.intern_pkg(d, layout, *pk, *v),
            Place::ClassField(..) => {
                if self.heap.is_none() {
                    self.heap = Some(self.slots.push(SlotInfo {
                        kind: SlotKind::Heap,
                        bits: 1,
                        constant: false,
                        var_kind: None,
                    }));
                }
            }
            Place::Hier(path, v) => self.intern_hier(d, layout, def, path, *v),
            _ => {}
        }
        // Concat parts
        if let Place::Concat(parts) = p {
            for q in parts {
                self.intern_root(d, layout, def, ctx, q);
            }
        }
    }

    fn intern_pkg(&mut self, d: &Design, layout: &Layout, pk: PkgId, v: VarId) {
        if self.pkg.contains_key(&(pk, v)) {
            return;
        }
        let var = d.packages.get(pk).and_then(|p| p.vars.get(v));
        let s = self.slots.push(SlotInfo {
            kind: SlotKind::Pkg(pk, v),
            bits: var.map_or(1, |x| layout.bits(x.ty)),
            constant: var.is_some_and(|x| matches!(x.kind, VarKind::Param { .. })),
            var_kind: var.map(|x| x.kind.clone()),
        });
        self.pkg.insert((pk, v), s);
    }

    fn intern_hier(&mut self, d: &Design, layout: &Layout, def: DefId, path: &HierPath, v: VarId) {
        if self.hier_slot(path, v).is_some() {
            return;
        }
        let slot = self.canon_hier(d, layout, def, path, v, 0);
        self.hier.entry(path.clone()).or_default().push((v, slot));
    }

    fn canon_hier(
        &mut self,
        d: &Design,
        layout: &Layout,
        _def: DefId,
        path: &HierPath,
        v: VarId,
        depth: u32,
    ) -> SlotId {
        let target = self.rep.and_then(|r| resolve_path(d, r, path));
        if let Some(t) = target {
            if Some(t) == self.rep {
                return self.var(v);
            }
            if depth < 8 {
                let ti = &d.insts[t];
                for pb in &ti.ports {
                    if let PortBinding::Alias { port, target: tgt } = pb
                        && *port == v
                        && ti.parent == self.rep
                    {
                        return self.canon_hier(d, layout, _def, &tgt.path, tgt.var, depth + 1);
                    }
                }
            }
            if let Some(&s) = self.keyed.get(&(t, v)) {
                return s;
            }
            let var = d.defs[d.insts[t].def].vars.get(v);
            let s = self.slots.push(SlotInfo {
                kind: SlotKind::Hier {
                    inst: Some(t),
                    path: path.clone(),
                    var: v,
                },
                bits: var.map_or(1, |x| layout.bits(x.ty)),
                constant: var.is_some_and(|x| matches!(x.kind, VarKind::Param { .. })),
                var_kind: var.map(|x| x.kind.clone()),
            });
            self.keyed.insert((t, v), s);
            return s;
        }
        self.slots.push(SlotInfo {
            kind: SlotKind::Hier {
                inst: None,
                path: path.clone(),
                var: v,
            },
            bits: 1,
            constant: false,
            var_kind: None,
        })
    }

    /// Human-readable name of a slot.
    pub fn name(&self, d: &Design, def: DefId, s: SlotId) -> String {
        match &self.slots[s].kind {
            SlotKind::Var(v) => d.defs[def].vars[*v].name.to_string(),
            SlotKind::Hier {
                inst: Some(i), var, ..
            } => {
                let inst = &d.insts[*i];
                format!("{}.{}", inst.name, d.defs[inst.def].vars[*var].name)
            }
            SlotKind::Hier { path, var, .. } => format!("{path:?}.{var}"),
            SlotKind::Pkg(p, v) => {
                format!("{}::{}", d.packages[*p].name, d.packages[*p].vars[*v].name)
            }
            SlotKind::Heap => "<heap>".to_string(),
        }
    }
}

/// Instance reached by `path` from `from`.
pub fn resolve_path(d: &Design, from: InstId, path: &HierPath) -> Option<InstId> {
    let mut cur = match path.root {
        HierRoot::Up(n) => {
            let mut c = from;
            for _ in 0..n {
                c = d.insts.get(c)?.parent?;
            }
            c
        }
        HierRoot::Top(n) => *d.tops.get(n as usize)?,
    };
    for &s in &path.steps {
        cur = *d.insts.get(cur)?.children.get(s as usize)?;
    }
    Some(cur)
}
