// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Generated `Visitor` trait and kind dispatch.
#![allow(clippy::all, missing_docs)]

use crate::{Ast, NodeId, NodeKind};

/// Upcast helper so default `visit_*` bodies can hand `&mut self` to
/// `Ast::iterate_children` as a trait object. Blanket-implemented; users never
/// implement it.
pub trait AsVisitorDyn {
    fn as_visitor_dyn(&mut self) -> &mut dyn Visitor;
}

impl<T: Visitor> AsVisitorDyn for T {
    fn as_visitor_dyn(&mut self) -> &mut dyn Visitor {
        self
    }
}

include!(concat!(env!("OUT_DIR"), "/visitor_gen.rs"));
