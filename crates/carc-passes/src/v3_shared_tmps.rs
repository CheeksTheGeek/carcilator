//! Port of V3SharedTmps.h (Verilator 5.053 rev 1838b6ed0)
//!
//! Temporaries shared between the scopes of one module. The n-th request with the same name
//! and type from each scope of a module yields the same `AstVar`; a scope never gets the same
//! `AstVar` twice. Data types are compared by identity (V3SharedTmps.h:50-60).
//!
//! Not ported: the process-wide uniqueness check of prefixes (`s_prefixes`), the `m_nReused`
//! counter.

use std::collections::HashMap;

use carc_ast::{Ast, DTypeTable, NodeId, NodeKind, VSigning, VVarType};
use carc_util::FileLineId;

use crate::astutil::{add_child, new_var};

#[derive(Default)]
struct Tmps {
    /// Variables created so far.
    varps: Vec<NodeId>,
    /// Number of variables used by each scope.
    n_used: HashMap<NodeId, usize>,
}

pub struct SharedTmps {
    /// Prefix of all variable names.
    prefix: String,
    /// Type of all variables.
    var_type: VVarType,
    /// The temporaries created so far, by (module, name, dtype).
    tmps: HashMap<(NodeId, String, NodeId), Tmps>,
    /// Number of variables created, used to make unique names.
    n_vars: usize,
}

impl SharedTmps {
    /// `V3SharedTmps{prefix, varType}`.
    pub fn new(prefix: &str, var_type: VVarType) -> SharedTmps {
        assert!(prefix.starts_with("__V"), "Prefix must start with '__V'");
        assert!(!prefix.ends_with('_'), "Prefix must not end with '_'");
        SharedTmps {
            prefix: prefix.to_string(),
            var_type,
            tmps: HashMap::new(),
            n_vars: 0,
        }
    }

    /// `make(flp, scopep, dtypep, name)` (V3SharedTmps.h:115): a new temporary of type `dtypep`
    /// in `scopep`, returning its `AstVarScope`.
    pub fn make(
        &mut self,
        ast: &mut Ast,
        fl: FileLineId,
        scopep: NodeId,
        dtypep: NodeId,
        name: &str,
    ) -> NodeId {
        let modp = ast.scope_data(scopep).modp.expect("scope modp");
        let tmps = self
            .tmps
            .entry((modp, name.to_string(), dtypep))
            .or_default();
        let n = {
            let slot = tmps.n_used.entry(scopep).or_insert(0);
            let n = *slot;
            *slot += 1;
            n
        };
        if n >= tmps.varps.len() {
            let mut unique_name = format!("{}_", self.prefix);
            if !name.is_empty() {
                unique_name.push_str(name);
                unique_name.push('_');
            }
            unique_name.push_str(&self.n_vars.to_string());
            self.n_vars += 1;
            let varp = new_var(ast, fl, self.var_type, &unique_name, Some(dtypep));
            add_child(ast, modp, "stmtsp", varp);
            tmps.varps.push(varp);
        }
        let varp = tmps.varps[n];
        let vscp = ast.new_node(NodeKind::VarScope, fl);
        {
            let d = ast.var_scope_data_mut(vscp);
            d.scopep = Some(scopep);
            d.varp = Some(varp);
            // AstVarScope ctor defaults (V3AstNodeOther.h:2778), as in V3Scope
            d.trace = true;
            d.optimize_life_post = false;
            d.fork_by_value = false;
        }
        ast.dtype_from(vscp, varp);
        add_child(ast, scopep, "varsp", vscp);
        vscp
    }

    /// Same as [`SharedTmps::make`], but with a 2-state unsigned packed type of `width`.
    pub fn make_width(
        &mut self,
        ast: &mut Ast,
        dt: &mut DTypeTable,
        fl: FileLineId,
        scopep: NodeId,
        width: i32,
        name: &str,
    ) -> NodeId {
        let dtypep = dt.find_bit(ast, fl, width, width, VSigning::UNSIGNED);
        self.make(ast, fl, scopep, dtypep, name)
    }
}
