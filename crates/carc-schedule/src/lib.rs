// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Static scheduling of CIR (stub: everything dynamic).
#![forbid(unsafe_code)]

mod model;
pub use model::*;

use carc_analyze::Analysis;
use carc_ir::*;

/// Compute the schedule of a design.
pub fn schedule(_d: &Design, a: &Analysis, o: &SchedOptions) -> Schedule {
    let mut defs = IndexVec::new();
    for da in a.defs.iter() {
        let mut dynamic = Vec::new();
        let mut placement = IndexVec::new();
        for u in da.units.indices() {
            dynamic.push(DynamicUnit {
                unit: u,
                reasons: vec![DynReason::Incomplete],
            });
            placement.push(Placement::Dynamic);
        }
        let comb_rank = placement.iter().map(|_| u32::MAX).collect();
        defs.push(DefSchedule {
            def: da.def,
            var_inits: vec![],
            triggers: vec![],
            initial: vec![],
            finals: vec![],
            ico: vec![],
            comb: vec![],
            clocked: vec![],
            dynamic,
            placement,
            comb_rank,
        });
    }
    Schedule {
        options: *o,
        pkg_inits: vec![],
        defs,
    }
}
