// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Small `AstNode` method mirrors shared by the late (post-schedule) passes.
//!
//! These stand in for virtual methods of `V3Ast.h` / `V3AstNode*.h` that the
//! generated `carc-ast` payloads do not expose as functions
//! (`isUnlikely`, `isPure`, `width`, typed op accessors, ...).

use std::collections::BTreeMap;

use carc_ast::{Ast, NODE_INFO, NodeId, NodeKind, VAccess, VVarType};
use carc_util::FileLineId;

/// Typed op accessor by C++ accessor name (`thensp`, `lhsp`, `stmtsp`, ...).
/// Panics if `id`'s class has no such accessor (a port bug, as in C++ it would
/// not compile).
pub fn op_named(ast: &Ast, id: NodeId, name: &str) -> Option<NodeId> {
    let kind = ast.kind(id);
    let slot = Ast::op_index(kind, name)
        .unwrap_or_else(|| panic!("{} has no accessor `{name}`", NODE_INFO[kind as usize].name));
    ast.op(id, slot)
}

/// `AstNodeCCall::funcp()` for any of the three CCall classes.
pub fn ccall_funcp(ast: &Ast, id: NodeId) -> Option<NodeId> {
    match ast.kind(id) {
        NodeKind::CCall => ast.c_call_data(id).funcp,
        NodeKind::CMethodCall => ast.c_method_call_data(id).funcp,
        NodeKind::CNew => ast.c_new_data(id).funcp,
        k => panic!("{k:?} is not an AstNodeCCall"),
    }
}

/// `AstNode::isUnlikely()`: statements meaning "an enclosing IF is probably not
/// taken" ($stop, $finish, $display, file ops, unlikely functions).
pub fn is_unlikely(ast: &Ast, id: NodeId) -> bool {
    let k = ast.kind(id);
    if k == NodeKind::CFunc {
        return ast.c_func_data(id).unlikely;
    }
    if k.is_node_c_call() {
        return ccall_funcp(ast, id).is_some_and(|f| ast.c_func_data(f).unlikely);
    }
    k.is_node_read_write_mem()
        || matches!(
            k,
            NodeKind::ElabDisplay
                | NodeKind::Display
                | NodeKind::FClose
                | NodeKind::FFlush
                | NodeKind::Finish
                | NodeKind::FinishFork
                | NodeKind::StackTraceT
                | NodeKind::Stop
                | NodeKind::SystemT
                | NodeKind::FOpen
                | NodeKind::FOpenMcd
                | NodeKind::FRewind
                | NodeKind::FTell
        )
}

// ---------------------------------------------------------------------------
// Node constructors mirroring the C++ constructors the late passes call.

/// `new AstVar{fl, type, name, dtp}` (V3AstNodeOther.h:2450): `init()` zeroes the
/// flags (the payload default) and `combineType(type)` sets the derived ones.
pub fn new_var(
    ast: &mut Ast,
    fl: FileLineId,
    var_type: VVarType,
    name: &str,
    dtypep: NodeId,
) -> NodeId {
    let varp = ast.new_node(NodeKind::Var, fl);
    {
        let d = ast.var_data_mut(varp);
        d.name = name.to_string();
        d.orig_name = name.to_string();
        d.var_type = var_type;
    }
    ast.set_dtype(varp, Some(dtypep));
    varp
}

/// `new AstVarRef{fl, varp, access}` (V3AstInlines.h:179).
pub fn new_var_ref(ast: &mut Ast, fl: FileLineId, varp: NodeId, access: VAccess) -> NodeId {
    let refp = ast.new_node(NodeKind::VarRef, fl);
    let name = ast.var_data(varp).name.clone();
    let dt = ast.dtype(varp);
    {
        let d = ast.var_ref_data_mut(refp);
        d.varp = Some(varp);
        d.access = access;
        d.name = name;
    }
    ast.set_dtype(refp, dt);
    refp
}

/// `new AstAssign{fl, lhsp, rhsp}`; `dtypeFrom(lhsp)`.
pub fn new_assign(ast: &mut Ast, fl: FileLineId, lhsp: NodeId, rhsp: NodeId) -> NodeId {
    let assignp = ast.new_node(NodeKind::Assign, fl);
    ast.set_op1p(assignp, rhsp);
    ast.set_op2p(assignp, lhsp);
    ast.dtype_from(assignp, lhsp);
    assignp
}

/// `new AstIf{fl, condp, thensp, elsesp}`.
pub fn new_if(
    ast: &mut Ast,
    fl: FileLineId,
    condp: NodeId,
    thensp: Option<NodeId>,
    elsesp: Option<NodeId>,
) -> NodeId {
    let ifp = ast.new_node(NodeKind::If, fl);
    ast.set_op1p(ifp, condp);
    if let Some(t) = thensp {
        ast.set_op2p(ifp, t);
    }
    if let Some(e) = elsesp {
        ast.set_op3p(ifp, e);
    }
    ifp
}

// ---------------------------------------------------------------------------

/// `V3UniqueNames` (V3UniqueNames.h).
#[derive(Debug, Default, Clone)]
pub struct UniqueNames {
    prefix: String,
    multiplicity: BTreeMap<String, u32>,
    add_suffix: bool,
}

impl UniqueNames {
    pub fn new(prefix: &str) -> UniqueNames {
        Self::with_suffix(prefix, true)
    }

    pub fn with_suffix(prefix: &str, add_suffix: bool) -> UniqueNames {
        assert!(
            prefix.is_empty() || prefix.starts_with("__V"),
            "Prefix must start with '__V'"
        );
        assert!(!prefix.ends_with('_'), "Prefix must not end with '_'");
        UniqueNames {
            prefix: prefix.to_string(),
            multiplicity: BTreeMap::new(),
            add_suffix,
        }
    }

    /// `get(const string&)`.
    pub fn get(&mut self, name: &str) -> String {
        if !self.add_suffix {
            if !self.multiplicity.contains_key(name) {
                self.multiplicity.insert(name.to_string(), 0);
                return name.to_string();
            }
            let m = self.multiplicity.get_mut(name).expect("present");
            let n = *m;
            *m += 1;
            return self.get(&format!("{name}__{n}"));
        }
        let m = self.multiplicity.entry(name.to_string()).or_insert(0);
        let num = *m;
        *m += 1;
        let mut result = String::new();
        if !self.prefix.is_empty() {
            result.push_str(&self.prefix);
            result.push('_');
        }
        result.push_str(name);
        result.push_str("__");
        result.push_str(&num.to_string());
        result
    }

    /// `get(const AstNode*)`: the name is the hash of the node.
    pub fn get_node(&mut self, ast: &Ast, nodep: Option<NodeId>) -> String {
        match nodep {
            None => self.get(""),
            Some(n) => {
                let h = crate::hasher::uncached_hash(ast, n).to_string_hex();
                self.get(&h)
            }
        }
    }

    /// `reset()`.
    pub fn reset(&mut self) {
        self.multiplicity.clear();
    }
}

// ---------------------------------------------------------------------------

/// `v3Global.rootp()->typeTablep()` wrapped for `find*DType` calls.
pub fn dtype_table(ast: &Ast, netlist: NodeId) -> carc_ast::DTypeTable {
    carc_ast::DTypeTable::new(
        ast.netlist_data(netlist)
            .type_tablep
            .expect("netlist has no TypeTable"),
    )
}

/// `AstNode::dtypeSetBitUnsized(width, widthMin, numeric)`.
pub fn dtype_set_bit_unsized(
    ast: &mut Ast,
    dtt: &mut carc_ast::DTypeTable,
    id: NodeId,
    width: i32,
    width_min: i32,
    numeric: carc_ast::VSigning,
) {
    let fl = ast.fileline(id);
    let dt = dtt.find_bit(ast, fl, width, width_min, numeric);
    ast.set_dtype(id, Some(dt));
}

/// `AstNodeDType::isIntegralOrPacked()` (V3AstNodeDType.h:76, 555, 1605 and the
/// array/class overrides).
pub fn is_integral_or_packed(ast: &Ast, dtypep: NodeId) -> bool {
    use carc_ast::VBasicDTypeKwd as K;
    match ast.kind(dtypep) {
        NodeKind::BasicDType => {
            let k = ast.basic_d_type_data(dtypep).keyword;
            matches!(
                k,
                K::BIT
                    | K::BYTE
                    | K::INT
                    | K::INTEGER
                    | K::INTEGER2STATE
                    | K::LOGIC
                    | K::LOGIC2STATE
                    | K::LONGINT
                    | K::SHORTINT
                    | K::TIME
                    | K::TIME2STATE
                    | K::UINT32
                    | K::UINT64
                    | K::LOGIC_IMPLICIT
            )
        }
        NodeKind::UnpackArrayDType
        | NodeKind::DynArrayDType
        | NodeKind::QueueDType
        | NodeKind::AssocArrayDType
        | NodeKind::WildcardArrayDType
        | NodeKind::ClassRefDType
        | NodeKind::UnsizedArrayDType => false,
        _ => true,
    }
}

// ---------------------------------------------------------------------------
// More constructors (V3AstNodeOther.h / V3AstNodeExpr.h / V3AstNodeStmt.h).

/// `new AstCFunc{fl, name, scopep, rtnType}` (V3AstNodeOther.h:587): `isMethod` starts true
/// and `m_cost = opt.instrCountDpi()`.
pub fn new_cfunc(
    ast: &mut Ast,
    ctx: &crate::Ctx,
    fl: FileLineId,
    name: &str,
    scopep: Option<NodeId>,
    rtn_type: &str,
) -> NodeId {
    let funcp = ast.new_node(NodeKind::CFunc, fl);
    let d = ast.c_func_data_mut(funcp);
    d.name = name.to_string();
    d.scopep = scopep;
    d.rtn_type = rtn_type.to_string();
    d.is_method = true;
    d.is_const = carc_ast::VBoolOrUnknown::UNKNOWN; // Unknown until analyzed
    d.cost = ctx.opts.int("instr-count-dpi") as i32;
    funcp
}

/// `new AstText{fl, text}`.
pub fn new_text(ast: &mut Ast, fl: FileLineId, text: &str) -> NodeId {
    let t = ast.new_node(NodeKind::Text, fl);
    ast.text_data_mut(t).text = text.to_string();
    t
}

/// `new AstCStmt{fl, text}` (V3AstNodeStmt.h:331): `add(text)` appends an `AstText`.
pub fn new_cstmt(ast: &mut Ast, fl: FileLineId, text: &str) -> NodeId {
    let s = ast.new_node(NodeKind::CStmt, fl);
    let t = new_text(ast, fl, text);
    ast.add_op(s, 1, t);
    s
}

/// `new AstCCall{fl, funcp}` (V3AstNodeExpr.h:5046).
pub fn new_ccall(ast: &mut Ast, fl: FileLineId, funcp: NodeId) -> NodeId {
    let c = ast.new_node(NodeKind::CCall, fl);
    ast.c_call_data_mut(c).funcp = Some(funcp);
    c
}

/// `AstNodeExpr::makeStmt()` (V3AstInlines.h): wrap in an `AstStmtExpr`.
pub fn make_stmt(ast: &mut Ast, exprp: NodeId) -> NodeId {
    let fl = ast.fileline(exprp);
    let s = ast.new_node(NodeKind::StmtExpr, fl);
    ast.set_op1p(s, exprp);
    s
}

/// `AstNode::dtypeSetVoid()`: `findVoidDType()` (V3AstNodes.cpp), created on first use.
pub fn dtype_set_void(ast: &mut Ast, netlist: NodeId, id: NodeId) {
    let tt = ast
        .netlist_data(netlist)
        .type_tablep
        .expect("netlist has no TypeTable");
    let mut found = None;
    let mut cur = ast.op(tt, 1);
    while let Some(n) = cur {
        if ast.kind(n) == NodeKind::VoidDType {
            found = Some(n);
            break;
        }
        cur = ast.next(n);
    }
    let voidp = found.unwrap_or_else(|| {
        let fl = ast.fileline(tt);
        let n = ast.new_node(NodeKind::VoidDType, fl);
        ast.add_op(tt, 1, n);
        n
    });
    ast.set_dtype(id, Some(voidp));
}

/// `new AstConst{fl, WidthedValue{}, width, value}` (V3AstNodeExpr.h:1040): sized value,
/// `initWithNumber()` -> `dtypeSetBitOrLogicUnsized`.
pub fn new_const_widthed(
    ast: &mut Ast,
    dtt: &mut carc_ast::DTypeTable,
    fl: FileLineId,
    width: i32,
    value: u64,
) -> NodeId {
    let c = ast.new_node(NodeKind::Const, fl);
    ast.const_data_mut(c).num = carc_ast::V3Number::from_u64(width, value);
    dtype_set_bit_unsized(ast, dtt, c, width, 0, carc_ast::VSigning::UNSIGNED);
    c
}

/// `new AstConst{fl, const V3Number&}` (V3AstNodeExpr.h:1034): `initWithNumber()`.
pub fn new_const_number(
    ast: &mut Ast,
    dtt: &mut carc_ast::DTypeTable,
    fl: FileLineId,
    num: carc_ast::V3Number,
) -> NodeId {
    let c = ast.new_node(NodeKind::Const, fl);
    let (width, width_min, signed, any_xz) = (
        num.width(),
        if num.sized() { 0 } else { num.width_to_fit() },
        num.is_signed(),
        num.is_any_xz(),
    );
    ast.const_data_mut(c).num = num;
    let numeric = if signed {
        carc_ast::VSigning::SIGNED
    } else {
        carc_ast::VSigning::UNSIGNED
    };
    let fl = ast.fileline(c);
    let dt = if any_xz {
        dtt.find_logic(ast, fl, width, width_min, numeric)
    } else {
        dtt.find_bit(ast, fl, width, width_min, numeric)
    };
    ast.set_dtype(c, Some(dt));
    c
}

/// `AstNode::dtypeChgWidth(width, widthMin)` (V3Ast.cpp:1644-1647).
pub fn dtype_chg_width(
    ast: &mut Ast,
    dtt: &mut carc_ast::DTypeTable,
    id: NodeId,
    width: i32,
    width_min: i32,
) {
    let dt = ast.dtype(id).expect("No dtype when changing width");
    let numeric = ast.dtype_info_of(dt).expect("dtype info").2;
    dtype_chg_width_signed(ast, dtt, id, width, width_min, numeric);
}

/// `AstNode::dtypeChgWidthSigned(width, widthMin, numeric)` (V3Ast.cpp:1649-1662).
pub fn dtype_chg_width_signed(
    ast: &mut Ast,
    dtt: &mut carc_ast::DTypeTable,
    id: NodeId,
    width: i32,
    width_min: i32,
    numeric: carc_ast::VSigning,
) {
    let dt = ast.dtype(id).expect("No dtype when changing width");
    // skipRefToEnump(): skipRefIterp(skipConst=true, skipEnum=false)
    let mut enum_dt = dt;
    while matches!(
        ast.kind(enum_dt),
        NodeKind::MemberDType
            | NodeKind::ParamTypeDType
            | NodeKind::RefDType
            | NodeKind::RequireDType
            | NodeKind::ConstDType
    ) {
        enum_dt = ast.sub_dtypep(enum_dt).expect("dtype not linked to type");
    }
    if width == ast.width(dt)
        && width_min == ast.width_min(dt)
        && numeric == ast.dtype_info_of(dt).unwrap().2
        && ast.kind(enum_dt) != NodeKind::EnumDType
    {
        return; // Correct already
    }
    let skipped = ast
        .skip_refp_opt(enum_dt)
        .expect("dtype not linked to type");
    let four = ast.is_fourstate_dtype(skipped);
    let fl = ast.fileline(id);
    let ndt = if four {
        dtt.find_logic(ast, fl, width, width_min, numeric)
    } else {
        dtt.find_bit(ast, fl, width, width_min, numeric)
    };
    ast.set_dtype(id, Some(ndt));
}

/// `new AstConst{fl, uint32_t num}` (V3AstNodeExpr.h:1064).
pub fn new_const_u32(
    ast: &mut Ast,
    dtt: &mut carc_ast::DTypeTable,
    fl: FileLineId,
    num: u32,
) -> NodeId {
    new_const_widthed(ast, dtt, fl, 32, u64::from(num))
}

// ---------------------------------------------------------------------------

/// `AstNode::isPure()` for expression trees (V3Ast.h:1038 default `true`; overrides in
/// V3AstNodeExpr.h / V3AstNodes.cpp). Purity caches (`m_purity`) are not consulted, the value
/// is recomputed, except for `CMethodHard`/`CFuncHard` whose method/function purity tables
/// (`VCMethod::isPure`, `VCFunction::isPure`) are not in carc-ast: the dump-recorded cached
/// bit (`[PURE]`) decides there.
pub fn is_pure(ast: &Ast, id: NodeId) -> bool {
    use NodeKind as K;
    let k = ast.kind(id);
    let children_pure = |ast: &Ast| {
        (1..=4).all(|n| {
            let mut cur = ast.op(id, n);
            while let Some(c) = cur {
                if ast.kind(c).is_node_expr() && !is_pure(ast, c) {
                    return false;
                }
                cur = ast.next(c);
            }
            true
        })
    };
    match k {
        K::FError
        | K::FOpen
        | K::FOpenMcd
        | K::FRead
        | K::FRewind
        | K::FScanF
        | K::FSeek
        | K::FTell
        | K::SScanF
        | K::StackTraceF
        | K::SysIgnore
        | K::SystemF
        | K::CastDynamic
        | K::FGetS
        | K::FUngetC
        | K::URandomRange
        | K::New
        | K::FEof
        | K::FGetC => false,
        K::CExpr => ast.c_expr_data(id).pure,
        K::CExprUser => ast.c_expr_user_data(id).pure,
        K::CMethodHard => ast.c_method_hard_data(id).purity.0 != 0 && children_pure(ast),
        K::CFuncHard => ast.c_func_hard_data(id).purity.0 != 0 && children_pure(ast),
        K::CCall | K::CMethodCall | K::CNew => {
            let f = ccall_funcp(ast, id).expect("CCall funcp");
            ast.c_func_data(f).dpi_pure
        }
        K::Rand => op_named(ast, id, "seedp").is_none(),
        K::ValuePlusArgs => op_named(ast, id, "outp").is_none(),
        _ if k.is_node_biop()
            || k.is_node_uniop()
            || k.is_node_triop()
            || k.is_node_quadop()
            || k.is_node_pre_sel() =>
        {
            children_pure(ast)
        }
        _ => true,
    }
}

/// `new AstSel{fl, fromp, lsb, bitwidth}` (V3AstNodeExpr.h:4128).
pub fn new_sel(
    ast: &mut Ast,
    dtt: &mut carc_ast::DTypeTable,
    fl: FileLineId,
    fromp: NodeId,
    lsb: i32,
    bitwidth: i32,
) -> NodeId {
    let four = match ast.dtype(fromp) {
        None => true,
        Some(dt) => ast
            .basicp(dt)
            .is_some_and(|b| ast.basic_d_type_data(b).keyword.is_fourstate()),
    };
    let selp = ast.new_node(NodeKind::Sel, fl);
    let lsbp = new_const_u32(ast, dtt, fl, lsb as u32);
    ast.set_op1p(selp, fromp);
    ast.set_op2p(selp, lsbp);
    {
        let d = ast.sel_data_mut(selp);
        d.decl_el_width = 1;
        d.width_const = bitwidth;
    }
    // dtypeSetBitOrLogicUnsized(bitwidth, bitwidth, UNSIGNED, fourstate)
    let dt = if four {
        dtt.find_logic(ast, fl, bitwidth, bitwidth, carc_ast::VSigning::UNSIGNED)
    } else {
        dtt.find_bit(ast, fl, bitwidth, bitwidth, carc_ast::VSigning::UNSIGNED)
    };
    ast.set_dtype(selp, Some(dt));
    selp
}

/// `AstNode::prettyName(const string&)` (V3Ast.cpp:227): the user-visible form of an internal
/// name.
pub fn pretty_name(namein: &str) -> String {
    let b = namein.as_bytes();
    let mut pretty: Vec<u8> = Vec::with_capacity(b.len());
    let at = |i: usize| -> u8 { b.get(i).copied().unwrap_or(0) };
    let mut pos = 0;
    while pos < b.len() {
        if at(pos) == b'-' && at(pos + 1) == b'>' {
            pretty.push(b'.');
            pos += 2;
            continue;
        }
        if at(pos) == b'_' && at(pos + 1) == b'_' {
            let rest = &b[pos..];
            if rest.starts_with(b"__BRA__") {
                pretty.push(b'[');
                pos += 7;
                continue;
            }
            if rest.starts_with(b"__KET__") {
                pretty.push(b']');
                pos += 7;
                continue;
            }
            if rest.starts_with(b"__DOT__") {
                pretty.push(b'.');
                pos += 7;
                continue;
            }
            if rest.starts_with(b"__LIB__") {
                pretty.clear(); // Trim library name before module name
                pos += 7;
                continue;
            }
            if rest.starts_with(b"__PVT__") {
                pos += 7;
                continue;
            }
            if rest.starts_with(b"__Viftop") {
                pos += 8;
                continue;
            }
            if rest.starts_with(b"__Vpkg") {
                pos += 6;
                continue;
            }
            if at(pos + 2) == b'0'
                && at(pos + 3).is_ascii_hexdigit()
                && at(pos + 4).is_ascii_hexdigit()
            {
                let hex = |c: u8| -> u8 {
                    if c.is_ascii_digit() {
                        c - b'0'
                    } else {
                        c.to_ascii_lowercase() - b'a' + 10
                    }
                };
                pretty.push(
                    16u8.wrapping_mul(hex(at(pos + 3)))
                        .wrapping_add(hex(at(pos + 4))),
                );
                pos += 5;
                continue;
            }
        }
        pretty.push(b[pos]);
        pos += 1;
    }
    let mut out = String::from_utf8_lossy(&pretty).into_owned();
    if let Some(r) = out.strip_prefix("TOP.") {
        out = r.to_string();
    }
    if let Some(r) = out.strip_prefix("TOP->") {
        out = r.to_string();
    }
    out
}

/// `new AstCCast{fl, lhsp, typeFromp}` (V3AstNodeExpr.h: `dtypeFrom(typeFromp); m_size = width()`).
pub fn new_c_cast_from(ast: &mut Ast, fl: FileLineId, lhsp: NodeId, type_fromp: NodeId) -> NodeId {
    let n = ast.new_node(NodeKind::CCast, fl);
    ast.set_op1p(n, lhsp);
    ast.dtype_from(n, type_fromp);
    ast.c_cast_data_mut(n).size = ast.width(n);
    n
}

/// `new AstConst{fl, AstConst::SizedEData{}, num}` (V3AstNodeExpr.h:1091): a 32-bit unsigned
/// constant (`dtypeSetBitSized(VL_EDATASIZE, UNSIGNED)`); the value is truncated to 32 bits.
pub fn new_const_sized_edata(
    ast: &mut Ast,
    dtt: &mut carc_ast::DTypeTable,
    fl: FileLineId,
    num: u64,
) -> NodeId {
    let c = ast.new_node(NodeKind::Const, fl);
    let mut n = carc_ast::V3Number::new(32);
    n.set_quad(num);
    ast.const_data_mut(c).num = n;
    dtype_set_bit_unsized(ast, dtt, c, 32, 32, carc_ast::VSigning::UNSIGNED);
    c
}
