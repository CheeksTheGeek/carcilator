// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Helpers mirroring `AstNode` / `AstNodeDType` methods and node constructors that the
//! V3 passes call (V3Ast.h, V3AstNodeDType.h, V3AstNodes.cpp, V3AstNodeExpr.h).
//!
//! Constructors that C++ spells `new AstX{fl, ...}` and that derive their `dtypep()`
//! from the arguments take the [`DTypeTable`] explicitly (`v3Global.rootp()->typeTablep()`).

use crate::{
    Ast, DTypeTable, NodeData, NodeId, NodeKind, VAccess, VBasicDTypeKwd, VNumRange, VSigning,
    Visitor,
};
use carc_number::Number;
use carc_util::FileLineId;

/// `VL_IDATASIZE` / `VL_QUADSIZE` / `VL_EDATASIZE`.
pub const VL_IDATASIZE: i32 = 32;
pub const VL_QUADSIZE: i32 = 64;
pub const VL_EDATASIZE: i32 = 32;

/// `VL_WORDS_I(bits)`.
pub fn vl_words_i(bits: i32) -> i32 {
    (bits + 31) >> 5
}

impl VAccess {
    /// `VAccess::isReadOnly`.
    pub fn is_read_only(self) -> bool {
        self == VAccess::READ
    }
    /// `VAccess::isWriteOnly`.
    pub fn is_write_only(self) -> bool {
        self == VAccess::WRITE
    }
    /// `VAccess::isRW`.
    pub fn is_rw(self) -> bool {
        self == VAccess::READWRITE
    }
    /// `VAccess::isReadOrRW`.
    pub fn is_read_or_rw(self) -> bool {
        self == VAccess::READ || self == VAccess::READWRITE
    }
    /// `VAccess::isWriteOrRW`.
    pub fn is_write_or_rw(self) -> bool {
        self == VAccess::WRITE || self == VAccess::READWRITE
    }
    /// `VAccess::isNoChange` (never part of a lvalue).
    pub fn is_no_change(self) -> bool {
        self == VAccess::NOCHANGE
    }
    /// `VAccess::invert`.
    pub fn invert(self) -> VAccess {
        if self == VAccess::READ {
            VAccess::WRITE
        } else if self == VAccess::WRITE {
            VAccess::READ
        } else {
            self
        }
    }
}

// ---------------------------------------------------------------------------------
// Data type queries
// ---------------------------------------------------------------------------------
impl Ast {
    /// `(width, widthMin, numeric, generic)` when `id` itself is a data-type node.
    fn own_dtype_info(&self, id: NodeId) -> Option<(i32, i32, VSigning, bool)> {
        crate::dump::dtype_info(&self.data[id.index()])
    }

    /// `AstNodeDType::width()` for a dtype node, `AstNode::width()` (`dtypep()->width()`) otherwise.
    pub fn width(&self, id: NodeId) -> i32 {
        if let Some((w, ..)) = self.own_dtype_info(id) {
            return w;
        }
        let dt = self.dtype(id).expect("width() of a node without dtype");
        self.own_dtype_info(dt).map_or(0, |i| i.0)
    }

    /// `AstNodeDType::widthMin()` (`m_widthMin ? m_widthMin : m_width`) / `AstNode::widthMin()`.
    pub fn width_min(&self, id: NodeId) -> i32 {
        let info = self.own_dtype_info(id).or_else(|| {
            let dt = self.dtype(id).expect("widthMin() of a node without dtype");
            self.own_dtype_info(dt)
        });
        info.map_or(0, |(w, wm, ..)| if wm != 0 { wm } else { w })
    }

    /// `AstNodeDType::widthSized()`.
    pub fn width_sized(&self, id: NodeId) -> bool {
        let (w, wm, ..) = self.own_dtype_info(id).expect("dtype node");
        wm == 0 || wm == w
    }

    /// `numeric()` of a dtype (or of a node's dtype).
    pub fn numeric(&self, id: NodeId) -> VSigning {
        let info = self.own_dtype_info(id).or_else(|| {
            let dt = self.dtype(id).expect("numeric() of a node without dtype");
            self.own_dtype_info(dt)
        });
        info.map_or(VSigning::NOSIGN, |i| i.2)
    }

    /// `isSigned()`.
    pub fn is_signed(&self, id: NodeId) -> bool {
        self.numeric(id).is_signed()
    }

    /// `AstNode::widthWords()`.
    pub fn width_words(&self, id: NodeId) -> i32 {
        vl_words_i(self.width(id))
    }

    /// `AstNode::isQuad()`.
    pub fn is_quad(&self, id: NodeId) -> bool {
        let w = self.width(id);
        w > VL_IDATASIZE && w <= VL_QUADSIZE
    }

    /// `AstNode::isWide()`.
    pub fn is_wide(&self, id: NodeId) -> bool {
        self.width(id) > VL_QUADSIZE
    }

    /// `AstNodeDType::subDTypep()` (or `None` for kinds without one).
    pub fn sub_dtypep(&self, dt: NodeId) -> Option<NodeId> {
        match self.kind(dt) {
            NodeKind::RefDType => {
                // typedefp()->subDTypep() collapses to refDTypep() once V3LinkDot/V3Width ran.
                self.ref_d_type_data(dt).ref_d_typep
            }
            NodeKind::ParamTypeDType => self.dtype(dt).or_else(|| self.op1p(dt)),
            NodeKind::BracketArrayDType => self.op1p(dt),
            NodeKind::NBACommitQueueDType => self.nba_commit_queue_d_type_data(dt).sub_d_typep,
            NodeKind::BasicDType | NodeKind::StructDType | NodeKind::UnionDType => None,
            _ => crate::dump::virt_ref_dtype(&self.data[dt.index()]).or_else(|| {
                // childDTypep() for the kinds that carry one in op1
                match self.kind(dt) {
                    NodeKind::PackArrayDType
                    | NodeKind::UnpackArrayDType
                    | NodeKind::MemberDType
                    | NodeKind::ConstDType
                    | NodeKind::EnumDType
                    | NodeKind::DynArrayDType
                    | NodeKind::QueueDType
                    | NodeKind::AssocArrayDType
                    | NodeKind::WildcardArrayDType
                    | NodeKind::UnsizedArrayDType
                    | NodeKind::SampleQueueDType
                    | NodeKind::RequireDType => self.op1p(dt),
                    _ => None,
                }
            }),
        }
    }

    /// `AstNodeDType::skipRefIterp(skipConst, skipEnum)` (V3AstNodes.cpp:2876).
    pub fn skip_ref_iterp(&self, dt: NodeId, skip_const: bool, skip_enum: bool) -> NodeId {
        let mut nodep = dt;
        for _ in 0..1000 {
            let k = self.kind(nodep);
            if matches!(
                k,
                NodeKind::MemberDType
                    | NodeKind::ParamTypeDType
                    | NodeKind::RefDType
                    | NodeKind::RequireDType
            ) || (k == NodeKind::ConstDType && skip_const)
                || (k == NodeKind::EnumDType && skip_enum)
            {
                match self.sub_dtypep(nodep) {
                    Some(s) => {
                        nodep = s;
                        continue;
                    }
                    None => panic!("{k:?} not linked to type"),
                }
            }
            return nodep;
        }
        panic!("type chain too deep or recursive");
    }

    /// `AstNodeDType::skipRefp()`.
    pub fn skip_refp(&self, dt: NodeId) -> NodeId {
        self.skip_ref_iterp(dt, true, true)
    }
    /// `AstNodeDType::skipRefToEnump()`.
    pub fn skip_ref_to_enump(&self, dt: NodeId) -> NodeId {
        self.skip_ref_iterp(dt, true, false)
    }
    /// `AstNodeDType::skipRefToNonRefp()`.
    pub fn skip_ref_to_non_refp(&self, dt: NodeId) -> NodeId {
        self.skip_ref_iterp(dt, false, false)
    }

    /// `AstNodeDType::basicp()`: the underlying `AstBasicDType`, if any.
    pub fn basicp(&self, dt: NodeId) -> Option<NodeId> {
        match self.kind(dt) {
            NodeKind::BasicDType => Some(dt),
            NodeKind::StructDType | NodeKind::UnionDType => None,
            NodeKind::PackArrayDType
            | NodeKind::UnpackArrayDType
            | NodeKind::RefDType
            | NodeKind::ConstDType
            | NodeKind::EnumDType
            | NodeKind::MemberDType
            | NodeKind::DynArrayDType
            | NodeKind::QueueDType
            | NodeKind::AssocArrayDType
            | NodeKind::WildcardArrayDType
            | NodeKind::ParamTypeDType
            | NodeKind::RequireDType => self.sub_dtypep(dt).and_then(|s| self.basicp(s)),
            _ => None,
        }
    }

    /// `AstNodeDType::isFourstate()`.
    pub fn is_fourstate_dtype(&self, dt: NodeId) -> bool {
        match self.kind(dt) {
            NodeKind::BasicDType => self.basic_d_type_data(dt).keyword.is_fourstate(),
            NodeKind::StructDType => self.struct_d_type_data(dt).is_fourstate,
            NodeKind::UnionDType => self.union_d_type_data(dt).is_fourstate,
            _ => self
                .basicp(dt)
                .is_some_and(|b| self.basic_d_type_data(b).keyword.is_fourstate()),
        }
    }

    /// `AstNode::isFourstate()` of an expression (its dtype's).
    pub fn is_fourstate(&self, id: NodeId) -> bool {
        self.dtype(id).is_some_and(|d| self.is_fourstate_dtype(d))
    }

    /// `AstNode::isFourstateOrNoDtype()`.
    pub fn is_fourstate_or_no_dtype(&self, id: NodeId) -> bool {
        match self.dtype(id) {
            Some(d) => self.is_fourstate_dtype(d),
            None => true,
        }
    }

    /// `isFourstateOrNoDtype(lhsp, rhsp)` (V3AstNodeExpr.h `AstNodeBiop` helper).
    pub fn is_fourstate_or_no_dtype2(&self, a: NodeId, b: NodeId) -> bool {
        self.is_fourstate_or_no_dtype(a) || self.is_fourstate_or_no_dtype(b)
    }

    /// `AstNodeDType::isDouble()`.
    pub fn is_double_dtype(&self, dt: NodeId) -> bool {
        let b = self.skip_refp(dt);
        self.kind(b) == NodeKind::BasicDType && self.basic_d_type_data(b).keyword.is_double()
    }
    /// `AstNodeDType::isString()`.
    pub fn is_string_dtype(&self, dt: NodeId) -> bool {
        let b = self.skip_refp(dt);
        self.kind(b) == NodeKind::BasicDType && self.basic_d_type_data(b).keyword.is_string()
    }
    /// `AstNodeDType::isEvent()`.
    pub fn is_event_dtype(&self, dt: NodeId) -> bool {
        let b = self.skip_refp(dt);
        self.kind(b) == NodeKind::BasicDType
            && self.basic_d_type_data(b).keyword == VBasicDTypeKwd::EVENT
    }

    /// `AstNodeDType::widthAlignBytes()`.
    pub fn width_align_bytes(&self, dt: NodeId) -> i32 {
        match self.kind(dt) {
            NodeKind::BasicDType => {
                let w = self.width(dt);
                if w <= 8 {
                    1
                } else if w <= 16 {
                    2
                } else if self.is_quad(dt) {
                    8
                } else {
                    4
                }
            }
            NodeKind::StructDType | NodeKind::UnionDType => {
                let w = self.width(dt);
                if w <= 8 {
                    1
                } else if w <= 16 {
                    2
                } else if w <= 32 {
                    4
                } else {
                    8
                }
            }
            _ => self
                .sub_dtypep(dt)
                .map_or(1, |s| self.width_align_bytes(s)),
        }
    }

    /// `AstNodeDType::widthTotalBytes()`.
    pub fn width_total_bytes(&self, dt: NodeId) -> i32 {
        match self.kind(dt) {
            NodeKind::BasicDType | NodeKind::StructDType | NodeKind::UnionDType => {
                let w = self.width(dt);
                if w <= 8 {
                    1
                } else if w <= 16 {
                    2
                } else if self.is_quad(dt) {
                    8
                } else {
                    vl_words_i(w) * (VL_EDATASIZE / 8)
                }
            }
            NodeKind::UnpackArrayDType | NodeKind::PackArrayDType => {
                self.elements_const(dt) * self.width_total_bytes(self.sub_dtypep(dt).unwrap())
            }
            _ => self
                .sub_dtypep(dt)
                .map_or(1, |s| self.width_total_bytes(s)),
        }
    }

    /// `AstNodeArrayDType::elementsConst()` (`rangep()->elementsConst()`).
    pub fn elements_const(&self, dt: NodeId) -> i32 {
        let r = self.op2p(dt).expect("array dtype without range");
        let (hi, lo) = self.range_hi_lo(r);
        hi - lo + 1
    }

    /// `(hiConst, loConst)` of an `AstRange` (ascending ranges swap the sides).
    pub fn range_hi_lo(&self, range: NodeId) -> (i32, i32) {
        let l = self.const_i32(self.op1p(range).expect("range left"));
        let r = self.const_i32(self.op2p(range).expect("range right"));
        if l >= r { (l, r) } else { (r, l) }
    }

    /// `VN_AS(nodep, Const)->toSInt()`.
    pub fn const_i32(&self, nodep: NodeId) -> i32 {
        self.const_data(nodep).num.to_sint()
    }
    /// `VN_AS(nodep, Const)->toUInt()`.
    pub fn const_u32(&self, nodep: NodeId) -> u32 {
        self.const_data(nodep).num.to_uint()
    }

    /// `VN_IS(nodep, Const)`.
    pub fn is_const(&self, nodep: NodeId) -> bool {
        self.kind(nodep) == NodeKind::Const
    }
}

// ---------------------------------------------------------------------------------
// Data type setters (AstNode::dtypeSet*, find*DType)
// ---------------------------------------------------------------------------------
impl DTypeTable {
    /// `findBitDType()` / `findLogicDType()`.
    pub fn find_bit_default(&mut self, ast: &mut Ast, fl: FileLineId) -> NodeId {
        self.find_basic(ast, fl, VBasicDTypeKwd::BIT)
    }
    /// `findLogicDType()`.
    pub fn find_logic_default(&mut self, ast: &mut Ast, fl: FileLineId) -> NodeId {
        self.find_basic(ast, fl, VBasicDTypeKwd::LOGIC)
    }
    /// `findBitOrLogicDType(width, widthMin, numeric, isFourstate)`.
    pub fn find_bit_or_logic(
        &mut self,
        ast: &mut Ast,
        fl: FileLineId,
        width: i32,
        width_min: i32,
        numeric: VSigning,
        is_fourstate: bool,
    ) -> NodeId {
        if is_fourstate {
            self.find_logic(ast, fl, width, width_min, numeric)
        } else {
            self.find_bit(ast, fl, width, width_min, numeric)
        }
    }
    /// `findBitOrLogicRangeDType(range, widthMin, numeric, isFourstate)`.
    pub fn find_bit_or_logic_range(
        &mut self,
        ast: &mut Ast,
        fl: FileLineId,
        range: VNumRange,
        width_min: i32,
        numeric: VSigning,
        is_fourstate: bool,
    ) -> NodeId {
        let kwd = if is_fourstate {
            VBasicDTypeKwd::LOGIC
        } else {
            VBasicDTypeKwd::BIT
        };
        self.find_logic_bit_range(ast, fl, kwd, range, width_min, numeric)
    }
    /// `findUInt32DType()` and friends: a keyword basic type.
    pub fn find_kwd(&mut self, ast: &mut Ast, fl: FileLineId, kwd: VBasicDTypeKwd) -> NodeId {
        self.find_basic(ast, fl, kwd)
    }

    /// `AstNode::dtypeChgWidthSigned` (V3Ast.cpp:1647).
    pub fn dtype_chg_width_signed(
        &mut self,
        ast: &mut Ast,
        id: NodeId,
        width: i32,
        width_min: i32,
        numeric: VSigning,
    ) {
        let dt = ast.dtype(id).expect("No dtype when changing width");
        let enum_dt = ast.skip_ref_to_enump(dt);
        if width == ast.width(dt)
            && width_min == ast.width_min(dt)
            && numeric == ast.numeric(dt)
            && ast.kind(enum_dt) != NodeKind::EnumDType
        {
            return;
        }
        let base = ast.skip_refp(enum_dt);
        let four = ast.is_fourstate_dtype(base);
        let fl = ast.fileline(id);
        let nd = self.find_bit_or_logic(ast, fl, width, width_min, numeric, four);
        ast.set_dtype(id, Some(nd));
    }
}

// ---------------------------------------------------------------------------------
// Node constructors
// ---------------------------------------------------------------------------------
impl Ast {
    /// `new AstVarRef{fl, varscp, access}` (V3AstInlines.h:192): `varp()` from the VarScope,
    /// dtype from the Var.
    pub fn new_var_ref_vscp(&mut self, fl: FileLineId, vscp: NodeId, access: VAccess) -> NodeId {
        let varp = self.var_scope_data(vscp).varp.expect("VarScope without Var");
        let id = self.new_node(NodeKind::VarRef, fl);
        {
            let d = self.var_ref_data_mut(id);
            d.varp = Some(varp);
            d.var_scopep = Some(vscp);
            d.access = access;
        }
        self.dtype_from(id, varp);
        id
    }

    /// `new AstVarRef{fl, varp, access}` (V3AstInlines.h:179).
    pub fn new_var_ref_var(&mut self, fl: FileLineId, varp: NodeId, access: VAccess) -> NodeId {
        let id = self.new_node(NodeKind::VarRef, fl);
        {
            let d = self.var_ref_data_mut(id);
            d.varp = Some(varp);
            d.access = access;
        }
        self.dtype_from(id, varp);
        id
    }

    /// `AstConst::initWithNumber` (V3AstNodeExpr.h:1020).
    fn const_init_with_number(&mut self, dt: &mut DTypeTable, id: NodeId) {
        let fl = self.fileline(id);
        let n = &self.const_data(id).num;
        let nd = if n.is_double() {
            dt.find_basic(self, fl, VBasicDTypeKwd::DOUBLE)
        } else if n.is_string() {
            dt.find_basic(self, fl, VBasicDTypeKwd::STRING)
        } else {
            let (w, wm, s, x) = (
                n.width(),
                if n.sized() { 0 } else { n.width_to_fit() },
                VSigning::from_bool(n.is_signed()),
                n.is_any_xz(),
            );
            dt.find_bit_or_logic(self, fl, w, wm, s, x)
        };
        self.set_dtype(id, Some(nd));
    }

    /// `new AstConst{fl, V3Number}`.
    pub fn new_const_num(&mut self, dt: &mut DTypeTable, fl: FileLineId, num: Number) -> NodeId {
        let id = self.new_node(NodeKind::Const, fl);
        self.const_data_mut(id).num = num;
        self.const_init_with_number(dt, id);
        id
    }

    /// `new AstConst{fl, WidthedValue{}, width, value}`.
    pub fn new_const_widthed(
        &mut self,
        dt: &mut DTypeTable,
        fl: FileLineId,
        width: i32,
        value: u32,
    ) -> NodeId {
        self.new_const_num(dt, fl, Number::with_value(width, value, true))
    }

    /// `new AstConst{fl, DTyped{}, dtypep}`: zero of the given type.
    pub fn new_const_dtyped(
        &mut self,
        dt: &mut DTypeTable,
        fl: FileLineId,
        nodedtypep: NodeId,
    ) -> NodeId {
        let num = if self.is_double_dtype(nodedtypep) {
            Number::from_f64(0.0)
        } else if self.is_string_dtype(nodedtypep) {
            Number::from_str("")
        } else {
            Number::with_value(
                self.width(nodedtypep),
                0,
                self.width_sized(nodedtypep),
            )
        };
        self.new_const_num(dt, fl, num)
    }

    /// `new AstConst{fl, uint32_t}` (32 bit, `dtypeSetBitUnsized(32, 0, UNSIGNED)`).
    pub fn new_const_u32(&mut self, dt: &mut DTypeTable, fl: FileLineId, value: u32) -> NodeId {
        let id = self.new_node(NodeKind::Const, fl);
        let num = Number::with_value(32, value, true);
        let w = num.width();
        self.const_data_mut(id).num = num;
        let nd = dt.find_bit(self, fl, w, 0, VSigning::UNSIGNED);
        self.set_dtype(id, Some(nd));
        id
    }

    /// `new AstConst{fl, Unsized32{}, value}`.
    pub fn new_const_unsized32(
        &mut self,
        dt: &mut DTypeTable,
        fl: FileLineId,
        value: u32,
    ) -> NodeId {
        let id = self.new_node(NodeKind::Const, fl);
        let mut num = Number::with_value(32, value, true);
        num.set_width(32, false);
        let wf = num.width_to_fit();
        self.const_data_mut(id).num = num;
        let nd = dt.find_bit(self, fl, 32, wf, VSigning::UNSIGNED);
        self.set_dtype(id, Some(nd));
        id
    }

    /// `new AstConst{fl, Signed32{}, value}`.
    pub fn new_const_signed32(
        &mut self,
        dt: &mut DTypeTable,
        fl: FileLineId,
        value: i32,
    ) -> NodeId {
        let id = self.new_node(NodeKind::Const, fl);
        let mut num = Number::with_value(32, value as u32, true);
        num.set_width(32, false);
        num.set_signed(true);
        let wf = num.width_to_fit();
        self.const_data_mut(id).num = num;
        let nd = dt.find_bit(self, fl, 32, wf, VSigning::SIGNED);
        self.set_dtype(id, Some(nd));
        id
    }

    /// `new AstConst{fl, Unsized64{}, value}`.
    pub fn new_const_unsized64(
        &mut self,
        dt: &mut DTypeTable,
        fl: FileLineId,
        value: u64,
    ) -> NodeId {
        let id = self.new_node(NodeKind::Const, fl);
        self.const_data_mut(id).num = Number::from_u64(64, value);
        let nd = dt.find_bit(self, fl, 64, 64, VSigning::UNSIGNED);
        self.set_dtype(id, Some(nd));
        id
    }

    /// `new AstConst{fl, SizedEData{}, value}`.
    pub fn new_const_sized_edata(
        &mut self,
        dt: &mut DTypeTable,
        fl: FileLineId,
        value: u64,
    ) -> NodeId {
        let id = self.new_node(NodeKind::Const, fl);
        self.const_data_mut(id).num = Number::from_u64(VL_EDATASIZE, value);
        let nd = dt.find_bit(self, fl, VL_EDATASIZE, VL_EDATASIZE, VSigning::UNSIGNED);
        self.set_dtype(id, Some(nd));
        id
    }

    /// `new AstConst{fl, BitFalse{}}` / `{fl, BitTrue{}, on}`.
    pub fn new_const_bit(&mut self, dt: &mut DTypeTable, fl: FileLineId, on: bool) -> NodeId {
        let id = self.new_node(NodeKind::Const, fl);
        self.const_data_mut(id).num = Number::with_value(1, u32::from(on), true);
        let nd = dt.find_bit_default(self, fl);
        self.set_dtype(id, Some(nd));
        id
    }

    /// `new AstConst{fl, String{}, text}`.
    pub fn new_const_string(
        &mut self,
        dt: &mut DTypeTable,
        fl: FileLineId,
        text: &str,
    ) -> NodeId {
        let id = self.new_node(NodeKind::Const, fl);
        self.const_data_mut(id).num = Number::from_str(text);
        let nd = dt.find_basic(self, fl, VBasicDTypeKwd::STRING);
        self.set_dtype(id, Some(nd));
        id
    }

    /// `new AstSel{fl, fromp, lsbp, bitwidth}` (V3AstNodeExpr.h:4122).
    pub fn new_sel(
        &mut self,
        dt: &mut DTypeTable,
        fl: FileLineId,
        fromp: NodeId,
        lsbp: NodeId,
        bitwidth: i32,
    ) -> NodeId {
        let id = self.new_node(NodeKind::Sel, fl);
        let four = self.is_fourstate_or_no_dtype(fromp);
        self.add_op1p(id, fromp);
        self.add_op2p(id, lsbp);
        {
            let d = self.sel_data_mut(id);
            d.decl_el_width = 1;
            d.width_const = bitwidth;
        }
        let nd = dt.find_bit_or_logic(self, fl, bitwidth, bitwidth, VSigning::UNSIGNED, four);
        self.set_dtype(id, Some(nd));
        id
    }

    /// `new AstSel{fl, fromp, lsb, bitwidth, bitwidthMin}` (constant `lsb`).
    pub fn new_sel_const(
        &mut self,
        dt: &mut DTypeTable,
        fl: FileLineId,
        fromp: NodeId,
        lsb: i32,
        bitwidth: i32,
        bitwidth_min: i32,
    ) -> NodeId {
        let id = self.new_node(NodeKind::Sel, fl);
        let four = self.is_fourstate_or_no_dtype(fromp);
        let lsbp = self.new_const_u32(dt, fl, lsb as u32);
        self.add_op1p(id, fromp);
        self.add_op2p(id, lsbp);
        {
            let d = self.sel_data_mut(id);
            d.decl_el_width = 1;
            d.width_const = bitwidth;
        }
        let wm = if bitwidth_min != 0 { bitwidth_min } else { bitwidth };
        let nd = dt.find_bit_or_logic(self, fl, bitwidth, wm, VSigning::UNSIGNED, four);
        self.set_dtype(id, Some(nd));
        id
    }

    /// `new AstAssign{fl, lhsp, rhsp}` / `AstAssignDly` / `AstAssignPre|Post|W`:
    /// `AstNodeAssign(fl, lhsp, rhsp)` takes the dtype of `lhsp` (V3AstNodeStmt.h:`AstNodeAssign`).
    pub fn new_node_assign(
        &mut self,
        kind: NodeKind,
        fl: FileLineId,
        lhsp: NodeId,
        rhsp: NodeId,
    ) -> NodeId {
        let id = self.new_node(kind, fl);
        self.add_op1p(id, rhsp);
        self.add_op2p(id, lhsp);
        self.dtype_from(id, lhsp);
        id
    }
}

impl Ast {
    /// `AstNode::isString()` (`dtypep()->isString()`).
    pub fn is_string(&self, id: NodeId) -> bool {
        self.dtype(id).is_some_and(|d| self.is_string_dtype(d))
    }
    /// `AstNode::isDouble()`.
    pub fn is_double(&self, id: NodeId) -> bool {
        self.dtype(id).is_some_and(|d| self.is_double_dtype(d))
    }
    /// `AstNode::isEvent()`.
    pub fn is_event(&self, id: NodeId) -> bool {
        self.dtype(id).is_some_and(|d| self.is_event_dtype(d))
    }

    /// `new AstIf{fl, condp, thensp, elsesp}` (V3AstNodeStmt.h:1722).
    pub fn new_if(
        &mut self,
        fl: FileLineId,
        condp: NodeId,
        thensp: Option<NodeId>,
        elsesp: Option<NodeId>,
    ) -> NodeId {
        let id = self.new_node(NodeKind::If, fl);
        self.add_op1p(id, condp);
        if let Some(t) = thensp {
            self.add_op2p(id, t);
        }
        if let Some(e) = elsesp {
            self.add_op3p(id, e);
        }
        id
    }

    /// `new AstNeq{fl, lhsp, rhsp}` (V3AstNodeExpr.h:4549: `dtypeSetBitOrLogic(isFourstateOrNoDtype)`).
    pub fn new_neq(&mut self, dt: &mut DTypeTable, fl: FileLineId, l: NodeId, r: NodeId) -> NodeId {
        self.new_cmp(dt, NodeKind::Neq, fl, l, r)
    }

    /// `new AstEq{fl, lhsp, rhsp}`.
    pub fn new_eq(&mut self, dt: &mut DTypeTable, fl: FileLineId, l: NodeId, r: NodeId) -> NodeId {
        self.new_cmp(dt, NodeKind::Eq, fl, l, r)
    }

    fn new_cmp(
        &mut self,
        dt: &mut DTypeTable,
        kind: NodeKind,
        fl: FileLineId,
        l: NodeId,
        r: NodeId,
    ) -> NodeId {
        let four = self.is_fourstate_or_no_dtype2(l, r);
        let id = self.new_node(kind, fl);
        self.add_op1p(id, l);
        self.add_op2p(id, r);
        let nd = if four {
            dt.find_logic_default(self, fl)
        } else {
            dt.find_bit_default(self, fl)
        };
        self.set_dtype(id, Some(nd));
        id
    }

    /// `AstNeq::newTyped` (V3AstNodes.cpp:2244).
    pub fn new_neq_typed(
        &mut self,
        dt: &mut DTypeTable,
        fl: FileLineId,
        l: NodeId,
        r: NodeId,
    ) -> NodeId {
        let kind = if self.is_string(l) && self.is_string(r) {
            NodeKind::NeqN
        } else if self.is_double(l) && self.is_double(r) {
            NodeKind::NeqD
        } else {
            NodeKind::Neq
        };
        if kind == NodeKind::Neq {
            self.new_neq(dt, fl, l, r)
        } else {
            self.new_cmp(dt, kind, fl, l, r)
        }
    }

    /// `AstEq::newTyped` (V3AstNodes.cpp:1815).
    pub fn new_eq_typed(
        &mut self,
        dt: &mut DTypeTable,
        fl: FileLineId,
        l: NodeId,
        r: NodeId,
    ) -> NodeId {
        let kind = if self.is_string(l) && self.is_string(r) {
            NodeKind::EqN
        } else if self.is_double(l) && self.is_double(r) {
            NodeKind::EqD
        } else {
            NodeKind::Eq
        };
        self.new_cmp(dt, kind, fl, l, r)
    }

    /// A binary node whose dtype is copied from `lhsp` (`AstXor`, `AstAnd`, `AstOr`, ...:
    /// `dtypeFrom(lhsp)`).
    pub fn new_biop_from_lhs(
        &mut self,
        kind: NodeKind,
        fl: FileLineId,
        l: NodeId,
        r: NodeId,
    ) -> NodeId {
        let id = self.new_node(kind, fl);
        self.add_op1p(id, l);
        self.add_op2p(id, r);
        self.dtype_from(id, l);
        id
    }
}

// ---------------------------------------------------------------------------------
// Visitor helpers
// ---------------------------------------------------------------------------------
impl Ast {
    /// `AstNode::iterateSubtreeReturnEdits` (V3Ast.cpp:1188): visit `nodep` with `v`,
    /// returning the node that ended up in its place (the visitor may replace it).
    pub fn iterate_subtree_return_edits(&mut self, v: &mut dyn Visitor, nodep: NodeId) -> NodeId {
        if self.kind(nodep) == NodeKind::Netlist {
            self.accept(v, nodep);
            return nodep;
        }
        let Some(backp) = self.back(nodep) else {
            // Standalone tree: wrap in a temporary Begin to keep track of the edits.
            let fl = self.fileline(nodep);
            let tempp = self.new_node(NodeKind::Begin, fl);
            self.begin_data_mut(tempp).name = "[EditWrapper]".to_string();
            self.add_op2p(tempp, nodep);
            let first = self.op2p(tempp).expect("wrapped");
            self.accept(v, first);
            let res_first = self.op2p(tempp).expect("wrapper lost its child");
            let res = self.unlink_fr_back_with_next(res_first);
            self.delete_tree(tempp);
            return res;
        };
        // Use back to determine who's pointing at us (new node grafts into the same place).
        let slot = (1..=4)
            .find(|&n| self.op(backp, n) == Some(nodep))
            .map(Ok)
            .or_else(|| (self.next(backp) == Some(nodep)).then_some(Err(())))
            .expect("Node's back doesn't point to forward to node itself");
        self.accept(v, nodep);
        match slot {
            Ok(n) => self.op(backp, n).expect("op slot emptied"),
            Err(()) => self.next(backp).expect("next slot emptied"),
        }
    }
}

impl NodeData {
    /// Whether this payload is one of the data-type kinds.
    pub fn is_dtype(&self) -> bool {
        crate::dump::dtype_info(self).is_some()
    }
}
