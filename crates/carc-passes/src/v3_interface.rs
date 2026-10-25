//! Port of V3Interface.cpp (Verilator 5.053 rev 1838b6ed0)
//!
//! Interface references for tracing and VPI. Ported: `InlineIntfRefVisitor` and
//! `V3Interface::interfaceAll` (V3Interface.cpp:34-97). The caller gates the pass on
//! `opts.trace() || opts.vpi()` (Verilator.cpp).

use carc_ast::{Ast, NodeId, NodeKind, UserGuard, Visitor};

use crate::Ctx;
use crate::astutil::{add_child, child, children};

/// Track interface references under the Cell they reference.
struct InlineIntfRefVisitor {
    /// `AstVar::user1p()`: the AstCell which this Var points to.
    user1: UserGuard<1, Option<NodeId>>,
    /// Scope name.
    scope: String,
}

impl Visitor for InlineIntfRefVisitor {
    // V3Interface.cpp:42
    fn visit_netlist(&mut self, ast: &mut Ast, id: NodeId) {
        // topModulep(): first module in the list
        if let Some(top) = child(ast, id, "modulesp") {
            ast.iterate_children(self, top);
        }
    }

    // V3Interface.cpp:43
    fn visit_cell(&mut self, ast: &mut Ast, nodep: NodeId) {
        let saved = self.scope.clone();
        if self.scope.is_empty() {
            self.scope = ast.name(nodep).to_string();
        } else {
            self.scope.push_str("__DOT__");
            self.scope.push_str(ast.name(nodep));
        }

        let modp = ast.cell_data(nodep).modp;
        // Pass Cell pointers down to the next module
        for pinp in children(ast, nodep, "pinsp") {
            let Some(varp) = ast.pin_data(pinp).mod_varp else {
                continue;
            };
            let Some(varrefp) =
                child(ast, pinp, "exprp").filter(|&e| ast.kind(e) == NodeKind::VarRef)
            else {
                continue;
            };

            let Some(from_varp) = ast.var_ref_data(varrefp).varp else {
                continue;
            };
            let Some(irdtp) = ast
                .dtype(from_varp)
                .filter(|&d| ast.kind(d) == NodeKind::IfaceRefDType)
            else {
                continue;
            };

            let cellp = match self.user1.get(from_varp) {
                Some(c) => Some(c),
                None => ast.iface_ref_d_type_data(irdtp).cellp,
            };
            let Some(cellp) = cellp else {
                continue;
            };
            *self.user1.get_mut(varp) = Some(cellp);
            let alias = format!("{}__DOT__{}", self.scope, ast.name(pinp));
            // Prefer the port's own dtype; the source may have no modport
            let port_irdtp = ast
                .dtype(varp)
                .filter(|&d| ast.kind(d) == NodeKind::IfaceRefDType);
            let modport_name = ast
                .iface_ref_d_type_data(port_irdtp.unwrap_or(irdtp))
                .modport_name
                .clone();
            let flp = ast.fileline(pinp);
            let pin_name = ast.name(pinp).to_string();
            let refp = ast.new_node(NodeKind::IntfRef, flp);
            {
                let d = ast.intf_ref_data_mut(refp);
                d.name = alias;
                d.parent_name = self.scope.clone();
                d.base_name = pin_name;
                d.modport_name = modport_name;
            }
            add_child(ast, cellp, "intfRefsp", refp);
        }

        if let Some(modp) = modp {
            ast.iterate_children(self, modp);
        }
        self.scope = saved;
    }

    //--------------------
    fn visit_node_expr(&mut self, _ast: &mut Ast, _id: NodeId) {} // Accelerate
    fn visit_node_stmt(&mut self, _ast: &mut Ast, _id: NodeId) {} // Accelerate
}

/// `V3Interface::interfaceAll` (V3Interface.cpp:92).
pub fn interface_all(ast: &mut Ast, netlist: NodeId, _ctx: &mut Ctx) {
    let mut v = InlineIntfRefVisitor {
        user1: ast.user_in_use::<1, Option<NodeId>>(),
        scope: String::new(),
    };
    ast.accept(&mut v, netlist);
}
