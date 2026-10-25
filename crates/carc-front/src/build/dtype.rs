// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! slang `Type` to Verilator data types, and small constant/number helpers.

use carc_ast::{NodeId, NodeKind, VBasicDTypeKwd, VSigning};
use carc_number::Number;
use carc_util::FileLineId;
use sv_lang::{Bit, SVInt, Type};

use super::Builder;

impl<'a, 'd> Builder<'a, 'd> {
    /// A `Number` with the bits (and signedness) of a slang integer.
    pub(crate) fn svint_to_number(sv: &SVInt) -> Number {
        Self::svint_to_number_width(sv, sv.bit_width(), sv.is_signed())
    }

    /// `sv` resized to `width` bits (sign-extended if `sv` is signed) carrying `signed`.
    pub(crate) fn svint_to_number_width(sv: &SVInt, width: u32, signed: bool) -> Number {
        let bits = sv.bits();
        let mut n = Number::new(width as i32);
        for i in 0..width as usize {
            let b = if i < bits.len() {
                bits[i]
            } else if sv.is_signed() && !bits.is_empty() {
                bits[bits.len() - 1]
            } else {
                Bit::Zero
            };
            let v = match b {
                Bit::Zero => 0,
                Bit::One => 1,
                Bit::Z => 2,
                Bit::X => 3,
            };
            n.set_bit(i as i32, v);
        }
        n.set_signed(signed);
        n
    }

    /// The canonical `logic`/`bit` data type of `width` bits.
    pub(crate) fn basic_dtype(
        &mut self,
        fl: FileLineId,
        four_state: bool,
        width: u32,
        signed: bool,
    ) -> NodeId {
        let kwd = if four_state {
            VBasicDTypeKwd::LOGIC
        } else {
            VBasicDTypeKwd::BIT
        };
        let w = width.max(1) as i32;
        self.dtt
            .find_logic_bit(self.ast, fl, kwd, w, w, VSigning::from_bool(signed))
    }

    /// A `CONST` node of `n` with the canonical `bit` type of `dwidth` bits.
    pub(crate) fn make_const(
        &mut self,
        fl: FileLineId,
        n: Number,
        four_state: bool,
        dwidth: u32,
        dsigned: bool,
    ) -> NodeId {
        let c = self.ast.new_node(NodeKind::Const, fl);
        self.ast.const_data_mut(c).num = n;
        let dt = self.basic_dtype(fl, four_state, dwidth, dsigned);
        self.ast.set_dtype(c, Some(dt));
        c
    }

    /// `32'sh<v>`.
    pub(crate) fn const_i32(&mut self, fl: FileLineId, v: i32) -> NodeId {
        let mut n = Number::from_u64(32, v as u32 as u64);
        n.set_signed(true);
        self.make_const(fl, n, false, 32, true)
    }

    fn intern_agg(&mut self, key: String, node: NodeId) -> NodeId {
        if let Some(&e) = self.agg_cache.get(&key) {
            self.ast.delete_tree(node);
            return e;
        }
        self.ast.add_op1p(self.dtt.typetable, node);
        self.agg_cache.insert(key, node);
        node
    }

    /// The Verilator data type of a slang type, or `None` (after an UNSUPPORTED message).
    pub(crate) fn dtype_of(&mut self, fl: FileLineId, ty: Type<'d>) -> Option<NodeId> {
        let ty = ty.canonical();
        if ty.is_unpacked_array() {
            let elem = ty.element_type()?;
            if elem.canonical().is_unpacked_array()
                && elem
                    .canonical()
                    .element_type()
                    .is_some_and(|e| e.canonical().is_unpacked_array())
            {
                self.unsupported(fl, "unpacked array of more than 2 dimensions");
                return None;
            }
            let ed = self.dtype_of(fl, elem)?;
            let r = ty.fixed_unpacked_array_range();
            return Some(self.make_array(fl, true, ed, r.left, r.right));
        }
        if ty.is_struct() {
            if ty.is_unpacked_struct() {
                self.unsupported(fl, "unpacked struct");
                return None;
            }
            return self.make_struct(fl, ty);
        }
        if ty.is_packed_array() {
            let elem = ty.element_type()?.canonical();
            if elem.is_packed_array() || elem.is_struct() {
                let ed = self.dtype_of(fl, elem)?;
                let r = ty.packed_array_range();
                return Some(self.make_array(fl, false, ed, r.left, r.right));
            }
        }
        if ty.is_integral() {
            return Some(self.basic_dtype(
                fl,
                ty.is_four_state(),
                ty.bit_width() as u32,
                ty.is_signed(),
            ));
        }
        self.unsupported(fl, "data type");
        None
    }

    fn make_array(
        &mut self,
        fl: FileLineId,
        unpacked: bool,
        elem: NodeId,
        left: i32,
        right: i32,
    ) -> NodeId {
        let key = format!("{}:{}:{}:{}", unpacked, elem.index(), left, right);
        if let Some(&e) = self.agg_cache.get(&key) {
            return e;
        }
        let ew = self.dtype_width(elem);
        let count = (left - right).abs() + 1;
        let numeric = self.dtype_numeric(elem);
        let kind = if unpacked {
            NodeKind::UnpackArrayDType
        } else {
            NodeKind::PackArrayDType
        };
        let arr = self.ast.new_node(kind, fl);
        if unpacked {
            let d = self.ast.unpack_array_d_type_data_mut(arr);
            // Verilator's UNPACKARRAYDTYPE width is the element's (the dump prints `(w8)u[0:3]`).
            d.width = ew;
            d.width_min = ew;
            d.ref_d_typep = Some(elem);
        } else {
            let d = self.ast.pack_array_d_type_data_mut(arr);
            d.width = ew * count;
            d.width_min = ew * count;
            d.numeric = numeric;
            d.ref_d_typep = Some(elem);
        }
        let l = self.const_i32(fl, left);
        let r = self.const_i32(fl, right);
        let range = self.ast.new_node(NodeKind::Range, fl);
        self.ast.add_op1p(range, l);
        self.ast.add_op2p(range, r);
        self.ast.add_op2p(arr, range);
        self.ast.set_dtype(arr, Some(arr));
        self.intern_agg(key, arr)
    }

    fn make_struct(&mut self, fl: FileLineId, ty: Type<'d>) -> Option<NodeId> {
        let st = self.ast.new_node(NodeKind::StructDType, fl);
        let mut total = 0;
        let mut key = String::from("struct");
        let fields: Vec<_> = ty.fields().collect();
        for f in fields {
            let ft = f.declared_type()?;
            let fd = self.dtype_of(fl, ft)?;
            let m = self.ast.new_node(NodeKind::MemberDType, fl);
            let w = self.dtype_width(fd);
            {
                let d = self.ast.member_d_type_data_mut(m);
                d.width = w;
                d.width_min = w;
                d.ref_d_typep = Some(fd);
                d.name = f.name().to_string();
            }
            self.ast.set_dtype(m, Some(fd));
            total += w;
            key.push_str(&format!(":{}={}", f.name(), fd.index()));
            self.ast.add_op1p(st, m);
        }
        {
            let d = self.ast.struct_d_type_data_mut(st);
            d.width = total;
            d.width_min = total;
            d.numeric = VSigning::from_bool(ty.is_signed());
        }
        self.ast.set_dtype(st, Some(st));
        Some(self.intern_agg(key, st))
    }

    /// Width in bits of a data type node.
    pub(crate) fn dtype_width(&self, dt: NodeId) -> i32 {
        match self.ast.kind(dt) {
            NodeKind::BasicDType => self.ast.basic_d_type_data(dt).width,
            NodeKind::PackArrayDType => self.ast.pack_array_d_type_data(dt).width,
            NodeKind::UnpackArrayDType => self.ast.unpack_array_d_type_data(dt).width,
            NodeKind::StructDType => self.ast.struct_d_type_data(dt).width,
            _ => 0,
        }
    }

    fn dtype_numeric(&self, dt: NodeId) -> VSigning {
        match self.ast.kind(dt) {
            NodeKind::BasicDType => self.ast.basic_d_type_data(dt).numeric,
            _ => VSigning::UNSIGNED,
        }
    }
}
