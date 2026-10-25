// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Carcilator AST: Verilator-equivalent node arena generated from nodes.spec.
//!
//! Layers:
//! * generated from `nodes.spec`: [`NodeKind`], [`Group`], [`NODE_INFO`], the
//!   `<Kind>Data` payload structs, [`NodeData`] and [`Visitor`];
//! * [`Ast`] (arena.rs): SoA node store with Verilator's `m_op1p..m_op4p`,
//!   `m_nextp`, `m_backp`, `m_headtailp` links;
//! * editing (edit.rs), `user1..user4` (user.rs), `cloneTree` (clone.rs),
//!   consistency checks (broken.rs), the dtype table (dtype.rs) and tree dumps (dump.rs).
//!
//! `Visitor`'s signature (`&mut self, &mut Ast, NodeId`) is final.
#![forbid(unsafe_op_in_unsafe_fn)]

pub mod data;
pub mod kind;
pub mod visitor;

pub mod arena;
pub mod attr;
pub mod broken;
pub mod clone;
pub mod dtype;
pub mod dump;
pub mod edit;
pub mod eval;
pub mod expr_methods;
pub mod load;
pub mod names;
pub mod node_methods;
pub mod number;
pub mod p3_methods;
pub mod props;
pub mod same_tree;
pub mod user;
pub mod value_methods;

use std::num::NonZeroU32;

pub use arena::{Ast, NodeHdr};
pub use attr::*;
pub use data::*;
pub use dtype::DTypeTable;
pub use dump::{DumpUser, PtrIds};
pub use edit::{RelinkKind, Relinker};
pub use eval::VEval;
pub use kind::{
    Arity, FieldInfo, GROUP_INFO, Group, GroupInfo, NODE_INFO, NUM_GROUPS, NUM_KINDS, NodeInfo,
    NodeKind, PtrInfo,
};
pub use number::V3Number;
pub use user::UserGuard;
pub use visitor::{AsVisitorDyn, Visitor};

/// Handle to a node in an [`Ast`] arena (index + 1, never zero).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct NodeId(NonZeroU32);

impl NodeId {
    /// Handle for arena slot `index`.
    pub fn from_index(index: usize) -> NodeId {
        let v = u32::try_from(index + 1).expect("arena exceeds u32 ids");
        NodeId(NonZeroU32::new(v).expect("index + 1 is non-zero"))
    }

    /// Arena slot of this handle.
    pub fn index(self) -> usize {
        (self.0.get() - 1) as usize
    }
}
