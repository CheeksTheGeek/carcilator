// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Port of V3Common.cpp (Verilator 5.053 rev 1838b6ed0)
//!
//! Emits `to_string()` helpers for classes, interfaces and structs/unions that
//! are printed with `%p`/`%s`-style format arguments.
//!
//! C++-emission-motivated: the whole pass; the generated functions are C++
//! text (`CStmt` bodies) consumed by the C++ emitter.
//!
//! NOT PORTED: `ToStringVisitor` (V3Common.cpp:34-330: `makeToString`,
//! `makeToStringMiddle`, `makeVlToString`, class/struct visiting). Verilator runs
//! it only when `v3Global.hasPrintedObjects()` (set by V3Width when a
//! class/struct/union is a format argument). Carc has no such global, so
//! [`common_all`] recomputes the gate by scanning for `markPrintedFrom()` classes
//! and `setEmitToString()` structs/unions, and panics (`unimplemented!`) if one is
//! found instead of silently producing a tree that differs from Verilator. The
//! three statistics are always emitted, as in V3Common.cpp:332-335.

use carc_ast::{Ast, NodeId, NodeKind, Visitor};

use crate::Ctx;

/// Finds the objects whose presence makes `hasPrintedObjects()` true.
struct PrintedObjectsFinder {
    found: bool,
}

impl Visitor for PrintedObjectsFinder {
    fn visit_node(&mut self, ast: &mut Ast, nodep: NodeId) {
        match ast.kind(nodep) {
            NodeKind::Class if ast.class_data(nodep).printed_from => self.found = true,
            NodeKind::StructDType if ast.struct_d_type_data(nodep).emit_to_string => {
                self.found = true;
            }
            NodeKind::UnionDType if ast.union_d_type_data(nodep).emit_to_string => {
                self.found = true;
            }
            _ => {}
        }
        ast.iterate_children(self, nodep);
    }
}

/// `V3Common::commonAll` (V3Common.cpp:343).
pub fn common_all(ast: &mut Ast, netlist: NodeId, ctx: &mut Ctx) {
    // ToStringVisitor ctor: V3Common.cpp:324
    let mut finder = PrintedObjectsFinder { found: false };
    ast.iterate_children(&mut finder, netlist);
    if finder.found {
        unimplemented!("V3Common ToStringVisitor (to_string for printed objects) is not ported");
    }
    let stats = &mut ctx.diag.stats;
    stats.add_sum("Optimizations, Class ToString emitted", 0.0);
    stats.add_sum("Optimizations, Interface ToString emitted", 0.0);
    stats.add_sum("Optimizations, Struct/union ToString emitted", 0.0);
}
