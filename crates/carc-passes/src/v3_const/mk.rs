// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Node constructors used by V3Const (the `new AstX{...}` expressions of V3Const.cpp), with the
//! data-type rules of each class's constructor in V3AstNodeExpr.h / V3AstNodes.cpp.

use carc_ast::{Ast, DTypeTable, NodeId, NodeKind, V3Number, VBasicDTypeKwd, VSigning};
use carc_util::FileLineId;

use super::astx;

/// Constructor helper; owns the (cheap) handle to the netlist's type table.
pub struct Mk {
    tt: Option<DTypeTable>,
}

impl Mk {
    /// Find the type table of the netlist `start` is under (or, for a detached subtree, of the
    /// netlist in the arena); without one (detached test trees) a private `TypeTable` is created on first use.
    pub fn new(ast: &Ast, start: NodeId) -> Mk {
        let mut cur = start;
        loop {
            if ast.kind(cur) == NodeKind::Netlist {
                let tt = ast.netlist_data(cur).type_tablep;
                return Mk {
                    tt: tt.map(DTypeTable::new),
                };
            }
            match ast.back(cur) {
                Some(b) => cur = b,
                // Detached subtree (`constifyEditCpp` on a node not yet linked): C++ uses
                // `v3Global.rootp()->typeTablep()`, so look the netlist up globally. It is
                // allocated first, so the scan ends at once.
                None => {
                    let tt = ast
                        .live_nodes()
                        .find(|&n| ast.kind(n) == NodeKind::Netlist)
                        .and_then(|n| ast.netlist_data(n).type_tablep);
                    return Mk {
                        tt: tt.map(DTypeTable::new),
                    };
                }
            }
        }
    }

    fn tt(&mut self, ast: &mut Ast, fl: FileLineId) -> DTypeTable {
        if let Some(t) = &self.tt {
            return t.clone();
        }
        let t = DTypeTable::new(ast.new_node(NodeKind::TypeTable, fl));
        self.tt = Some(t.clone());
        t
    }

    // ---- data-type locators (V3Ast.h `findXDType`) -------------------------------------

    /// `findBitDType(width, widthMin, numeric)`
    pub fn find_bit(
        &mut self,
        ast: &mut Ast,
        fl: FileLineId,
        width: i32,
        width_min: i32,
        numeric: VSigning,
    ) -> NodeId {
        let mut t = self.tt(ast, fl);
        t.find_bit(ast, fl, width, width_min, numeric)
    }

    /// `findLogicDType(width, widthMin, numeric)`
    pub fn find_logic(
        &mut self,
        ast: &mut Ast,
        fl: FileLineId,
        width: i32,
        width_min: i32,
        numeric: VSigning,
    ) -> NodeId {
        let mut t = self.tt(ast, fl);
        t.find_logic(ast, fl, width, width_min, numeric)
    }

    /// `findBitOrLogicDType`
    pub fn find_bit_or_logic(
        &mut self,
        ast: &mut Ast,
        fl: FileLineId,
        width: i32,
        width_min: i32,
        numeric: VSigning,
        four: bool,
    ) -> NodeId {
        if four {
            self.find_logic(ast, fl, width, width_min, numeric)
        } else {
            self.find_bit(ast, fl, width, width_min, numeric)
        }
    }

    /// `findBasicDType(kwd)`
    pub fn find_basic(&mut self, ast: &mut Ast, fl: FileLineId, kwd: VBasicDTypeKwd) -> NodeId {
        let mut t = self.tt(ast, fl);
        t.find_basic(ast, fl, kwd)
    }

    // ---- dtypeSetX ----------------------------------------------------------------------

    /// `dtypeSetBitOrLogicUnsized`
    pub fn set_bit_or_logic_unsized(
        &mut self,
        ast: &mut Ast,
        id: NodeId,
        width: i32,
        width_min: i32,
        numeric: VSigning,
        four: bool,
    ) {
        let fl = ast.fileline(id);
        let dt = self.find_bit_or_logic(ast, fl, width, width_min, numeric, four);
        ast.set_dtype(id, Some(dt));
    }

    /// `dtypeSetBitOrLogicSized`
    pub fn set_bit_or_logic_sized(
        &mut self,
        ast: &mut Ast,
        id: NodeId,
        width: i32,
        numeric: VSigning,
        four: bool,
    ) {
        self.set_bit_or_logic_unsized(ast, id, width, width, numeric, four);
    }

    /// `dtypeSetBitUnsized`
    pub fn set_bit_unsized(
        &mut self,
        ast: &mut Ast,
        id: NodeId,
        width: i32,
        width_min: i32,
        numeric: VSigning,
    ) {
        self.set_bit_or_logic_unsized(ast, id, width, width_min, numeric, false);
    }

    /// `dtypeSetBitSized`
    pub fn set_bit_sized(&mut self, ast: &mut Ast, id: NodeId, width: i32, numeric: VSigning) {
        self.set_bit_or_logic_unsized(ast, id, width, width, numeric, false);
    }

    /// `dtypeSetLogicSized`
    pub fn set_logic_sized(&mut self, ast: &mut Ast, id: NodeId, width: i32, numeric: VSigning) {
        self.set_bit_or_logic_unsized(ast, id, width, width, numeric, true);
    }

    /// `dtypeSetBit()`
    pub fn set_bit(&mut self, ast: &mut Ast, id: NodeId) {
        let fl = ast.fileline(id);
        let dt = self.find_basic(ast, fl, VBasicDTypeKwd::BIT);
        ast.set_dtype(id, Some(dt));
    }

    /// `dtypeSetLogic()`
    pub fn set_logic(&mut self, ast: &mut Ast, id: NodeId) {
        let fl = ast.fileline(id);
        let dt = self.find_basic(ast, fl, VBasicDTypeKwd::LOGIC);
        ast.set_dtype(id, Some(dt));
    }

    /// `dtypeSetBitOrLogic(isFourstate)`
    pub fn set_bit_or_logic(&mut self, ast: &mut Ast, id: NodeId, four: bool) {
        if four {
            self.set_logic(ast, id);
        } else {
            self.set_bit(ast, id);
        }
    }

    /// `dtypeSetDouble()`
    pub fn set_double(&mut self, ast: &mut Ast, id: NodeId) {
        let fl = ast.fileline(id);
        let dt = self.find_basic(ast, fl, VBasicDTypeKwd::DOUBLE);
        ast.set_dtype(id, Some(dt));
    }

    /// `dtypeSetString()`
    pub fn set_string(&mut self, ast: &mut Ast, id: NodeId) {
        let fl = ast.fileline(id);
        let dt = self.find_basic(ast, fl, VBasicDTypeKwd::STRING);
        ast.set_dtype(id, Some(dt));
    }

    /// `dtypeSetUInt32()`
    pub fn set_uint32(&mut self, ast: &mut Ast, id: NodeId) {
        let fl = ast.fileline(id);
        let dt = self.find_basic(ast, fl, VBasicDTypeKwd::UINT32);
        ast.set_dtype(id, Some(dt));
    }

    /// `dtypeChgWidthSigned(width, widthMin, numeric)` (V3Ast.cpp:1738): keep the basic kind,
    /// change the width/signedness; non-basic types become bit/logic.
    pub fn chg_width_signed(
        &mut self,
        ast: &mut Ast,
        id: NodeId,
        width: i32,
        width_min: i32,
        numeric: VSigning,
    ) {
        let fl = ast.fileline(id);
        let dt = ast.dtype(id).expect("dtypeChgWidthSigned without dtype");
        if width == astx::dtype_width(ast, dt) && width_min == astx::dtype_width_min(ast, dt) {
            let (_, _, cur) = astx::dtype_meta(ast, dt);
            if cur == numeric {
                return;
            }
        }
        let four = astx::dtype_is_fourstate(ast, dt);
        let ndt = self.find_bit_or_logic(ast, fl, width, width_min, numeric, four);
        ast.set_dtype(id, Some(ndt));
    }

    // ---- AstConst constructors ---------------------------------------------------------

    fn new_const_node(&mut self, ast: &mut Ast, fl: FileLineId, num: V3Number) -> NodeId {
        let id = ast.new_node(NodeKind::Const, fl);
        ast.const_data_mut(id).num = num;
        id
    }

    /// `initWithNumber()`
    fn init_with_number(&mut self, ast: &mut Ast, id: NodeId) {
        let (is_double, is_string, w, sized, fit, signed, xz) = {
            let n = &ast.const_data(id).num;
            (
                n.is_double(),
                n.is_string(),
                n.width(),
                n.sized(),
                n.width_to_fit(),
                n.is_signed(),
                n.is_any_xz(),
            )
        };
        if is_double {
            self.set_double(ast, id);
        } else if is_string {
            self.set_string(ast, id);
        } else {
            self.set_bit_or_logic_unsized(
                ast,
                id,
                w,
                if sized { 0 } else { fit },
                VSigning::from_bool(signed),
                xz,
            );
        }
    }

    /// `AstConst{fl, num}`
    pub fn const_num(&mut self, ast: &mut Ast, fl: FileLineId, num: &V3Number) -> NodeId {
        let id = self.new_const_node(ast, fl, num.clone());
        self.init_with_number(ast, id);
        id
    }

    /// `AstConst{fl, uint32_t}`
    pub fn const_u32(&mut self, ast: &mut Ast, fl: FileLineId, value: u32) -> NodeId {
        let id = self.new_const_node(ast, fl, V3Number::with_value(32, value, true));
        self.set_bit_unsized(ast, id, 32, 0, VSigning::UNSIGNED);
        id
    }

    /// `AstConst{fl, WidthedValue{}, width, value}`
    pub fn const_widthed(
        &mut self,
        ast: &mut Ast,
        fl: FileLineId,
        width: i32,
        value: u32,
    ) -> NodeId {
        let id = self.new_const_node(ast, fl, V3Number::with_value(width, value, true));
        self.init_with_number(ast, id);
        id
    }

    /// `AstConst{fl, Unsized32{}, value}`
    pub fn const_unsized32(&mut self, ast: &mut Ast, fl: FileLineId, value: u32) -> NodeId {
        let mut num = V3Number::with_value(32, value, true);
        num.set_width(32, false);
        let fit = num.width_to_fit();
        let id = self.new_const_node(ast, fl, num);
        self.set_bit_unsized(ast, id, 32, fit, VSigning::UNSIGNED);
        id
    }

    /// `AstConst{fl, Signed32{}, value}`
    pub fn const_signed32(&mut self, ast: &mut Ast, fl: FileLineId, value: i32) -> NodeId {
        let mut num = V3Number::with_value(32, value as u32, true);
        num.set_width(32, true);
        let fit = num.width_to_fit();
        let id = self.new_const_node(ast, fl, num);
        self.set_bit_unsized(ast, id, 32, fit, VSigning::SIGNED);
        id
    }

    /// `AstConst{fl, BitTrue{}, on}` / `BitFalse`
    pub fn const_bit(&mut self, ast: &mut Ast, fl: FileLineId, on: bool) -> NodeId {
        let id = self.new_const_node(ast, fl, V3Number::with_value(1, on as u32, true));
        self.set_bit(ast, id);
        id
    }

    /// `AstConst{fl, DTyped{}, dtypep}`: zero constant with the data type's width.
    pub fn const_dtyped(&mut self, ast: &mut Ast, fl: FileLineId, dtypep: NodeId) -> NodeId {
        let num = if astx::dtype_is_double(ast, dtypep) {
            V3Number::from_f64(0.0)
        } else if astx::dtype_is_string(ast, dtypep) {
            V3Number::from_bytes_string(b"")
        } else {
            let mut n = V3Number::new(astx::dtype_width(ast, dtypep));
            n.set_width(
                astx::dtype_width(ast, dtypep),
                astx::dtype_width_sized(ast, dtypep),
            );
            n
        };
        let id = self.new_const_node(ast, fl, num);
        self.init_with_number(ast, id);
        id
    }

    // ---- expression constructors -------------------------------------------------------

    /// `new AstX{fl, kids...}` for the unary/binary/ternary expression classes whose
    /// constructor computes the data type from the operands.
    pub fn expr(
        &mut self,
        ast: &mut Ast,
        kind: NodeKind,
        fl: FileLineId,
        kids: &[NodeId],
    ) -> NodeId {
        use NodeKind as K;
        let id = ast.new_node(kind, fl);
        for (i, k) in kids.iter().enumerate() {
            ast.set_op(id, i + 1, *k);
        }
        let l = kids.first().copied();
        let r = kids.get(1).copied();
        let four2 = |ast: &Ast| {
            astx::is_fourstate_or_no_dtype(ast, l.unwrap())
                || astx::is_fourstate_or_no_dtype(ast, r.unwrap())
        };
        match kind {
            K::Add
            | K::Sub
            | K::And
            | K::Or
            | K::Xor
            | K::Mul
            | K::MulS
            | K::Div
            | K::DivS
            | K::ModDiv
            | K::ModDivS
            | K::Not
            | K::Negate => {
                ast.dtype_from(id, l.unwrap());
            }
            K::Eq
            | K::Neq
            | K::Gt
            | K::GtS
            | K::Gte
            | K::GteS
            | K::Lt
            | K::LtS
            | K::Lte
            | K::LteS
            | K::LogAnd
            | K::LogOr
            | K::LogIf
            | K::LogEq => {
                let f = four2(ast);
                self.set_bit_or_logic(ast, id, f);
            }
            K::EqCase | K::NeqCase => self.set_bit(ast, id),
            K::EqWild | K::NeqWild | K::LogNot | K::RedAnd | K::RedOr | K::RedXor => {
                let f = astx::is_fourstate_or_no_dtype(ast, l.unwrap());
                self.set_bit_or_logic(ast, id, f);
            }
            K::Cond => ast.dtype_from(id, kids[1]),
            K::Concat => {
                if let (Some(ld), Some(rd)) = (ast.dtype(l.unwrap()), ast.dtype(r.unwrap())) {
                    let w = astx::dtype_width(ast, ld) + astx::dtype_width(ast, rd);
                    let f = four2(ast);
                    self.set_bit_or_logic_sized(ast, id, w, VSigning::UNSIGNED, f);
                }
            }
            K::Replicate => {
                let lhs = l.unwrap();
                if astx::is_const(ast, r.unwrap()) {
                    let rc = r.unwrap();
                    let (four_cnt, neg) = {
                        let n = &ast.const_data(rc).num;
                        (n.is_four_state(), n.is_negative())
                    };
                    let f = astx::is_fourstate_or_no_dtype(ast, lhs);
                    let signed = ast.dtype(rc).is_some_and(|_| astx::is_signed(ast, rc));
                    if four_cnt || (signed && neg) {
                        let w = astx::width(ast, lhs);
                        self.set_bit_or_logic_sized(ast, id, w, VSigning::UNSIGNED, f);
                    } else {
                        let w = astx::width(ast, lhs) * astx::const_to_sint(ast, rc);
                        self.set_bit_or_logic_sized(ast, id, w, VSigning::UNSIGNED, f);
                    }
                }
            }
            _ => panic!("Mk::expr: no constructor rule for {}", kind.name()),
        }
        id
    }

    /// `new AstShiftL/ShiftR/ShiftRS{fl, lhsp, rhsp, setwidth}`
    pub fn shift(
        &mut self,
        ast: &mut Ast,
        kind: NodeKind,
        fl: FileLineId,
        lhsp: NodeId,
        rhsp: NodeId,
        setwidth: i32,
    ) -> NodeId {
        let id = ast.new_node(kind, fl);
        ast.set_op(id, 1, lhsp);
        ast.set_op(id, 2, rhsp);
        let four =
            astx::is_fourstate_or_no_dtype(ast, lhsp) || astx::is_fourstate_or_no_dtype(ast, rhsp);
        let signed_kind = kind == NodeKind::ShiftRS;
        let ldt = ast.dtype(lhsp);
        if setwidth != 0 {
            let numeric = if signed_kind {
                VSigning::SIGNED
            } else {
                ldt.map_or(VSigning::UNSIGNED, |d| astx::dtype_meta(ast, d).2)
            };
            self.set_bit_or_logic_unsized(ast, id, setwidth, 0, numeric, four);
        } else if let Some(d) = ldt {
            let (w, _, num) = astx::dtype_meta(ast, d);
            let wm = astx::dtype_width_min(ast, d);
            let numeric = if signed_kind { VSigning::SIGNED } else { num };
            self.set_bit_or_logic_unsized(ast, id, w, wm, numeric, four);
        }
        id
    }

    /// `new AstExtend{fl, lhsp, width, widthMin}` (widthMin 0 = width)
    pub fn extend(
        &mut self,
        ast: &mut Ast,
        fl: FileLineId,
        lhsp: NodeId,
        width: i32,
        width_min: i32,
    ) -> NodeId {
        let id = ast.new_node(NodeKind::Extend, fl);
        ast.set_op(id, 1, lhsp);
        let four = astx::is_fourstate_or_no_dtype(ast, lhsp);
        let wm = if width_min != 0 { width_min } else { width };
        self.set_bit_or_logic_unsized(ast, id, width, wm, VSigning::UNSIGNED, four);
        id
    }

    /// `new AstExtendS{fl, lhsp, width}`
    pub fn extend_s(&mut self, ast: &mut Ast, fl: FileLineId, lhsp: NodeId, width: i32) -> NodeId {
        let id = ast.new_node(NodeKind::ExtendS, fl);
        ast.set_op(id, 1, lhsp);
        let four = astx::is_fourstate_or_no_dtype(ast, lhsp);
        self.set_bit_or_logic_sized(ast, id, width, VSigning::UNSIGNED, four);
        id
    }

    /// `new AstSel{fl, fromp, lsbp, bitwidth}`
    pub fn sel_expr(
        &mut self,
        ast: &mut Ast,
        fl: FileLineId,
        fromp: NodeId,
        lsbp: NodeId,
        bitwidth: i32,
    ) -> NodeId {
        let id = ast.new_node(NodeKind::Sel, fl);
        ast.set_op(id, 1, fromp);
        ast.set_op(id, 2, lsbp);
        ast.sel_data_mut(id).decl_el_width = 1;
        ast.sel_data_mut(id).width_const = bitwidth;
        let four = astx::is_fourstate_or_no_dtype(ast, fromp);
        self.set_bit_or_logic_sized(ast, id, bitwidth, VSigning::UNSIGNED, four);
        id
    }

    /// `new AstSel{fl, fromp, lsb, bitwidth, bitwidthMin}`
    pub fn sel_lsb(
        &mut self,
        ast: &mut Ast,
        fl: FileLineId,
        fromp: NodeId,
        lsb: i32,
        bitwidth: i32,
        bitwidth_min: i32,
    ) -> NodeId {
        let id = ast.new_node(NodeKind::Sel, fl);
        ast.set_op(id, 1, fromp);
        let c = self.const_u32(ast, fl, lsb as u32);
        ast.set_op(id, 2, c);
        ast.sel_data_mut(id).decl_el_width = 1;
        ast.sel_data_mut(id).width_const = bitwidth;
        let four = astx::is_fourstate_or_no_dtype(ast, fromp);
        let wm = if bitwidth_min != 0 {
            bitwidth_min
        } else {
            bitwidth
        };
        self.set_bit_or_logic_unsized(ast, id, bitwidth, wm, VSigning::UNSIGNED, four);
        id
    }
}
