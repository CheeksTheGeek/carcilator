// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Tree dump in Verilator's `--dump-tree-addrids` text format.
//!
//! Ports `AstNode::dumpTree` (V3Ast.cpp:1465), `AstNode::dump` (V3AstNodes.cpp:488),
//! `AstNodeDType::dumpSmall` (:2771), `V3Global::ptrToId` (V3Global.cpp:227),
//! `FileLine::filenameLetters/firstColumnLetters` (V3FileLine.cpp) and the per-class
//! `dump()` overrides for the kinds listed in [`Ast::dump_node`].
//!
//! Coverage is partial by design: the kinds without a dedicated arm print only the base
//! line, and `TypeTable` / non-`BasicDType` data types do not print their detail. Everything
//! the committed `cellsort` fixture exercises is exact. `V3Number::ascii()` goes through the
//! `V3Number` placeholder (see `number.rs`).

use std::collections::HashMap;
use std::fmt::Write as _;

use carc_util::FileLineTable;

use crate::data::*;
use crate::{Ast, NodeId, NodeKind};

/// `V3Global::m_ptrToId`: short stable names for node addresses (`ptrToId`).
#[derive(Debug, Default)]
pub struct PtrIds {
    map: HashMap<Option<NodeId>, String>,
}

impl PtrIds {
    pub fn new() -> PtrIds {
        PtrIds::default()
    }

    /// `ptrToId(p)`: the first sighting of a pointer (null included) takes the id
    /// `map.size()` after insertion; later sightings reuse the string.
    pub fn id(&mut self, p: Option<NodeId>) -> String {
        if let Some(s) = self.map.get(&p) {
            return s.clone();
        }
        let s = if p.is_some() {
            let mut id = self.map.len() + 1;
            let mut s = String::from("(");
            loop {
                s.push((b'A' + (id % 26) as u8) as char);
                id /= 26;
                if id == 0 {
                    break;
                }
            }
            s.push(')');
            s
        } else {
            "0".to_string()
        };
        self.map.insert(p, s.clone());
        s
    }
}

/// `V3OutFormatter::quoteNameControls` (V3File.cpp:928), C-style language.
fn quote_name_controls(name: &str) -> String {
    let mut out = String::new();
    for c in name.bytes() {
        match c {
            b'\\' | b'"' => {
                out.push('\\');
                out.push(c as char);
            }
            b'\n' => out.push_str("\\n"),
            b'\r' => out.push_str("\\r"),
            b'\t' => out.push_str("\\t"),
            0x20..=0x7e => out.push(c as char),
            _ => {
                let _ = write!(out, "\\{}{}{}", (c >> 6) & 3, (c >> 3) & 7, c & 7);
            }
        }
    }
    out
}

/// `FileLine::filenameLetters` (base 26, most significant letter first).
fn filename_letters(mut n: u32) -> String {
    let mut rev = Vec::new();
    loop {
        rev.push((b'a' + (n % 26) as u8) as char);
        n /= 26;
        if n == 0 {
            break;
        }
    }
    rev.iter().rev().collect()
}

/// `FileLine::firstColumnLetters`.
fn column_letters(col: u32) -> String {
    let mut s = String::new();
    s.push((b'a' + ((col / 26) % 26) as u8) as char);
    s.push((b'a' + (col % 26) as u8) as char);
    s
}

/// `AstNode::hasDType()` overrides.
fn has_dtype(k: NodeKind) -> bool {
    k.is_node_d_type()
        || k.is_node_expr()
        || k.is_node_assign()
        || matches!(
            k,
            NodeKind::EnumItem
                | NodeKind::TraceDecl
                | NodeKind::TraceInc
                | NodeKind::ClassExtends
                | NodeKind::PropSpec
                | NodeKind::Typedef
                | NodeKind::Var
                | NodeKind::VarScope
                | NodeKind::Func
                | NodeKind::Let
                | NodeKind::Property
                | NodeKind::Sequence
                | NodeKind::With
        )
}

/// The `NodeModule` members `AstNodeModule::dump` prints.
struct ModInfo {
    level: i32,
    depth: i32,
    mod_public: bool,
    in_library: bool,
    ctor_var_reset: bool,
    dead: bool,
    recursive: bool,
    recursive_clone: bool,
    parameterized_template: bool,
    verilator_lib: bool,
    lifetime: VLifetime,
    timeunit: VTimescale,
    libname: String,
}

macro_rules! mod_info {
    ($data:expr, $($v:ident),+) => {
        match $data {
            $(NodeData::$v(d) => Some(ModInfo {
                level: d.level,
                depth: d.depth,
                mod_public: d.mod_public,
                in_library: d.in_library,
                ctor_var_reset: d.ctor_var_reset,
                dead: d.dead,
                recursive: d.recursive,
                recursive_clone: d.recursive_clone,
                parameterized_template: d.parameterized_template,
                verilator_lib: d.verilator_lib,
                lifetime: d.lifetime,
                timeunit: d.timeunit,
                libname: d.libname.clone(),
            }),)+
            _ => None,
        }
    };
}

impl Ast {
    fn data_of(&self, id: NodeId) -> &NodeData {
        &self.data[id.index()]
    }

    /// `AstNode::name()` for the kinds whose name is not a plain `name` member.
    fn dump_name(&self, id: NodeId) -> String {
        match self.data_of(id) {
            NodeData::BasicDType(d) => d.keyword.ascii().to_string(),
            NodeData::Netlist(_) => "$root".to_string(),
            NodeData::Const(d) => d.num.ascii(),
            other => other.name().unwrap_or("").to_string(),
        }
    }

    /// `AstNodeDType::dumpSmall` (V3AstNodes.cpp:2771). Basic and array data types are
    /// modelled; other data types print `(?)`.
    fn dump_small(&self, id: NodeId) -> String {
        match self.data_of(id) {
            NodeData::BasicDType(d) => {
                let kwd = d.keyword;
                Self::dump_small_common(
                    d.generic,
                    d.numeric,
                    d.width,
                    d.width_min,
                    kwd.is_double(),
                    kwd.is_string(),
                )
            }
            NodeData::PackArrayDType(d) => {
                let mut s = Self::dump_small_common(
                    d.generic,
                    d.numeric,
                    d.width,
                    d.width_min,
                    false,
                    false,
                );
                s.push('p');
                s.push_str(&self.array_decl_range(id));
                s
            }
            NodeData::UnpackArrayDType(d) => {
                let mut s = Self::dump_small_common(
                    d.generic,
                    d.numeric,
                    d.width,
                    d.width_min,
                    false,
                    false,
                );
                s.push_str(if d.is_compound { "uc" } else { "u" });
                s.push_str(&self.array_decl_range(id));
                s
            }
            _ => "(?)".to_string(),
        }
    }

    /// `declRange()` of an array data type, from its `Range` child's constant bounds.
    fn array_decl_range(&self, id: NodeId) -> String {
        let Some(r) = self.op2p(id) else {
            return "[norg]".to_string();
        };
        match (
            self.const_value(self.op1p(r)),
            self.const_value(self.op2p(r)),
        ) {
            (Some(l), Some(rt)) => format!("[{l}:{rt}]"),
            _ => "[norg]".to_string(),
        }
    }

    /// The `(G/sw8)` part shared by every `AstNodeDType::dumpSmall`.
    fn dump_small_common(
        generic: bool,
        numeric: VSigning,
        width: i32,
        width_min: i32,
        double: bool,
        string: bool,
    ) -> String {
        let width_sized = width_min == 0 || width_min == width;
        let mut s = String::from("(");
        if generic {
            s.push_str("G/");
        }
        if numeric.is_signed() && !double {
            s.push('s');
        }
        if numeric.is_nosign() {
            s.push('n');
        }
        if double {
            s.push('d');
        }
        if string {
            s.push_str("str");
        }
        if !double && !string {
            s.push('w');
            if !width_sized {
                s.push('u');
            }
            let _ = write!(s, "{width}");
        }
        if !width_sized {
            let _ = write!(s, "/{width_min}");
        }
        s.push(')');
        s
    }

    fn const_value(&self, id: Option<NodeId>) -> Option<i64> {
        match self.data_of(id?) {
            NodeData::Const(d) => Some(d.num.to_squad()),
            _ => None,
        }
    }

    /// One node's `dump()` line, without indent or the `N:` prefixes. Pointer ids are
    /// handed out in the same order as the C++ stream evaluation.
    pub fn dump_node(&self, id: NodeId, fls: &FileLineTable, ids: &mut PtrIds) -> String {
        let kind = self.kind(id);
        let mut s = String::new();
        // AstNode::dump (V3AstNodes.cpp:488)
        let _ = write!(s, "{} {}", kind.name().to_uppercase(), ids.id(Some(id)));
        let fl = self.fileline(id);
        let _ = write!(
            s,
            " {{{}{}{}}}",
            filename_letters(fls.file_number(fl)),
            fls.last_lineno(fl),
            column_letters(fls.first_column(fl))
        );
        if has_dtype(kind) {
            match self.dtype(id) {
                Some(dt) if dt == id => s.push_str(" @dt=this@"),
                other => {
                    let _ = write!(s, " @dt={}@", ids.id(other));
                }
            }
            if let Some(dt) = self.dtype(id) {
                s.push_str(&self.dump_small(dt));
            }
        }
        let name = self.dump_name(id);
        if !name.is_empty() {
            if kind == NodeKind::Const {
                let _ = write!(s, "  {name}");
            } else {
                let _ = write!(s, "  {}", quote_name_controls(&name));
            }
        }
        self.dump_extra(id, fls, ids, &mut s);
        s
    }

    /// Per-class `dump()` additions, base class first (derived appended after super).
    fn dump_extra(&self, id: NodeId, fls: &FileLineTable, ids: &mut PtrIds, s: &mut String) {
        let kind = self.kind(id);
        let data = self.data_of(id);
        // Super classes
        if kind.is_node_d_type() {
            // AstNodeDType::dump (V3AstNodes.cpp:2758); virtRefDTypep not modelled.
            if let NodeData::BasicDType(d) = data
                && d.generic
            {
                s.push_str(" [GENERIC]");
            }
        }
        if kind.is_node_procedure() {
            // AstNodeProcedure::dump (:3321)
            let (susp, nprc) = match data {
                NodeData::Always(d) => (d.suspendable, d.need_process),
                NodeData::Initial(d) => (d.suspendable, d.need_process),
                _ => (false, false),
            };
            if susp {
                s.push_str(" [SUSP]");
            }
            if nprc {
                s.push_str(" [NPRC]");
            }
        }
        if kind.is_node_block() {
            // AstNodeBlock::dump (:2467)
            let unnamed = match data {
                NodeData::Begin(d) => d.unnamed,
                _ => false,
            };
            if unnamed {
                s.push_str(" [UNNAMED]");
            }
        }
        if kind.is_node_assign() {
            // AstNodeAssign::dump (:2455)
            if let Some(t) = self.op3p(id) {
                let _ = write!(s, " [TIMING={}]", ids.id(Some(t)));
            }
        }
        if kind.is_node_var_ref() {
            // AstNodeVarRef::dump (:3442)
            let (pkg, access) = match data {
                NodeData::VarRef(d) => (d.class_or_packagep, d.access),
                NodeData::VarXRef(d) => (d.class_or_packagep, d.access),
                _ => (None, VAccess::READ),
            };
            if let Some(p) = pkg {
                let _ = write!(s, " pkg={}", ids.id(Some(p)));
            }
            let _ = write!(s, " {} ", access.arrow());
        }
        if kind.is_node_module()
            && let Some(m) = mod_info!(
                data,
                Class,
                ClassPackage,
                Iface,
                Module,
                NotFoundModule,
                Package,
                Primitive
            )
        {
            // AstNodeModule::dump (:3275)
            let _ = write!(s, "  L{} D{}", m.level, m.depth);
            for (on, txt) in [
                (m.mod_public, " [P]"),
                (m.in_library, " [LIB]"),
                (m.ctor_var_reset, " [CVRESET]"),
                (m.dead, " [DEAD]"),
            ] {
                if on {
                    s.push_str(txt);
                }
            }
            if m.recursive_clone {
                s.push_str(" [RECURSIVE-CLONE]");
            } else if m.recursive {
                s.push_str(" [RECURSIVE]");
            }
            if m.parameterized_template {
                s.push_str(" [PAR-TEMPL]");
            }
            if m.verilator_lib {
                s.push_str(" [VERILATOR-LIB]");
            }
            if m.lifetime != VLifetime::NONE {
                let _ = write!(s, " [{}] ", m.lifetime.ascii());
            }
            let _ = write!(s, " [{}]", m.timeunit.ascii());
            if m.libname != "work" {
                let _ = write!(s, " libname={}", m.libname);
            }
        }
        if let NodeData::If(d) = data {
            // AstNodeIf::dump (:3255) then AstIf::dump (:1892); `verilogKwd()` is empty here.
            if d.is_bounds_check {
                s.push_str(" [BOUNDS]");
            }
            if d.branch_pred != VBranchPred::UNKNOWN {
                let _ = write!(s, " [{}]", d.branch_pred.ascii_short());
            }
            s.push(' ');
            for (on, txt) in [
                (d.priority_pragma, " [PRI]"),
                (d.unique_pragma, " [UNQ]"),
                (d.unique0_pragma, " [UNQ0]"),
            ] {
                if on {
                    s.push_str(txt);
                }
            }
        }
        // Leaf classes
        match data {
            NodeData::Active(d) => {
                s.push_str(" => ");
                match d.sentreep {
                    Some(t) => s.push_str(&self.dump_node(t, fls, ids)),
                    None => s.push_str("UNLINKED"),
                }
            }
            NodeData::Always(d) => {
                if d.keyword != VAlwaysKwd::ALWAYS {
                    let _ = write!(s, " [{}]", d.keyword.ascii());
                }
            }
            NodeData::BasicDType(d) => {
                let _ = write!(s, " kwd={}", d.keyword.ascii());
                if d.nrange.ranged && self.op1p(id).is_none() {
                    let _ = write!(s, " range=[{}:{}]", d.nrange.left, d.nrange.right);
                }
            }
            NodeData::Begin(d) => {
                if d.implied {
                    s.push_str(" [IMPLIED]");
                }
                if d.need_process {
                    s.push_str(" [NPRC]");
                }
            }
            NodeData::Case(d) => {
                let _ = write!(s, " [{}]", d.case_type.ascii());
                for (on, txt) in [
                    (d.full_pragma, " [FULL]"),
                    (d.parallel_pragma, " [PAR]"),
                    (d.priority_pragma, " [PRI]"),
                    (d.unique_pragma, " [UNQ]"),
                    (d.unique0_pragma, " [UNQ0]"),
                ] {
                    if on {
                        s.push_str(txt);
                    }
                }
            }
            NodeData::Cell(d) => {
                if d.recursive {
                    s.push_str(" [RECURSIVE]");
                }
                if d.array_idx >= 0 {
                    let _ = write!(s, " [ARRAYIDX={}]", d.array_idx);
                }
                match d.modp {
                    Some(m) => {
                        s.push_str(" -> ");
                        s.push_str(&self.dump_node(m, fls, ids));
                    }
                    None => {
                        let _ = write!(s, " ->UNLINKED:{}", d.mod_name);
                    }
                }
            }
            NodeData::Netlist(d) => {
                if d.timescale_specified {
                    s.push_str(" [TIMESCALES]");
                }
                let _ = write!(s, " [{}/{}]", d.timeunit.ascii(), d.timeprecision.ascii());
                if !d.resolved_top_module_name.is_empty() {
                    let _ = write!(s, " top={}", d.resolved_top_module_name);
                }
                for n in &d.l2_names {
                    let _ = write!(s, " l2Name={n}");
                }
            }
            NodeData::Pin(d) => {
                match d.mod_varp {
                    Some(v) => {
                        s.push_str(" -> ");
                        s.push_str(&self.dump_node(v, fls, ids));
                    }
                    None => s.push_str(" ->UNLINKED"),
                }
                if d.param {
                    s.push_str(" [PAR]");
                }
                if !d.param_path.is_empty() {
                    let _ = write!(s, " paramPath={}", d.param_path);
                }
                if d.sv_dot_name {
                    s.push_str(" [.n]");
                }
                if d.sv_implicit {
                    s.push_str(" [.SV]");
                }
            }
            NodeData::Range(d) => {
                if d.from_bracket {
                    s.push_str(" [FB]");
                }
                let l = self.const_value(self.op1p(id));
                let r = self.const_value(self.op2p(id));
                if let (Some(l), Some(r)) = (l, r)
                    && l < r
                {
                    s.push_str(" [ASCENDING]");
                }
            }
            NodeData::Scope(d) => {
                let _ = write!(s, " [abovep={}]", ids.id(d.above_scopep));
                let _ = write!(s, " [cellp={}]", ids.id(d.above_cellp));
                let _ = write!(s, " [modp={}]", ids.id(d.modp));
            }
            NodeData::Sel(d) => {
                let _ = write!(s, " widthConst={}", d.width_const);
                if d.decl_range.ranged {
                    let _ = write!(s, " decl{}]", d.decl_range.ascii());
                    if d.decl_el_width != 1 {
                        let _ = write!(s, "/{}", d.decl_el_width);
                    }
                }
            }
            NodeData::SelBit(d) => {
                let _ = write!(s, " {}", d.access.arrow());
            }
            NodeData::SenItem(d) => {
                let _ = write!(s, " [{}]", d.edge_type.ascii());
            }
            NodeData::Var(d) => self.dump_var(d, s),
            NodeData::VarRef(d) => match (d.var_scopep, d.varp) {
                (Some(vs), _) => s.push_str(&self.dump_node(vs, fls, ids)),
                (None, Some(v)) => s.push_str(&self.dump_node(v, fls, ids)),
                _ => s.push_str("UNLINKED"),
            },
            NodeData::VarScope(d) => {
                if d.trace {
                    s.push_str(" [T]");
                }
                if let Some(sc) = d.scopep {
                    let _ = write!(s, " [scopep={}]", ids.id(Some(sc)));
                }
                match d.varp {
                    Some(v) => {
                        s.push_str(" -> ");
                        s.push_str(&self.dump_node(v, fls, ids));
                    }
                    None => s.push_str(" ->UNLINKED"),
                }
            }
            _ => {}
        }
    }

    /// `AstVar::dump` (V3AstNodes.cpp:4493); the flags this payload models.
    fn dump_var(&self, d: &VarData, s: &mut String) {
        if d.lib_inout_id != 0 {
            let _ = write!(s, " libInoutId={}", d.lib_inout_id);
        }
        if d.lib_inout_enable {
            s.push_str(" [LIBINOUTEN]");
        }
        if d.direction.is_any() {
            let _ = write!(s, " {}", d.direction.ascii());
        }
        if d.decl_direction != d.direction {
            let _ = write!(s, " dd={}", d.direction.ascii());
        }
        let inout = d.direction == VDirection::INOUT;
        let writable = matches!(d.direction, VDirection::OUTPUT | VDirection::INOUT);
        let primary = if inout {
            " [PIO]"
        } else if writable {
            " [PO]"
        } else {
            " [PI]"
        };
        for (on, txt) in [
            (d.const_pool_entry, " [CONSTPOOL]"),
            (d.covergroup_ref_member, " [CGREF]"),
            (d.embedded_covergroup, " [EMBCG]"),
            (d.sc, " [SC]"),
            (d.primary_io, primary),
            (d.primary_clock, " [PCLK]"),
            (d.is_const, " [CONST]"),
            (d.is_pullup, " [PULLUP]"),
            (d.is_pulldown, " [PULLDOWN]"),
            (d.is_iface_array_split, " [IFACEARRAYSPLIT]"),
            (d.sig_public, " [P]"),
            (d.sig_user_rd_public, " [PRD]"),
            (d.sig_user_rw_public, " [PWR]"),
            (d.is_internal, " [INTERNAL]"),
            (d.used_loop_idx, " [LOOPIDX]"),
        ] {
            if on {
                s.push_str(txt);
            }
        }
        if d.rand != VRandAttr::NONE {
            let _ = write!(s, " [{}]", d.rand.ascii());
        }
        if d.func_return {
            s.push_str(" [FUNCRTN]");
        } else if d.func_local {
            s.push_str(" [FUNC]");
        }
        if d.has_user_init {
            s.push_str(" [UINIT]");
        }
        if d.lifetime != VLifetime::NONE {
            let _ = write!(s, " [{}] ", d.lifetime.ascii());
        }
        let _ = write!(s, " {}", d.var_type.ascii());
    }

    /// `AstNode::dumpTree`: this node, then its op1..op4 lists, each element recursed
    /// with `indent + "N:"`. Does not follow this node's own `next`.
    pub fn dump_tree(
        &self,
        id: NodeId,
        fls: &FileLineTable,
        ids: &mut PtrIds,
        indent: &str,
        out: &mut String,
    ) {
        let _ = writeln!(out, "{indent} {}", self.dump_node(id, fls, ids));
        for n in 1..=4usize {
            let child_indent = format!("{indent}{n}:");
            for c in self.op_list(id, n) {
                self.dump_tree(c, fls, ids, &child_indent, out);
            }
        }
    }

    /// `AstNode::dumpTreeAndNext`.
    pub fn dump_tree_and_next(
        &self,
        id: NodeId,
        fls: &FileLineTable,
        ids: &mut PtrIds,
        indent: &str,
        out: &mut String,
    ) {
        let mut cur = Some(id);
        while let Some(c) = cur {
            self.dump_tree(c, fls, ids, indent, out);
            cur = self.next(c);
        }
    }

    /// `AstNode::dumpTreeFile` text: header line plus the tree, with a fresh id table.
    pub fn dump_tree_file(&self, root: NodeId, fls: &FileLineTable) -> String {
        let mut out = format!(
            "Verilator Tree Dump (format 0x3900) from <e{}> to <e{}>\n",
            self.edit_count_last(),
            self.edit_count_global()
        );
        let mut ids = PtrIds::new();
        self.dump_tree(root, fls, &mut ids, "    ", &mut out);
        out
    }
}
