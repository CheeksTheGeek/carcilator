// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The AST builder: turns a compiled slang [`Design`] into the Carcilator `Netlist`, shaped
//! like Verilator's tree right after `V3Width` + `widthCommit` (so the unary/binary
//! operators are already chosen in their signed variants, operands are extended to the
//! context width and every node carries its final data type).
//!
//! Layout of the work:
//! * [`module`]: module selection (one module per distinct parameterisation, named the way
//!   `V3Param` names them), ports, cells and pins, module-level members;
//! * [`dtype`]: slang `Type` to Verilator data types and the `TYPETABLE`;
//! * [`expr`]: expressions, including the width/extension decisions;
//! * [`stmt`]: procedural blocks and statements;
//! * [`widthmin`]: the IEEE 1800 11.6 self-determined width recipe;
//! * [`sha512`]: the digest `V3Param` uses to shorten long module names.

use std::collections::{HashMap, HashSet};

use carc_ast::{Ast, DTypeTable, NodeId, NodeKind, VTimescale};
use carc_util::{Code, Diag, FileLineId, Severity};
use sv_lang::{Design, SourceSpan, SyntaxTree};

mod dtype;
mod expr;
mod module;
mod sha512;
mod stmt;
pub mod widthmin;

/// State shared by every builder module.
pub(crate) struct Builder<'a, 'd> {
    pub(crate) design: &'d Design,
    pub(crate) ast: &'a mut Ast,
    pub(crate) diag: &'a mut Diag,
    pub(crate) dtt: DTypeTable,
    /// The syntax trees of the design (for parameter default text).
    pub(crate) trees: Vec<SyntaxTree>,
    /// VAR nodes of the module currently being built, by slang symbol name.
    pub(crate) vars: HashMap<String, NodeId>,
    /// Used digest prefixes for parameter values (`V3Param::valueSuffixesSet`).
    pub(crate) value_suffixes: HashSet<String>,
    /// Used digest prefixes for long module names (`V3Param::longSuffixesSet`).
    pub(crate) long_suffixes: HashSet<String>,
    /// Memo for `digest_suffix`: text to the suffix chosen for it.
    pub(crate) suffix_memo: HashMap<(bool, String), String>,
    /// Interned array/struct data types, by a structural key.
    pub(crate) agg_cache: HashMap<String, NodeId>,
}

impl<'a, 'd> Builder<'a, 'd> {
    /// The `FileLineId` of the start of `span` (`NONE` if slang has no location for it).
    pub(crate) fn fl(&mut self, span: SourceSpan) -> FileLineId {
        match self.design.session().resolve_location(span.start) {
            Some(loc) => {
                let (l, c) = (loc.line as u32, loc.column as u32);
                self.diag
                    .files
                    .intern(&crate::compile::display_name(&loc.file), l, c, l, c)
            }
            None => FileLineId::NONE,
        }
    }

    /// `%Error-UNSUPPORTED: <loc>: Unsupported in carcilator M1: <what>`; the build goes on.
    pub(crate) fn unsupported(&mut self, fl: FileLineId, what: &str) {
        self.diag.emit(
            Severity::Error,
            Some(Code::Unsupported),
            fl,
            &format!("Unsupported in carcilator M1: {what}"),
        );
    }
}

/// Build the `Netlist` for `design` into `ast` and return its node.
///
/// The netlist holds one `MODULE` per distinct instance body, the `__024unit` and
/// `__Vconstpool` packages and the `TYPETABLE`. Constructs outside the supported subset
/// emit `%Error-UNSUPPORTED` through `diag` and are skipped.
pub fn build_netlist(design: &Design, ast: &mut Ast, diag: &mut Diag) -> NodeId {
    let netlist = ast.new_node(NodeKind::Netlist, FileLineId::NONE);
    let typetable = ast.new_node(NodeKind::TypeTable, FileLineId::NONE);
    {
        let d = ast.netlist_data_mut(netlist);
        d.timeunit = VTimescale::TS_1PS;
        d.timeprecision = VTimescale::TS_1PS;
        d.type_tablep = Some(typetable);
    }
    let mut b = Builder {
        design,
        ast,
        diag,
        dtt: DTypeTable::new(typetable),
        trees: design.syntax_trees(),
        vars: HashMap::new(),
        value_suffixes: HashSet::new(),
        long_suffixes: HashSet::new(),
        suffix_memo: HashMap::new(),
        agg_cache: HashMap::new(),
    };
    b.build_modules(netlist);
    b.ast.add_op3p(netlist, typetable);
    netlist
}
