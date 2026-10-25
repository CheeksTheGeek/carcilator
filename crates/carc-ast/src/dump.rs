// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Tree dump in Verilator's `--dump-tree-addrids` text format.
//!
//! Ports `AstNode::dumpTree` (V3Ast.cpp:1465), `AstNode::dump` (V3AstNodes.cpp:488),
//! `AstNodeDType::dumpSmall` (:2771), `V3Global::ptrToId` (V3Global.cpp:227),
//! `FileLine::filenameLetters/firstColumnLetters` (V3FileLine.cpp) and the per-class
//! `dump()` overrides for the kinds listed in [`Ast::dump_node`].
//!
//! Every kind observed in the reference dumps (counter, ALU, hierarchy, function/task and
//! `--timing` designs at all ~100 stages, see `tests/load.rs`) is exact; kinds without a
//! dedicated arm print only the base line. [`crate::load`] is the inverse of this module and
//! the two are kept in lock step by the round-trip tests. `V3Number::ascii()` goes through
//! the `V3Number` placeholder (see `number.rs`).

use std::collections::HashMap;
use std::fmt::Write as _;

use carc_util::FileLineTable;

use crate::data::*;
use crate::{Ast, NodeId, NodeKind};

/// `V3Global::m_ptrToId`: short stable names for node addresses (`ptrToId`).
#[derive(Debug, Default)]
pub struct PtrIds {
    map: HashMap<Option<NodeId>, String>,
    /// Labels fixed by a loaded dump ([`Ast::dump_tree_file`] fills it).
    preset: HashMap<NodeId, String>,
    /// `AstNetlist::m_constOrigParamNames` copy used for `AstConst::dump`'s
    /// ` origParamName=`; filled by [`Ast::dump_tree_file`].
    orig_param_names: HashMap<NodeId, String>,
    /// `AstRefDType::dump`'s `s_recursing` guard.
    recursing: bool,
    /// Next candidate number for a fresh label (labels skipped because a loaded dump owns
    /// them must not be handed out twice).
    next_fresh: usize,
}

/// A `userN` value as `AstNode::dump` shows it (`VNUser::dumpStr`): `#<int>` or a pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DumpUser {
    Ptr(NodeId),
    Int(u64),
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
        let s = if let Some(l) = p.and_then(|n| self.preset.get(&n)) {
            l.clone()
        } else if p.is_some() {
            // Skip labels a loaded dump already owns, so fresh nodes never alias them.
            let mut n = self.next_fresh.max(self.map.len() + 1);
            loop {
                let mut id = n;
                let mut s = String::from("(");
                loop {
                    s.push((b'A' + (id % 26) as u8) as char);
                    id /= 26;
                    if id == 0 {
                        break;
                    }
                }
                s.push(')');
                n += 1;
                if !self.preset.values().any(|l| *l == s) {
                    self.next_fresh = n;
                    break s;
                }
            }
        } else {
            "0".to_string()
        };
        self.map.insert(p, s.clone());
        s
    }
}

/// `V3OutFormatter::quoteNameControls` (V3File.cpp:928), C-style language.
pub(crate) fn quote_name_controls(name: &str) -> String {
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
pub(crate) fn has_dtype(k: NodeKind) -> bool {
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
    unconnected_drive: VOptionBool,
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
                unconnected_drive: d.unconnected_drive,
            }),)+
            _ => None,
        }
    };
}

/// `(width, widthMin, numeric, generic)` of any data-type payload.
pub(crate) fn dtype_info(d: &NodeData) -> Option<(i32, i32, VSigning, bool)> {
    macro_rules! m {
        ($($v:ident),+ $(,)?) => {
            match d {
                $(NodeData::$v(x) => Some((x.width, x.width_min, x.numeric, x.generic)),)+
                _ => None,
            }
        };
    }
    m!(
        AssocArrayDType,
        BasicDType,
        BracketArrayDType,
        CDType,
        ClassRefDType,
        ConstDType,
        ConstraintRefDType,
        CoverCrossDType,
        CoverpointDType,
        DefImplicitDType,
        DynArrayDType,
        EmptyQueueDType,
        EnumDType,
        IfaceGenericDType,
        IfaceRefDType,
        MemberDType,
        NBACommitQueueDType,
        ParamTypeDType,
        ParseTypeDType,
        QueueDType,
        RefDType,
        RequireDType,
        SampleQueueDType,
        StreamDType,
        UnsizedArrayDType,
        VoidDType,
        WildcardArrayDType,
        PackArrayDType,
        UnpackArrayDType,
        StructDType,
        UnionDType
    )
}

/// `AstNodeDType::virtRefDTypep()` (the kinds that carry a `m_refDTypep`).
pub(crate) fn virt_ref_dtype(d: &NodeData) -> Option<NodeId> {
    macro_rules! m {
        ($($v:ident),+ $(,)?) => {
            match d {
                $(NodeData::$v(x) => x.ref_d_typep,)+
                _ => None,
            }
        };
    }
    m!(
        AssocArrayDType,
        ConstDType,
        DynArrayDType,
        EnumDType,
        MemberDType,
        QueueDType,
        RefDType,
        SampleQueueDType,
        UnsizedArrayDType,
        WildcardArrayDType,
        PackArrayDType,
        UnpackArrayDType
    )
}

/// `AstText::dump` escaping (and the 120 character cut).
fn text_escape(text: &str) -> String {
    let mut t = text.to_string();
    if t.len() > 120 {
        let mut n = 120;
        while !t.is_char_boundary(n) {
            n -= 1;
        }
        t.truncate(n);
        t.push_str(" ... omitted ...");
    }
    t.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\t', "\\t")
}

impl Ast {
    fn data_of(&self, id: NodeId) -> &NodeData {
        &self.data[id.index()]
    }

    /// The `userN` value shown by `dump()` as `uN=`; `n` is 1..=4.
    pub fn dump_user(&self, id: NodeId, n: usize) -> Option<DumpUser> {
        self.dump_users.get(&id).and_then(|u| u[n - 1])
    }

    /// Set the `userN` value `dump()` shows (`VNUser::dumpStr`); `None` clears it.
    pub fn set_dump_user(&mut self, id: NodeId, n: usize, v: Option<DumpUser>) {
        self.dump_users.entry(id).or_default()[n - 1] = v;
    }

    /// `AstNode::name()` for the kinds whose name is not a plain `name` member.
    fn dump_name(&self, id: NodeId) -> String {
        match self.data_of(id) {
            NodeData::BasicDType(d) => d.keyword.type_name().to_string(),
            NodeData::Netlist(_) => "$root".to_string(),
            NodeData::Const(d) => d.num.ascii(),
            NodeData::SFormatF(d) => d.text.clone(),
            // V3AstInlines.h:197 AstVarRef::name(): the Var's name once linked
            NodeData::VarRef(d) => match d.varp {
                Some(v) => self.data_of(v).name().unwrap_or("").to_string(),
                None => d.name.clone(),
            },
            NodeData::CMethodHard(d) => d.method.ascii().to_string(),
            NodeData::VarScope(d) => match (d.scopep, d.varp) {
                (Some(sc), Some(v)) => format!(
                    "{}->{}",
                    self.data_of(sc).name().unwrap_or(""),
                    self.data_of(v).name().unwrap_or("")
                ),
                _ => String::new(),
            },
            other => other.name().unwrap_or("").to_string(),
        }
    }

    /// `VNumRange{left(), right()}` of an array data type (its `rangep` constants).
    pub fn array_decl_range(&self, id: NodeId) -> VNumRange {
        match self.op2p(id) {
            Some(r) => VNumRange::new(
                self.const_value(self.op1p(r)).unwrap_or(0) as i32,
                self.const_value(self.op2p(r)).unwrap_or(0) as i32,
            ),
            None => VNumRange::default(),
        }
    }

    /// `AstNodeDType::dumpSmall` and the per-class overrides.
    fn dump_small(&self, id: NodeId, ids: &mut PtrIds) -> String {
        let data = self.data_of(id);
        let Some((width, width_min, numeric, generic)) = dtype_info(data) else {
            return "(?)".to_string();
        };
        let (double, string) = match data {
            NodeData::BasicDType(d) => (d.keyword.is_double(), d.keyword.is_string()),
            _ => (false, false),
        };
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
        match data {
            NodeData::UnpackArrayDType(d) => {
                s.push_str(if d.is_compound { "uc" } else { "u" });
                s.push_str(&self.array_decl_range(id).ascii());
            }
            NodeData::PackArrayDType(_) => {
                s.push('p');
                s.push_str(&self.array_decl_range(id).ascii());
            }
            NodeData::RefDType(_) => s.push_str("ref"),
            NodeData::EnumDType(_) => s.push_str("enum"),
            NodeData::MemberDType(_) => s.push_str("member"),
            NodeData::VoidDType(_) => s.push_str("void"),
            NodeData::StreamDType(_) => s.push_str("stream"),
            NodeData::WildcardArrayDType(_) => s.push_str("[*]"),
            NodeData::AssocArrayDType(_) => {
                let _ = write!(s, "[assoc-{}]", ids.id(None));
            }
            NodeData::QueueDType(_) => s.push_str("[queue]"),
            NodeData::DynArrayDType(_) => s.push_str("$[]"),
            NodeData::ClassRefDType(d) => {
                let n = d
                    .classp
                    .map_or("<unlinked>", |c| self.data_of(c).name().unwrap_or(""));
                let _ = write!(s, "class:{n}");
            }
            NodeData::IfaceRefDType(_) => s.push_str("iface"),
            _ => {}
        }
        s
    }

    fn const_value(&self, id: Option<NodeId>) -> Option<i64> {
        match self.data_of(id?) {
            NodeData::Const(d) => Some(d.num.to_squad()),
            _ => None,
        }
    }

    /// `AstNodeCoverDecl::dump` (V3AstNodes.cpp:2508). `fields` is
    /// `(localBinNum, perInstance, page, hier, binNum)`.
    fn dump_cover_decl(
        &self,
        s: &mut String,
        fields: (i32, bool, &str, &str, i32),
        data_declp: Option<NodeId>,
        fls: &FileLineTable,
        ids: &mut PtrIds,
    ) {
        let (lbin, per_inst, page, hier, bin) = fields;
        if lbin != 0 {
            let _ = write!(s, " lbin={lbin}");
        }
        if per_inst {
            s.push_str(" [PERINST]");
        }
        if !page.is_empty() {
            let _ = write!(s, " page={page}");
        }
        if !hier.is_empty() {
            let _ = write!(s, " hier={hier}");
        }
        if let Some(d) = data_declp {
            s.push_str(" -> ");
            s.push_str(&self.sub_dump(d, fls, ids));
        } else if bin != 0 {
            let _ = write!(s, " bin{bin}");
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
        if let Some(users) = self.dump_users.get(&id) {
            for (i, u) in users.iter().enumerate() {
                match u {
                    Some(DumpUser::Ptr(p)) => {
                        let _ = write!(s, " u{}={}", i + 1, ids.id(Some(*p)));
                    }
                    Some(DumpUser::Int(v)) => {
                        let _ = write!(s, " u{}=#{v}", i + 1);
                    }
                    None => {}
                }
            }
        }
        if has_dtype(kind) {
            match self.dtype(id) {
                Some(dt) if dt == id => s.push_str(" @dt=this@"),
                other => {
                    let _ = write!(s, " @dt={}@", ids.id(other));
                }
            }
            if let Some(dt) = self.dtype(id) {
                s.push_str(&self.dump_small(dt, ids));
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

    /// ` -> ` style helper: the full `dump()` of `t`.
    fn sub_dump(&self, t: NodeId, fls: &FileLineTable, ids: &mut PtrIds) -> String {
        self.dump_node(t, fls, ids)
    }

    /// Per-class `dump()` additions, base class first (derived appended after super).
    fn dump_extra(&self, id: NodeId, fls: &FileLineTable, ids: &mut PtrIds, s: &mut String) {
        let kind = self.kind(id);
        let data = self.data_of(id);
        // Super classes
        if kind.is_node_d_type() {
            // AstNodeDType::dump (V3AstNodes.cpp:2758)
            if let Some((_, _, _, true)) = dtype_info(data) {
                s.push_str(" [GENERIC]");
            }
            if let Some(r) = virt_ref_dtype(data) {
                let _ = write!(s, " refdt={}", ids.id(Some(r)));
                s.push_str(&self.dump_small(r, ids));
            }
        }
        match data {
            // AstNodeArrayDType::dump (:2435)
            NodeData::UnpackArrayDType(d) => {
                let r = self.array_decl_range(id).ascii();
                // AstNodeArrayDType::dump then AstUnpackArrayDType::dump: both print.
                for _ in 0..2 {
                    if d.is_compound {
                        s.push_str(" [COMPOUND]");
                    }
                    let _ = write!(s, " {r}");
                }
            }
            NodeData::PackArrayDType(_) => {
                let r = self.array_decl_range(id).ascii();
                let _ = write!(s, " {r}");
            }
            NodeData::StructDType(_) | NodeData::UnionDType(_) => {
                // AstNodeUOrStructDType::dump
                let (packed, four, csrand, emit, pkg, tdn) = match data {
                    NodeData::StructDType(d) => (
                        d.packed,
                        d.is_fourstate,
                        d.constrained_rand,
                        d.emit_to_string,
                        d.class_or_packagep,
                        d.typedef_name.as_str(),
                    ),
                    NodeData::UnionDType(d) => (
                        d.packed,
                        d.is_fourstate,
                        d.constrained_rand,
                        d.emit_to_string,
                        d.class_or_packagep,
                        d.typedef_name.as_str(),
                    ),
                    _ => unreachable!(),
                };
                for (on, txt) in [
                    (packed, " [PACKED]"),
                    (four, " [4STATE]"),
                    (csrand, " [CSRAND]"),
                    (emit, " [EMITSTR]"),
                ] {
                    if on {
                        s.push_str(txt);
                    }
                }
                if let Some(p) = pkg {
                    let _ = write!(s, " pkg={}", ids.id(Some(p)));
                }
                if !tdn.is_empty() {
                    let _ = write!(s, " typedefName={tdn}");
                }
            }
            _ => {}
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
                NodeData::Fork(d) => d.unnamed,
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
        if kind.is_node_f_task() {
            self.dump_ftask(data, s);
        }
        if let NodeData::FuncRef(_) | NodeData::TaskRef(_) | NodeData::New(_) = data {
            // AstNodeFTaskRef::dump
            let (pkg, taskp, dotted, inl, gen_blk, pli, sup) = match data {
                NodeData::FuncRef(d) => (
                    d.class_or_packagep,
                    d.taskp,
                    &d.dotted,
                    &d.inlined_dots,
                    d.contains_gen_block,
                    d.pli,
                    d.super_reference,
                ),
                NodeData::TaskRef(d) => (
                    d.class_or_packagep,
                    d.taskp,
                    &d.dotted,
                    &d.inlined_dots,
                    d.contains_gen_block,
                    d.pli,
                    d.super_reference,
                ),
                NodeData::New(d) => (
                    d.class_or_packagep,
                    d.taskp,
                    &d.dotted,
                    &d.inlined_dots,
                    d.contains_gen_block,
                    d.pli,
                    d.super_reference,
                ),
                _ => unreachable!(),
            };
            if let Some(p) = pkg {
                let _ = write!(s, " pkg={}", ids.id(Some(p)));
            }
            if gen_blk {
                s.push_str(" [GENBLK]");
            }
            if pli {
                s.push_str(" [PLI]");
            }
            if sup {
                s.push_str(" [SUPERREF]");
            }
            s.push_str(" -> ");
            if !dotted.is_empty() {
                let _ = write!(s, ".={dotted} ");
            }
            if !inl.is_empty() {
                let _ = write!(s, " inline.={inl} - ");
            }
            match taskp {
                Some(t) => s.push_str(&self.sub_dump(t, fls, ids)),
                None => s.push_str("UNLINKED"),
            }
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
            if matches!(
                m.unconnected_drive,
                VOptionBool::TRUE | VOptionBool::DEFAULT_TRUE
            ) {
                s.push_str(" [UCDRV]");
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
                    Some(t) => s.push_str(&self.sub_dump(t, fls, ids)),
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
            // AstFork::dump (V3AstNodes.cpp:1866)
            NodeData::Fork(d) => {
                let _ = write!(s, " [{}]", d.join_type.ascii());
                if d.immediate_start {
                    s.push_str(" [IMMEDIATE]");
                }
            }
            // AstCellInline::dump / AstCellInlineScope::dump (V3AstNodes.cpp:1016-1026)
            NodeData::CellInline(d) => {
                let _ = write!(s, " -> {}", d.orig_mod_name);
            }
            NodeData::CellInlineScope(d) => {
                let _ = write!(s, " -> {}", d.orig_mod_name);
            }
            NodeData::Begin(d) => {
                if d.implied {
                    s.push_str(" [IMPLIED]");
                }
                if d.need_process {
                    s.push_str(" [NPRC]");
                }
            }
            NodeData::GenBlock(d) => {
                // AstGenBlock::dump (V3AstNodes.cpp:1883)
                if d.implied {
                    s.push_str(" [IMPLIED]");
                }
                if d.unnamed {
                    s.push_str(" [UNNAMED]");
                }
            }
            NodeData::Iface(d) => {
                // AstIface::dump (V3AstNodes.cpp:1915)
                if d.has_virtual_ref {
                    s.push_str(" [VIRTREF]");
                }
                if !d.dtype_name_full.is_empty() {
                    let _ = write!(s, " dtypeName={}", d.dtype_name_full);
                }
                if !d.dtype_name_short.is_empty() {
                    let _ = write!(s, " dtypeNameShort={}", d.dtype_name_short);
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
            // AstPragma::dump (:3573)
            NodeData::Pragma(d) => {
                let _ = write!(s, " {}", d.prag_type.ascii());
                if d.prag_type == VPragmaType::TIMEUNIT_SET {
                    let _ = write!(s, " timescale={}", d.timescale.ascii());
                }
            }
            // AstTime::dump (:3983) / AstTimeD::dump
            NodeData::Time(d) => {
                let _ = write!(s, " {}", d.timeunit.ascii());
            }
            NodeData::TimeD(d) => {
                let _ = write!(s, " {}", d.timeunit.ascii());
            }
            NodeData::CAwait(d) => {
                if let Some(t) = d.sentreep {
                    s.push_str(" => ");
                    s.push_str(&self.sub_dump(t, fls, ids));
                }
            }
            NodeData::CCall(d) => {
                if d.super_reference {
                    s.push_str(" [SUPERREF]");
                }
                match d.funcp {
                    Some(f) => {
                        let _ = write!(s, " {} => ", self.data_of(f).name().unwrap_or(""));
                        s.push_str(&self.sub_dump(f, fls, ids));
                    }
                    None => s.push(' '),
                }
            }
            NodeData::CCast(d) => {
                let _ = write!(s, " sz{}", d.size);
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
                        s.push_str(&self.sub_dump(m, fls, ids));
                    }
                    None => {
                        let _ = write!(s, " ->UNLINKED:{}", d.mod_name);
                    }
                }
            }
            NodeData::CExpr(d) => {
                if d.pure {
                    s.push_str(" [PURE]");
                }
            }
            NodeData::CExprUser(d) => {
                if d.pure {
                    s.push_str(" [PURE]");
                }
            }
            NodeData::CFile(d) => {
                if d.source {
                    s.push_str(" [SRC]");
                }
                if d.slow {
                    s.push_str(" [SLOW]");
                }
            }
            NodeData::CFunc(d) => {
                for (on, txt) in [
                    (d.slow, " [SLOW]"),
                    (d.is_static, " [STATIC]"),
                    (d.dpi_context, " [DPICTX]"),
                    (d.dpi_export_dispatcher, " [DPIED]"),
                    (d.dpi_export_impl, " [DPIEI]"),
                    (d.dpi_import_prototype, " [DPIIP]"),
                    (d.dpi_import_wrapper, " [DPIIW]"),
                    (d.dpi_pure, " [DPIPURE]"),
                    (d.is_constructor, " [CTOR]"),
                    (d.is_destructor, " [DTOR]"),
                    (d.is_method, " [METHOD]"),
                    (d.is_loose, " [LOOSE]"),
                    (d.unlikely, " [UNL]"),
                    (d.is_virtual, " [VIRT]"),
                    (d.rtn_type == "VlCoroutine", " [CORO]"),
                    (d.need_process, " [NPRC]"),
                    (d.entry_point, " [ENTRY]"),
                    (d.no_life, " [NOLIFE]"),
                    (d.void_self, " [VOIDSELF]"),
                ] {
                    if on {
                        s.push_str(txt);
                    }
                }
                if d.is_const.is_known() {
                    s.push_str(if d.is_const.true_known() {
                        " [CONST]"
                    } else {
                        " [!CONST]"
                    });
                }
                if d.cost != 0 {
                    let _ = write!(s, " cost={}", d.cost);
                }
                if !d.rtn_type.is_empty() {
                    let _ = write!(s, " rt={}", d.rtn_type);
                }
                if !d.arg_types.is_empty() {
                    let _ = write!(s, " ({})", d.arg_types);
                }
                if !d.ifdef.is_empty() {
                    let _ = write!(s, " ifdef={}", d.ifdef);
                }
                if !d.cname.is_empty() && d.cname != d.name {
                    let _ = write!(s, " c={}", d.cname);
                }
                if !d.dpi_c_decl.is_empty() {
                    let _ = write!(s, " cdecl={}", d.dpi_c_decl);
                }
            }
            NodeData::Class(d) => {
                for (on, txt) in [
                    (d.covergroup, " [CG]"),
                    (d.extended, " [EXT]"),
                    (d.interface_class, " [IFCCLS]"),
                    (d.printed_from, " [PRINTED]"),
                    (d.virtual_, " [VIRT]"),
                    (d.need_rng, " [NRNG]"),
                    (d.has_rand_vars_update, "[RANDVARUPD]"),
                    (d.use_virtual_public, " [VIRPUB]"),
                ] {
                    if on {
                        s.push_str(txt);
                    }
                }
                if d.base_override.is_any() {
                    let _ = write!(s, " [{}]", d.base_override.ascii());
                }
                if d.cg_auto_bin_max != 0 {
                    let _ = write!(s, " cost={}", d.cg_auto_bin_max);
                }
                if !d.dtype_name_full.is_empty() {
                    let _ = write!(s, " dtypeName={}", d.dtype_name_full);
                }
                if !d.dtype_name_short.is_empty() {
                    let _ = write!(s, " dtypeNameShort={}", d.dtype_name_short);
                }
            }
            NodeData::ClassOrPackageRef(d) => {
                if let Some(p) = d.class_or_package_nodep {
                    let _ = write!(s, " cpkg={}", ids.id(Some(p)));
                }
                s.push_str(" -> ");
                match d.class_or_package_nodep {
                    Some(p) => s.push_str(&self.sub_dump(p, fls, ids)),
                    None => s.push_str("UNLINKED"),
                }
            }
            NodeData::CMethodHard(d) => {
                if d.purity.0 & 1 != 0 {
                    s.push_str(" [PURE]");
                }
                if d.use_ptr {
                    s.push_str(" [USEPTR]");
                }
            }
            NodeData::Comment(d) => {
                if d.show_at {
                    s.push_str(" [SHOWAT]");
                }
            }
            NodeData::Const(_) => {
                if let Some(n) = ids.orig_param_names.get(&id)
                    && !n.is_empty()
                {
                    let _ = write!(s, " origParamName={n}");
                }
            }
            NodeData::CReset(d) => {
                if d.constructing {
                    s.push_str(" [CONS]");
                }
            }
            NodeData::CStmt(d) => {
                if d.stmt_type != VCStmtType::NONE {
                    let _ = write!(s, " [{}]", d.stmt_type.ascii());
                }
            }
            NodeData::CStmtUser(d) => {
                if !d.from_dollar_c {
                    s.push_str(" [$C]");
                }
            }
            NodeData::Delay(d) => {
                if d.is_cycle_delay {
                    s.push_str(" [CYCLE]");
                }
            }
            NodeData::Display(d) => {
                let _ = write!(s, " [{}]", d.display_type.ascii());
            }
            NodeData::Dot(d) => {
                if d.colon {
                    s.push_str(" [::]");
                }
            }
            NodeData::EnumDType(d) => {
                s.push_str(" enum");
                if !d.typedef_name.is_empty() {
                    let _ = write!(s, " typedefName={}", d.typedef_name);
                }
            }
            NodeData::JumpGo(d) => {
                s.push_str(" -> ");
                match d.blockp {
                    Some(b) => s.push_str(&self.sub_dump(b, fls, ids)),
                    None => s.push_str("%E:UNLINKED"),
                }
            }
            NodeData::LogNot(d) => {
                if d.from_property {
                    s.push_str(" [fromProperty]");
                }
            }
            NodeData::FireEvent(d) => {
                // AstFireEvent::dump (V3AstNodes.cpp:1858)
                if d.delayed {
                    s.push_str(" [DLY]");
                }
            }
            NodeData::NBACommitQueueDType(d) => {
                // AstNBACommitQueueDType::dump (V3AstNodes.cpp:2235)
                if d.partial {
                    s.push_str(" [PARTIAL]");
                }
            }
            NodeData::ConsArray(d) => {
                // AstNodeCons::dump (V3AstNodes.cpp:2492)
                if d.known_constant_tree {
                    s.push_str(" [CONSTTREE]");
                }
            }
            NodeData::ConsArrayItem(d) => {
                // AstNodeConsItem::dump (V3AstNodes.cpp:2500), AstConsArrayItem::dump (:1389)
                if d.known_constant_tree {
                    s.push_str(" [CONSTTREE]");
                }
                let _ = write!(s, " [{}]", d.index);
            }
            NodeData::Sampled(d) => {
                // AstSampled::dump (V3AstNodes.cpp:3754)
                if d.internal {
                    s.push_str(" [INTERNAL]");
                }
            }
            NodeData::Loop(d) => {
                if d.unroll == VOptionBool::TRUE {
                    s.push_str(" [unrollfull]");
                } else if d.unroll == VOptionBool::FALSE {
                    s.push_str(" [unrollnone]");
                }
            }
            NodeData::LoopTest(d) => {
                s.push_str(" -> ");
                if let Some(l) = d.loopp {
                    s.push_str(&self.sub_dump(l, fls, ids));
                }
            }
            NodeData::MemberDType(d) => {
                if d.constrained_rand {
                    s.push_str(" [CSRAND]");
                }
                if d.rand != VRandAttr::NONE {
                    let _ = write!(s, " [{}]", d.rand.ascii());
                }
                if d.lsb != 0 {
                    let _ = write!(s, " lsb={}", d.lsb);
                }
                if !d.name.is_empty() {
                    let _ = write!(s, " name={}", d.name);
                }
                if !d.tag.is_empty() {
                    let _ = write!(s, " tag={}", d.tag);
                }
            }
            NodeData::Module(d) => {
                for (on, txt) in [
                    (d.is_checker, " [CHECKER]"),
                    (d.is_program, " [PROGRAM]"),
                    (d.has_generic_iface, " [HASGENERICIFACE]"),
                ] {
                    if on {
                        s.push_str(txt);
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
            NodeData::New(d) => {
                if d.is_implicit {
                    s.push_str(" [IMPLICIT]");
                }
                if d.is_scoped {
                    s.push_str(" [SCOPED]");
                }
            }
            NodeData::ParseTypeDType(d) => {
                if d.fwd_type != VFwdType::NONE {
                    let _ = write!(s, " [{}]", d.fwd_type.ascii());
                }
            }
            NodeData::PatMember(d) => {
                if d.is_concat {
                    s.push_str(" [CONCAT]");
                }
                if d.is_default {
                    s.push_str(" [DEFAULT]");
                }
            }
            NodeData::Pin(d) => {
                match d.mod_varp {
                    Some(v) => {
                        s.push_str(" -> ");
                        s.push_str(&self.sub_dump(v, fls, ids));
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
            NodeData::RefDType(d) => {
                if d.typedefp.is_some() || d.ref_d_typep.is_some() {
                    if !ids.recursing {
                        ids.recursing = true;
                        if let Some(p) = d.class_or_packagep {
                            let _ = write!(s, " cpkg={}", ids.id(Some(p)));
                        }
                        if let Some(p) = d.ref_d_typep {
                            let _ = write!(s, " refDTypep={}", ids.id(Some(p)));
                        }
                        if let Some(p) = d.typedefp {
                            let _ = write!(s, " typedefp={}", ids.id(Some(p)));
                        }
                        s.push_str(" -> ");
                        let sub = match d.typedefp {
                            Some(t) => self.typedef_sub_dtype(t),
                            None => d.ref_d_typep,
                        };
                        if let Some(sub) = sub {
                            s.push_str(&self.sub_dump(sub, fls, ids));
                        } else if let Some(t) = d.typedefp {
                            s.push_str(&self.sub_dump(t, fls, ids));
                        }
                        ids.recursing = false;
                    }
                } else {
                    s.push_str(" -> UNLINKED");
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
            // AstSliceSel::dump (V3AstNodes.cpp)
            NodeData::SliceSel(d) => {
                if d.decl_range.ranged {
                    let _ = write!(s, " decl{}", d.decl_range.ascii());
                }
            }
            NodeData::EnumItemRef(d) => {
                // AstEnumItemRef::dump (V3AstNodes.cpp:1799)
                if d.contains_gen_block {
                    s.push_str(" [GENBLK]");
                }
                if !d.dotted.is_empty() {
                    let _ = write!(s, " .={}", d.dotted);
                }
                s.push_str(" -> ");
                match d.itemp {
                    Some(i) => s.push_str(&self.sub_dump(i, fls, ids)),
                    None => s.push_str("UNLINKED"),
                }
            }
            NodeData::CoverInc(d) => {
                // AstCoverInc::dump (V3AstNodes.cpp:1606)
                s.push_str(" -> ");
                match d.declp {
                    Some(p) => s.push_str(&self.sub_dump(p, fls, ids)),
                    None => s.push_str("%E:UNLINKED"),
                }
                if d.is_duplicate {
                    s.push_str(" [DUPLICATE]");
                }
            }
            NodeData::CoverToggleDecl(d) => {
                // AstNodeCoverDecl::dump + AstCoverToggleDecl::dump (V3AstNodes.cpp:2508, 1648)
                self.dump_cover_decl(
                    s,
                    (d.local_bin_num, d.per_instance, &d.page, &d.hier, d.bin_num),
                    d.data_declp,
                    fls,
                    ids,
                );
                if d.range.ranged {
                    let _ = write!(s, " range=[{}:{}]", d.range.left, d.range.right);
                }
            }
            NodeData::CoverOtherDecl(d) => {
                // AstNodeCoverDecl::dump + AstCoverOtherDecl::dump (V3AstNodes.cpp:1630)
                self.dump_cover_decl(
                    s,
                    (d.local_bin_num, d.per_instance, &d.page, &d.hier, d.bin_num),
                    d.data_declp,
                    fls,
                    ids,
                );
                for (tag, v) in [
                    (" lc=", &d.linescov),
                    (" fv=", &d.fsm_var),
                    (" ff=", &d.fsm_from),
                    (" ft=", &d.fsm_to),
                    (" fg=", &d.fsm_tag),
                ] {
                    if !v.is_empty() {
                        let _ = write!(s, "{tag}{v}");
                    }
                }
                if d.offset != 0 {
                    let _ = write!(s, " offset={}", d.offset);
                }
            }
            NodeData::MemberSel(d) => {
                // AstMemberSel::dump (V3AstNodes.cpp:2159)
                let _ = write!(s, " {} ", d.access.arrow());
                match d.varp {
                    Some(v) => s.push_str(&self.sub_dump(v, fls, ids)),
                    None => s.push_str("%E:UNLINKED"),
                }
            }
            NodeData::SelBit(d) => {
                let _ = write!(s, " {}", d.access.arrow());
            }
            // AstTime::dump / AstTimeD::dump (V3AstNodes.cpp:3983-3994)
            // AstIntfRef::dump (V3AstNodes.cpp:2026)
            NodeData::IntfRef(d) => {
                if !d.parent_name.is_empty() {
                    let _ = write!(s, " parent={}", d.parent_name);
                }
                if !d.base_name.is_empty() {
                    let _ = write!(s, " base={}", d.base_name);
                }
                if !d.modport_name.is_empty() {
                    let _ = write!(s, " mp={}", d.modport_name);
                }
            }
            NodeData::SenItem(d) => {
                let _ = write!(s, " [{}]", d.edge_type.ascii());
            }
            NodeData::SFormatArg(d) => {
                let _ = write!(s, " [{}]", char::from_u32(d.format_attr.0).unwrap_or('#'));
            }
            NodeData::SFormatF(d) => {
                if d.missing_arg_char != b'd' {
                    let _ = write!(s, " [{}]", d.missing_arg_char as char);
                }
                if d.expr_format {
                    s.push_str(" [EXPRFMT]");
                }
                if d.hidden {
                    s.push_str(" [HID]");
                }
                if d.optional_format {
                    s.push_str(" [OPTFMT]");
                }
            }
            NodeData::Stop(d) => {
                if d.is_fatal {
                    s.push_str(" [FATAL]");
                }
            }
            NodeData::SystemCSection(d) => {
                let _ = write!(s, " sectionType={}", d.section_type.ascii());
            }
            NodeData::ScopeName(d) => {
                if d.dpi_export {
                    s.push_str(" [DPIEX]");
                }
                if d.for_format {
                    s.push_str(" [FMT]");
                }
                if d.self_relative {
                    s.push_str(" [SELFREL]");
                }
                let _ = write!(
                    s,
                    " scopeAttr=\"{}\" scopeEntr=\"{}\"",
                    text_escape(&d.scope_attr),
                    text_escape(&d.scope_entr)
                );
            }
            NodeData::Text(d) => {
                let _ = write!(s, " \"{}\"", text_escape(&d.text));
            }
            NodeData::Triggered(d) => {
                s.push_str(" indices=");
                for (i, v) in d.indices.iter().enumerate() {
                    if i > 0 {
                        s.push(',');
                    }
                    let _ = write!(s, "{v}");
                }
            }
            NodeData::Typedef(d) => {
                if d.attr_public {
                    s.push_str(" [PUBLIC]");
                }
                if d.is_under_class {
                    s.push_str(" [UNDCLS]");
                }
                if let Some(sub) = self.typedef_sub_dtype(id) {
                    s.push_str(" -> ");
                    s.push_str(&self.sub_dump(sub, fls, ids));
                }
            }
            NodeData::TypedefFwd(d) => {
                let _ = write!(s, " [{}]", d.fwd_type.ascii());
            }
            NodeData::TypeTable(d) => {
                for (kwd, p) in &d.basicps {
                    let _ = write!(s, "\n\t\t{:>8}  -> ", kwd.ascii());
                    s.push_str(&self.sub_dump(*p, fls, ids));
                }
                for (k, p) in &d.detailed_map {
                    // Skip the loader's widthMin-0 alias spellings of an entry.
                    if *k != self.basic_type_key(*p) {
                        continue;
                    }
                    s.push_str("\n\t\tdetailed  ->  ");
                    s.push_str(&self.sub_dump(*p, fls, ids));
                }
            }
            NodeData::Var(d) => self.dump_var(d, s),
            NodeData::VarRef(d) => match (d.var_scopep, d.varp) {
                (Some(vs), _) => s.push_str(&self.sub_dump(vs, fls, ids)),
                (None, Some(v)) => s.push_str(&self.sub_dump(v, fls, ids)),
                _ => s.push_str("UNLINKED"),
            },
            NodeData::IfaceRefDType(d) => {
                // AstIfaceRefDType::dump (V3AstNodes.cpp:1931)
                if d.virtual_ {
                    s.push_str(" [VIRT]");
                }
                if !d.cell_name.is_empty() {
                    let _ = write!(s, " cell={}", d.cell_name);
                }
                if !d.iface_name.is_empty() {
                    let _ = write!(s, " if={}", d.iface_name);
                }
                if !d.modport_name.is_empty() {
                    let _ = write!(s, " mp={}", d.modport_name);
                }
                if let Some(c) = d.cellp {
                    s.push_str(" c-> ");
                    s.push_str(&self.sub_dump(c, fls, ids));
                } else if let Some(i) = d.ifacep {
                    s.push_str(" i-> ");
                    s.push_str(&self.sub_dump(i, fls, ids));
                } else {
                    s.push_str(" -> UNLINKED");
                }
            }
            NodeData::ModportVarRef(d) => {
                // AstModportVarRef::dump (V3AstNodes.cpp:2202)
                if d.direction.is_any() {
                    let _ = write!(s, " {}", d.direction.ascii());
                }
                match d.varp {
                    Some(v) => {
                        s.push_str(" -> ");
                        s.push_str(&self.sub_dump(v, fls, ids));
                    }
                    None => s.push_str(" -> UNLINKED"),
                }
            }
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
                        s.push_str(&self.sub_dump(v, fls, ids));
                    }
                    None => s.push_str(" ->UNLINKED"),
                }
            }
            NodeData::VarXRef(d) => {
                if d.contains_gen_block {
                    s.push_str(" [GENBLK]");
                }
                if d.read_only_modport {
                    s.push_str(" [ROMODPORT]");
                }
                let _ = write!(s, ".={} ", d.dotted);
                if !d.inlined_dots.is_empty() {
                    let _ = write!(s, " inline.={} - ", d.inlined_dots);
                }
                match (d.var_scopep, d.varp) {
                    (Some(vs), _) => s.push_str(&self.sub_dump(vs, fls, ids)),
                    (None, Some(v)) => s.push_str(&self.sub_dump(v, fls, ids)),
                    _ => s.push_str("UNLINKED"),
                }
            }
            _ => {}
        }
    }

    /// `AstTypedef::subDTypep()`: its `dtypep()` if set, else `childDTypep()` (op1).
    fn typedef_sub_dtype(&self, id: NodeId) -> Option<NodeId> {
        self.dtype(id).or_else(|| self.op1p(id))
    }

    /// `AstNodeFTask::dump` (V3AstNodes.cpp:3140).
    fn dump_ftask(&self, data: &NodeData, s: &mut String) {
        macro_rules! body {
            ($d:expr) => {{
                let d = $d;
                for (on, txt) in [
                    (d.class_method, " [METHOD]"),
                    (d.dpi_export, " [DPIX]"),
                    (d.dpi_import, " [DPII]"),
                    (d.dpi_open_child, " [DPIOPENCHILD]"),
                    (d.dpi_open_parent != 0, " [DPIOPENPARENT]"),
                    (d.is_extern_def, " [EXTDEF]"),
                    (d.is_extern_proto, " [EXTPROTO]"),
                    (d.virtual_, " [VIRT]"),
                    (d.keep_alive, " [KALIVE]"),
                    (d.prototype, " [PROTOTYPE]"),
                    (d.pure_virtual, " [PUREVIRTUAL]"),
                    (d.recursive, " [RECURSIVE]"),
                    (d.task_public, " [PUBLIC]"),
                    (d.static_, " [STATIC]"),
                    (d.verilog_task, " [VTASK]"),
                    (d.verilog_function, " [VFUNC]"),
                    (d.need_process, " [NPRC]"),
                ] {
                    if on {
                        s.push_str(txt);
                    }
                }
                if !d.iface_port_name.is_empty() {
                    let _ = write!(s, " ifp={}", d.iface_port_name);
                }
                if d.lifetime != VLifetime::NONE {
                    let _ = write!(s, " [{}] ", d.lifetime.ascii());
                }
                if (d.dpi_import || d.dpi_export) && d.cname != d.name {
                    let _ = write!(s, " [c={}]", d.cname);
                }
                if d.base_override.is_any() {
                    let _ = write!(s, " [{}]", d.base_override.ascii());
                }
            }};
        }
        match data {
            NodeData::Func(d) => body!(d),
            NodeData::Task(d) => body!(d),
            _ => {}
        }
    }

    /// `AstVar::dump` (V3AstNodes.cpp:4493).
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
            (d.is_read_by_dpi, " [DPIRD]"),
            (d.is_written_by_dpi, " [DPIWR]"),
            (d.is_internal, " [INTERNAL]"),
            (d.is_latched, " [LATCHED]"),
            (d.used_loop_idx, " [LOOPIDX]"),
        ] {
            if on {
                s.push_str(txt);
            }
        }
        if d.rand != VRandAttr::NONE {
            let _ = write!(s, " [{}]", d.rand.ascii());
        }
        for (on, txt) in [
            (d.no_c_reset, " [!CRST]"),
            (d.no_reset, " [!RST]"),
            (d.process_queue, " [PROCQ]"),
            (d.sampled, " [SAMPLED]"),
            (d.attr_fsm_state, " [aFSMSTATE]"),
            (d.attr_fsm_arc_incl_cond, " [aFSMARCCOND]"),
            (d.attr_file_descr, " [aFD]"),
        ] {
            if on {
                s.push_str(txt);
            }
        }
        if d.func_return {
            s.push_str(" [FUNCRTN]");
        } else if d.func_local {
            s.push_str(" [FUNC]");
        }
        for (on, txt) in [
            (d.has_user_init, " [UINIT]"),
            (d.ico_maybe_written, " [ICOMAYBEWRITTEN]"),
            (d.is_clocking_driven, " [CLOCKINGDRIVEN]"),
            (d.is_dpi_open_array, " [DPIOPENA]"),
            (d.ignore_post_write, " [IGNPWR]"),
            (d.ignore_sched_write, " [IGNWR]"),
            (d.is_std_randomize_arg, " [STDRANDARG]"),
        ] {
            if on {
                s.push_str(txt);
            }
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
        ids.preset = self.dump_labels.clone();
        if let NodeData::Netlist(d) = self.data_of(root) {
            ids.orig_param_names = d
                .const_orig_param_names
                .iter()
                .map(|(k, v)| (*k, v.clone()))
                .collect();
        }
        self.dump_tree(root, fls, &mut ids, "    ", &mut out);
        out
    }
}

/// Inverse of [`virt_ref_dtype`]: set the `m_refDTypep` of a data-type payload.
pub(crate) fn set_virt_ref_dtype(d: &mut NodeData, r: Option<NodeId>) {
    macro_rules! m {
        ($($v:ident),+ $(,)?) => {
            match d {
                $(NodeData::$v(x) => x.ref_d_typep = r,)+
                _ => {}
            }
        };
    }
    m!(
        AssocArrayDType,
        ConstDType,
        DynArrayDType,
        EnumDType,
        MemberDType,
        QueueDType,
        RefDType,
        SampleQueueDType,
        UnsizedArrayDType,
        WildcardArrayDType,
        PackArrayDType,
        UnpackArrayDType
    )
}

/// Inverse of [`dtype_info`]: set `(width, widthMin, numeric, generic)`.
pub(crate) fn set_dtype_info(d: &mut NodeData, v: (i32, i32, VSigning, bool)) {
    macro_rules! m {
        ($($k:ident),+ $(,)?) => {
            match d {
                $(NodeData::$k(x) => {
                    x.width = v.0;
                    x.width_min = v.1;
                    x.numeric = v.2;
                    x.generic = v.3;
                })+
                _ => {}
            }
        };
    }
    m!(
        AssocArrayDType,
        BasicDType,
        BracketArrayDType,
        CDType,
        ClassRefDType,
        ConstDType,
        ConstraintRefDType,
        CoverCrossDType,
        CoverpointDType,
        DefImplicitDType,
        DynArrayDType,
        EmptyQueueDType,
        EnumDType,
        IfaceGenericDType,
        IfaceRefDType,
        MemberDType,
        NBACommitQueueDType,
        ParamTypeDType,
        ParseTypeDType,
        QueueDType,
        RefDType,
        RequireDType,
        SampleQueueDType,
        StreamDType,
        UnsizedArrayDType,
        VoidDType,
        WildcardArrayDType,
        PackArrayDType,
        UnpackArrayDType,
        StructDType,
        UnionDType
    )
}
