// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The whole-design view: every instance's units in one storage space.
//!
//! The per-Definition analyses ([`crate::design::DefAnalysis`]) see a Definition once, however
//! often it is instantiated. Port connections, hierarchical references and aliases connect
//! instances, so ordering and conflicts across them need one view where "the same storage" means
//! the same thing for every instance. This module builds it *without changing the IR*:
//!
//! * **Cells.** One cell per package variable and per `(instance, variable)`, numbered exactly as
//!   the interpreter's `build_cells` does (`carc-interp`, tested for equality), with
//!   `PortBinding::Alias` ports pointing at the target's cell (processed in instance order,
//!   single level, like the interpreter). Plus one heap cell and one cell for hierarchical
//!   places that do not resolve in an instance. A [`SlotId`] of the global view is a cell id.
//! * **Per-instance slot maps.** A Definition's slot (own variable, path-keyed hierarchical slot,
//!   package variable, heap) maps to a cell *for each instance*: `Up(n)` paths and aliases
//!   resolve differently per instance. A slot whose resolved storage has a different type than
//!   the one the Definition's analysis assumed (`Up(n)` reaching differently typed variables in
//!   different parents) is *variant*: the access intervals computed per Definition do not apply,
//!   and units touching it must stay dynamic.
//! * **Global units.** Every `(instance, unit)` pair is a node: the Definition's unit with all
//!   its access sets renamed into cells ([`crate::units::Unit::remap`]). Bodies, summaries and
//!   everything that depends only on the body (classification, flags, cost) stay per Definition;
//!   only the accesses are per instance. The driver graph and combinational graph are built over
//!   these nodes, so a combinational path through a child, a loop that exists only across
//!   instances, and a multiply driven net are found by the same algorithms as inside one
//!   Definition.
//!
//! # Why not flatten
//!
//! Verilator inlines modules into their parents (`V3Inline.cpp:16-26`: replicate the cell's
//! module, rename its variables with the cell name, merge the scopes), but only when the module
//! is small, instantiated once or a leaf (`:41-42` `INLINE_MODS_SMALLER = 100`; the decisions are
//! at `:691-738`), because a copy per instance multiplies code. Flattening the IR here would do
//! the same: bodies, summaries and units are duplicated per instance, and the hierarchy the code
//! generator wants to keep (one function per Definition) is lost. The view keeps the Definition's
//! bodies and units shared and replicates only the access sets, which is what ordering needs.
//! Departure: no inlining decision exists, every instance is always visible to the analysis.
//!
//! The cost is memory and time proportional to `sum over instances of the Definition's accesses`,
//! the same as the flattened design's access graph; see the bench in `carc-schedule`.

use crate::access::SlotId;
use crate::comb::CombGraph;
use crate::design::DefAnalysis;
use crate::drivers::Drivers;
use crate::layout::Layout;
use crate::slots::{SlotKind, resolve_path};
use crate::units::{Unit, UnitId, UnitOrigin};
use carc_ir::*;
use rayon::prelude::*;

/// A cell of the design: the storage a [`SlotId`] names in the global view.
pub type CellId = SlotId;

/// A unit of one instance, the node of the global graphs. It reuses [`UnitId`]: in
/// [`GlobalView::units`], [`GlobalView::drivers`] and [`GlobalView::comb`] a `UnitId` is a global
/// index (see [`GlobalView::unit_ref`]), never an index into one Definition's units.
pub type GUnitId = UnitId;

/// A unit of one instance.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct UnitRef {
    /// The instance.
    pub inst: InstId,
    /// The unit in its Definition's analysis.
    pub unit: UnitId,
}

/// What a cell stands for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CellKind {
    /// A package variable.
    Pkg(PkgId, VarId),
    /// A variable of an instance (an aliased port shares its target's cell, so the pair that
    /// first created it may differ from the one that names it).
    Var(InstId, VarId),
    /// Every class-object field.
    Heap,
    /// A hierarchical place that does not resolve in the instance using it.
    Unresolved,
}

/// One cell.
#[derive(Clone, Debug)]
pub struct CellInfo {
    /// What it is.
    pub kind: CellKind,
    /// Size in bits.
    pub bits: u64,
    /// Declared kind; `None` for heap and unresolved cells.
    pub var_kind: Option<VarKind>,
    /// A parameter.
    pub constant: bool,
    /// Declared type; `None` for heap and unresolved cells.
    pub ty: Option<TypeId>,
}

/// The whole-design view.
#[derive(Clone, Debug)]
pub struct GlobalView {
    /// All cells: package variables, then the variables of every instance in instance order, then
    /// the heap cell and the unresolved cell.
    pub cells: IndexVec<CellId, CellInfo>,
    /// Cell of every package variable.
    pub pkg_cells: Vec<Vec<CellId>>,
    /// Cell of every variable of every instance, after alias canonicalisation.
    pub inst_cells: Vec<Vec<CellId>>,
    /// The heap cell.
    pub heap: CellId,
    /// The cell standing for every unresolved hierarchical place.
    pub unresolved: CellId,
    /// First entry of each instance in `slot_cell` / `slot_variant`.
    slot_base: Vec<usize>,
    slot_cell: Vec<CellId>,
    slot_variant: Vec<bool>,
    /// Global id of the first unit of each instance.
    unit_base: Vec<u32>,
    unit_inst: Vec<InstId>,
    /// Every `(instance, unit)`, accesses in cells.
    pub units: IndexVec<GUnitId, Unit>,
    /// Per unit: touches package, heap, unresolved or variant storage.
    nonlocal: Vec<bool>,
    /// Who writes what, over cells.
    pub drivers: Drivers,
    /// The combinational graph over global units and cells.
    pub comb: CombGraph,
}

impl GlobalView {
    /// Build the view from the per-Definition analyses.
    pub fn build(d: &Design, defs: &IndexVec<DefId, DefAnalysis>, parallel: bool) -> GlobalView {
        let layout = Layout::new(&d.types);
        let mut cells: IndexVec<CellId, CellInfo> = IndexVec::new();
        let var_cell = |kind: CellKind, v: &Var| CellInfo {
            kind,
            bits: layout.bits(v.ty),
            var_kind: Some(v.kind.clone()),
            constant: matches!(v.kind, VarKind::Param { .. }),
            ty: Some(v.ty),
        };
        let mut pkg_cells = Vec::new();
        for (pid, p) in d.packages.iter_enumerated() {
            let ids: Vec<CellId> = p
                .vars
                .iter_enumerated()
                .map(|(vi, v)| cells.push(var_cell(CellKind::Pkg(pid, vi), v)))
                .collect();
            pkg_cells.push(ids);
        }
        let mut inst_cells: Vec<Vec<CellId>> = Vec::with_capacity(d.insts.len());
        for (iid, inst) in d.insts.iter_enumerated() {
            let ids: Vec<CellId> = d.defs[inst.def]
                .vars
                .iter_enumerated()
                .map(|(vi, v)| cells.push(var_cell(CellKind::Var(iid, vi), v)))
                .collect();
            inst_cells.push(ids);
        }
        // Aliases: the port is another name for the target's cell. Instance order, single
        // level, reading the table as already rewritten: exactly `Interp::build_cells`.
        for (iid, inst) in d.insts.iter_enumerated() {
            for pb in &inst.ports {
                if let PortBinding::Alias { port, target } = pb {
                    let parent = inst.parent.unwrap_or(iid);
                    if let Some(ti) = resolve_path(d, parent, &target.path) {
                        let tc = inst_cells[ti.index()][target.var.index()];
                        inst_cells[iid.index()][port.index()] = tc;
                    }
                }
            }
        }
        let heap = cells.push(CellInfo {
            kind: CellKind::Heap,
            bits: 1,
            var_kind: None,
            constant: false,
            ty: None,
        });
        let unresolved = cells.push(CellInfo {
            kind: CellKind::Unresolved,
            bits: 1,
            var_kind: None,
            constant: false,
            ty: None,
        });

        // Per-instance slot maps.
        let mut slot_base = Vec::with_capacity(d.insts.len() + 1);
        let mut total = 0usize;
        for inst in d.insts.iter() {
            slot_base.push(total);
            total += defs[inst.def].slots.len();
        }
        slot_base.push(total);
        let map_inst = |iid: InstId| -> Vec<(CellId, bool)> {
            let inst = &d.insts[iid];
            let da = &defs[inst.def];
            da.slots
                .slots
                .iter()
                .map(|info| {
                    // The type the Definition's analysis assumed for the slot.
                    let (cell, assumed) = match &info.kind {
                        SlotKind::Var(v) => (
                            inst_cells[iid.index()][v.index()],
                            Some(d.defs[inst.def].vars[*v].ty),
                        ),
                        SlotKind::Hier {
                            inst: rep,
                            path,
                            var,
                        } => {
                            let assumed = rep
                                .and_then(|r| d.defs[d.insts[r].def].vars.get(*var).map(|x| x.ty));
                            let target = resolve_path(d, iid, path)
                                .filter(|t| var.index() < inst_cells[t.index()].len());
                            match target {
                                Some(t) => (inst_cells[t.index()][var.index()], assumed),
                                None => (unresolved, assumed),
                            }
                        }
                        SlotKind::Pkg(p, v) => (
                            pkg_cells
                                .get(p.index())
                                .and_then(|x| x.get(v.index()))
                                .copied()
                                .unwrap_or(unresolved),
                            None,
                        ),
                        SlotKind::Heap => (heap, None),
                    };
                    let variant = match (&info.kind, assumed) {
                        (SlotKind::Pkg(..) | SlotKind::Heap, _) => false,
                        (_, assumed) => cells[cell].ty != assumed,
                    };
                    (cell, variant)
                })
                .collect()
        };
        let iids: Vec<InstId> = d.insts.indices().collect();
        let maps: Vec<Vec<(CellId, bool)>> = if parallel {
            iids.par_iter().map(|&i| map_inst(i)).collect()
        } else {
            iids.iter().map(|&i| map_inst(i)).collect()
        };
        let mut slot_cell = Vec::with_capacity(total);
        let mut slot_variant = Vec::with_capacity(total);
        for m in maps {
            for (c, v) in m {
                slot_cell.push(c);
                slot_variant.push(v);
            }
        }

        // Global units.
        let mut unit_base = Vec::with_capacity(d.insts.len() + 1);
        let mut n = 0u32;
        for inst in d.insts.iter() {
            unit_base.push(n);
            n += defs[inst.def].units.len() as u32;
        }
        unit_base.push(n);
        let remap_inst = |iid: InstId| -> Vec<(Unit, bool)> {
            let inst = &d.insts[iid];
            let da = &defs[inst.def];
            let base = slot_base[iid.index()];
            let f = |s: SlotId| slot_cell[base + s.index()];
            da.units
                .iter()
                .map(|u| {
                    let g = u.remap(&f);
                    let mut nonlocal = false;
                    let mut check = |s: SlotId| {
                        let c = slot_cell[base + s.index()];
                        let k = cells[c].kind;
                        nonlocal |= slot_variant[base + s.index()]
                            || matches!(
                                k,
                                CellKind::Pkg(..) | CellKind::Heap | CellKind::Unresolved
                            );
                    };
                    for set in unit_sets(u) {
                        for a in set.iter() {
                            check(a.slot);
                        }
                    }
                    (g, nonlocal)
                })
                .collect()
        };
        let per_inst: Vec<Vec<(Unit, bool)>> = if parallel {
            iids.par_iter().map(|&i| remap_inst(i)).collect()
        } else {
            iids.iter().map(|&i| remap_inst(i)).collect()
        };
        let mut units: IndexVec<GUnitId, Unit> = IndexVec::new();
        let mut nonlocal = Vec::with_capacity(n as usize);
        let mut unit_inst = Vec::with_capacity(n as usize);
        for (i, v) in per_inst.into_iter().enumerate() {
            for (u, nl) in v {
                units.push(u);
                nonlocal.push(nl);
                unit_inst.push(InstId::new(i));
            }
        }
        let drivers = Drivers::build_with(&units, cells.len(), &|s| {
            matches!(cells[s].var_kind, Some(VarKind::Variable { .. }))
        });
        let mut comb = CombGraph::build(&units);
        comb.rank_candidates(|s| cells[s].bits);
        GlobalView {
            cells,
            pkg_cells,
            inst_cells,
            heap,
            unresolved,
            slot_base,
            slot_cell,
            slot_variant,
            unit_base,
            unit_inst,
            units,
            nonlocal,
            drivers,
            comb,
        }
    }

    /// Number of cells.
    pub fn ncells(&self) -> usize {
        self.cells.len()
    }

    /// The cell a Definition slot names in an instance.
    pub fn cell(&self, inst: InstId, slot: SlotId) -> CellId {
        self.slot_cell[self.slot_base[inst.index()] + slot.index()]
    }

    /// The Definition's analysis of the slot does not apply to this instance's storage (its type
    /// differs); units touching it cannot be analysed.
    pub fn is_variant(&self, inst: InstId, slot: SlotId) -> bool {
        self.slot_variant[self.slot_base[inst.index()] + slot.index()]
    }

    /// Global id of an instance's unit.
    pub fn gid(&self, r: UnitRef) -> GUnitId {
        GUnitId::new(self.unit_base[r.inst.index()] as usize + r.unit.index())
    }

    /// The instance and unit of a global id.
    pub fn unit_ref(&self, g: GUnitId) -> UnitRef {
        let inst = self.unit_inst[g.index()];
        UnitRef {
            inst,
            unit: UnitId::new(g.index() - self.unit_base[inst.index()] as usize),
        }
    }

    /// The unit touches package, class, unresolved or variant storage.
    pub fn is_nonlocal(&self, g: GUnitId) -> bool {
        self.nonlocal[g.index()]
    }

    /// The cell holding variable `v` of instance `inst`.
    pub fn var_cell(&self, inst: InstId, v: VarId) -> CellId {
        self.inst_cells[inst.index()][v.index()]
    }
}

/// Every access set of a unit (for visiting all storage it touches).
fn unit_sets(u: &Unit) -> impl Iterator<Item = &crate::access::AccessSet> {
    [&u.reads, &u.trigger, &u.writes, &u.writes_nba, &u.forced]
        .into_iter()
        .chain(u.watches.iter().flat_map(|w| [&w.acc, &w.iff_reads]))
}

impl DefAnalysis {
    /// The unit of a port connection body of this Definition.
    pub fn unit_of_conn(&self, body: BodyId) -> Option<UnitId> {
        self.units
            .iter_enumerated()
            .find(|(_, u)| matches!(u.origin, UnitOrigin::Conn { body: b, .. } if b == body))
            .map(|(i, _)| i)
    }
}
