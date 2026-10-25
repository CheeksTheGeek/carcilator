// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Port of V3SharedTmps.h (Verilator 5.053 rev 1838b6ed0)
//!
//! Creates temporary variables that are shared between the scopes of a module: the n-th
//! request with the same name and type from each scope of a module yields the same `AstVar`
//! (which keeps V3Combine able to share their logic). Variables are named
//! `<prefix>_<name>_<n>`.
//!
//! Not ported: the process-wide uniqueness check of prefixes (`s_prefixes`, V3SharedTmps.h
//! constructor), as test binaries run a pass more than once per process.

use std::collections::HashMap;

use carc_ast::{Ast, DTypeTable, NodeId, VSigning, VVarType};
use carc_util::FileLineId;

/// Temporaries are identified by their module, name and data type (identity).
type Key = (NodeId, String, NodeId);

#[derive(Default)]
struct Tmps {
    /// Variables created so far.
    varps: Vec<NodeId>,
    /// Number of variables used by each scope.
    n_used: HashMap<NodeId, usize>,
}

/// `V3SharedTmps`.
pub struct SharedTmps {
    prefix: String,
    var_type: VVarType,
    tmps: HashMap<Key, Tmps>,
    /// Number of variables created, used to make unique names.
    n_vars: usize,
    /// Number of temporaries using an existing variable.
    pub n_reused: usize,
}

impl SharedTmps {
    pub fn new(prefix: &str, var_type: VVarType) -> SharedTmps {
        assert!(prefix.starts_with("__V"), "Prefix must start with '__V'");
        assert!(!prefix.ends_with('_'), "Prefix must not end with '_'");
        SharedTmps {
            prefix: prefix.to_string(),
            var_type,
            tmps: HashMap::new(),
            n_vars: 0,
            n_reused: 0,
        }
    }

    /// Create a new temporary of type `dtypep` in `scopep`, and return its `AstVarScope`
    /// (V3SharedTmps.h `make`).
    pub fn make(
        &mut self,
        ast: &mut Ast,
        flp: FileLineId,
        scopep: NodeId,
        dtypep: NodeId,
        name: &str,
    ) -> NodeId {
        let modp = ast.scope_data(scopep).modp.expect("Scope without module");
        let tmps = self
            .tmps
            .entry((modp, name.to_string(), dtypep))
            .or_default();
        let n_used = tmps.n_used.entry(scopep).or_insert(0);
        let n = *n_used;
        *n_used += 1;
        if n < tmps.varps.len() {
            self.n_reused += 1;
        } else {
            let mut unique_name = format!("{}_", self.prefix);
            if !name.is_empty() {
                unique_name.push_str(name);
                unique_name.push('_');
            }
            unique_name.push_str(&self.n_vars.to_string());
            self.n_vars += 1;
            let varp = ast.new_var(flp, self.var_type, &unique_name, dtypep);
            ast.add_op1p(modp, varp); // modp()->addStmtsp
            tmps.varps.push(varp);
        }
        let varp = tmps.varps[n];
        let vscp = ast.new_var_scope(flp, scopep, varp);
        ast.add_op1p(scopep, vscp); // scopep->addVarsp
        vscp
    }

    /// Same as [`make`](Self::make), but with a 2-state unsigned packed type of the given
    /// `width`.
    pub fn make_bits(
        &mut self,
        ast: &mut Ast,
        dt: &mut DTypeTable,
        flp: FileLineId,
        scopep: NodeId,
        width: i32,
        name: &str,
    ) -> NodeId {
        let sfl = ast.fileline(scopep);
        let dtypep = dt.find_bit(ast, sfl, width, width, VSigning::UNSIGNED);
        self.make(ast, flp, scopep, dtypep, name)
    }
}
