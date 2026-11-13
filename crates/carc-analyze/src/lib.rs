// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Design analyses over CIR (cir-spec section 6).
//!
//! [`analyze_design`] runs, for every Definition (in parallel across Definitions):
//!
//! 1. **Read/write sets** per process at place granularity: variable, element, constant bit
//!    range, including through function calls ([`footprint`], [`access`]).
//! 2. **Driver graph** and multi-driver detection ([`drivers`]).
//! 3. **Clock-domain classification** ([`domains`]).
//! 4. **Combinational graph**, SCCs and loop paths ([`comb`]).
//! 5. **Arcs**: each state element's combinational cone ([`arcs`]).
//! 6. **Activity partitions** ([`activity`]).
//!
//! The unit of analysis is the [`units::Unit`]: a process, or the implicit continuous assignment
//! of a child's port connection. All sets are interval sets over per-variable bit spaces
//! ([`access::AccessSet`]). The per-Definition analyses name hierarchical places by path;
//! [`global::GlobalView`] resolves them per instance and puts every instance's units in one
//! storage space (cells), so drivers, conflicts and combinational loops across instances are
//! found by the same algorithms (see its module doc for why this is a view and not flattening).

pub mod access;
pub mod activity;
pub mod arcs;
pub mod comb;
pub mod design;
pub mod domains;
pub mod drivers;
pub mod footprint;
pub mod global;
pub mod graph;
pub mod layout;
pub mod slots;
pub mod svaeval;
pub mod svastatic;
pub mod units;
pub mod xfree;

pub use access::{Access, AccessBuf, AccessSet, SlotId};
pub use design::{Analysis, AnalysisOptions, DefAnalysis, analyze_def, analyze_design};
pub use units::{Unit, UnitClass, UnitId, UnitOrigin};
