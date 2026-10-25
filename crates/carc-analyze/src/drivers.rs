// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The driver graph: who writes which bits, and where drivers collide.
//!
//! Drivers are intervals, so two processes writing disjoint bit ranges of one vector are not in
//! conflict (LRM 6.5: independent elements are allowed when their longest static prefixes do not
//! overlap). Only overlapping intervals from two different units are reported.

use crate::access::{Access, SlotId};
use crate::slots::SlotTable;
use crate::units::{Unit, UnitClass, UnitId, UnitOrigin};
use carc_ir::*;

/// One driver: `unit` writes `acc`.
#[derive(Clone, Copy, Debug)]
pub struct DriverEntry {
    /// The bits.
    pub acc: Access,
    /// The writer.
    pub unit: UnitId,
    /// The write is (also) non-blocking.
    pub nba: bool,
}

/// Kinds of overlapping drivers.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum ConflictKind {
    /// Several continuous drivers of a net (or port): resolved, legal.
    NetResolved,
    /// Several procedural writers of a variable: legal for plain `always`/`initial`.
    ProceduralShared,
    /// Several continuous assignments to one variable (LRM 6.5: illegal).
    ContAssignOnVariable,
    /// Continuous and procedural drivers of the same bits (LRM 6.5: illegal).
    MixedContProcedural,
    /// An `always_comb`/`always_latch`/`always_ff` variable also written by another process that
    /// is not a one-shot `initial`/`final` (LRM 9.2.2: illegal).
    SingleWriterViolation,
    /// As above, but the only other writers are `initial`/`final` blocks.
    SingleWriterVsInitial,
}

/// A cluster of transitively overlapping drivers of one slot: a chain `[0,4) [3,7)` is one
/// conflict covering `[0,7)`.
#[derive(Clone, Debug)]
pub struct Conflict {
    /// The storage root.
    pub slot: SlotId,
    /// First bit of the cluster of transitively overlapping drivers.
    pub lo: u64,
    /// One past the last bit of that cluster.
    pub hi: u64,
    /// What it is.
    pub kind: ConflictKind,
    /// The distinct writers, sorted.
    pub units: Vec<UnitId>,
    /// True when every driver involved has an exact interval; false when a dynamic select
    /// widened some driver to its longest static prefix and the overlap may be spurious.
    pub precise: bool,
}

impl Conflict {
    /// Is it illegal SystemVerilog (as opposed to merely shared)?
    pub fn is_illegal(&self) -> bool {
        !matches!(
            self.kind,
            ConflictKind::NetResolved | ConflictKind::ProceduralShared
        )
    }
}

/// The driver graph of one Definition.
#[derive(Clone, Debug, Default)]
pub struct Drivers {
    entries: Vec<DriverEntry>,
    start: Vec<u32>,
    /// Every stretch with two or more distinct overlapping writers.
    pub conflicts: Vec<Conflict>,
}

fn is_cont(u: &Unit) -> bool {
    matches!(u.origin, UnitOrigin::Conn { .. }) || u.kind == Some(ProcKind::ContAssign)
}

impl Drivers {
    /// Build from the units.
    pub fn build(units: &IndexVec<UnitId, Unit>, slots: &SlotTable) -> Self {
        Self::build_with(units, slots.len(), &|s| {
            matches!(slots.slots[s].var_kind, Some(VarKind::Variable { .. }))
        })
    }

    /// Build over `nslots` storage roots; `is_variable` says whether a root is a variable
    /// (several continuous drivers of it are illegal) rather than a net or port.
    pub fn build_with(
        units: &IndexVec<UnitId, Unit>,
        nslots: usize,
        is_variable: &dyn Fn(SlotId) -> bool,
    ) -> Self {
        let mut entries: Vec<DriverEntry> = Vec::new();
        for (id, u) in units.iter_enumerated() {
            for a in u.writes.iter() {
                let nba = u.writes_nba.overlaps_access(a);
                entries.push(DriverEntry {
                    acc: *a,
                    unit: id,
                    nba,
                });
            }
        }
        entries.sort_unstable_by_key(|e| (e.acc.slot, e.acc.lo, e.acc.hi, e.unit));
        let mut start = vec![0u32; nslots + 1];
        for e in &entries {
            start[e.acc.slot.index() + 1] += 1;
        }
        for i in 0..nslots {
            start[i + 1] += start[i];
        }
        let mut conflicts = Vec::new();
        for s in 0..nslots {
            let (a, b) = (start[s] as usize, start[s + 1] as usize);
            if b - a < 2 {
                continue;
            }
            let slot = SlotId::new(s);
            let mut i = a;
            while i < b {
                // Grow a cluster of transitively overlapping entries.
                let mut j = i + 1;
                let mut hi = entries[i].acc.hi;
                while j < b && entries[j].acc.lo < hi {
                    hi = hi.max(entries[j].acc.hi);
                    j += 1;
                }
                if j - i >= 2 {
                    let es = &entries[i..j];
                    let mut us: Vec<UnitId> = es.iter().map(|e| e.unit).collect();
                    us.sort_unstable();
                    us.dedup();
                    if us.len() >= 2 {
                        let lo = es.iter().map(|e| e.acc.lo).min().unwrap_or(0);
                        let precise = es.iter().all(|e| e.acc.exact);
                        let kind = classify(units, is_variable, slot, &us);
                        conflicts.push(Conflict {
                            slot,
                            lo,
                            hi,
                            kind,
                            units: us,
                            precise,
                        });
                    }
                }
                i = j;
            }
        }
        Drivers {
            entries,
            start,
            conflicts,
        }
    }

    /// All drivers, sorted by `(slot, lo)`.
    pub fn entries(&self) -> &[DriverEntry] {
        &self.entries
    }

    /// Drivers of one slot.
    pub fn of_slot(&self, s: SlotId) -> &[DriverEntry] {
        match (self.start.get(s.index()), self.start.get(s.index() + 1)) {
            (Some(&a), Some(&b)) => &self.entries[a as usize..b as usize],
            _ => &[],
        }
    }

    /// Drivers overlapping `a`.
    pub fn writers<'a>(&'a self, a: &'a Access) -> impl Iterator<Item = &'a DriverEntry> + 'a {
        self.of_slot(a.slot)
            .iter()
            .take_while(move |e| e.acc.lo < a.hi)
            .filter(move |e| e.acc.hi > a.lo)
    }

    /// Conflicts that are illegal SystemVerilog.
    pub fn illegal(&self) -> impl Iterator<Item = &Conflict> {
        self.conflicts.iter().filter(|c| c.is_illegal())
    }
}

fn classify(
    units: &IndexVec<UnitId, Unit>,
    is_variable: &dyn Fn(SlotId) -> bool,
    slot: SlotId,
    us: &[UnitId],
) -> ConflictKind {
    let cont = us.iter().filter(|u| is_cont(&units[**u])).count();
    let proc_ = us.len() - cont;
    if cont >= 1 && proc_ >= 1 {
        return ConflictKind::MixedContProcedural;
    }
    if cont >= 2 {
        return if is_variable(slot) {
            ConflictKind::ContAssignOnVariable
        } else {
            ConflictKind::NetResolved
        };
    }
    let single = |u: &Unit| {
        matches!(
            u.kind,
            Some(ProcKind::AlwaysComb | ProcKind::AlwaysLatch | ProcKind::AlwaysFF)
        )
    };
    if us.iter().any(|u| single(&units[*u])) {
        let singles = us.iter().filter(|u| single(&units[**u])).count();
        let others_oneshot = us.iter().all(|u| {
            single(&units[*u]) || matches!(units[*u].class, UnitClass::Initial | UnitClass::Final)
        });
        return if singles == 1 && others_oneshot {
            ConflictKind::SingleWriterVsInitial
        } else {
            ConflictKind::SingleWriterViolation
        };
    }
    ConflictKind::ProceduralShared
}
