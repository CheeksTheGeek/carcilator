// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `BodyBuilder`: construct a [`Body`] block by block, inferring result types of bit-vector ops.

use crate::body::*;
use crate::index::IndexVec;
use crate::infer;
use crate::ops::*;
use crate::place::{Place, SliceDir};
use crate::types::{BitsInfo, Const, SrcLoc, Symbol, Type, TypeId, TypeTable};

/// Builds one body. Borrow the design's `types` for the duration; call [`BodyBuilder::finish`] and
/// push the result into the definition's `bodies`.
pub struct BodyBuilder<'a> {
    types: &'a mut TypeTable,
    body: Body,
    cur: BlockId,
    loc: SrcLoc,
}

impl<'a> BodyBuilder<'a> {
    /// New builder with an empty entry block selected. Unterminated blocks end in `Unreachable`.
    pub fn new(types: &'a mut TypeTable) -> Self {
        let mut blocks = IndexVec::new();
        let entry = blocks.push(Block {
            ops: vec![],
            term: Terminator::Unreachable,
            term_loc: SrcLoc::NONE,
        });
        BodyBuilder {
            types,
            body: Body {
                blocks,
                values: IndexVec::new(),
                locals: IndexVec::new(),
                entry,
                params: vec![],
                time_unit: None,
                no_time0: false,
            },
            cur: entry,
            loc: SrcLoc::NONE,
        }
    }

    /// The type table.
    pub fn types(&mut self) -> &mut TypeTable {
        self.types
    }
    /// Entry block.
    pub fn entry(&self) -> BlockId {
        self.body.entry
    }
    /// Currently selected block.
    pub fn cur(&self) -> BlockId {
        self.cur
    }
    /// Location attached to subsequently emitted ops.
    pub fn set_loc(&mut self, loc: SrcLoc) {
        self.loc = loc;
    }
    /// New empty block (not selected).
    pub fn new_block(&mut self) -> BlockId {
        self.body.blocks.push(Block {
            ops: vec![],
            term: Terminator::Unreachable,
            term_loc: SrcLoc::NONE,
        })
    }
    /// Select the block ops are appended to.
    pub fn switch_to(&mut self, b: BlockId) {
        self.cur = b;
    }
    /// Declare a local.
    pub fn local(&mut self, name: &str, ty: TypeId) -> LocalId {
        self.body.locals.push(Local {
            name: Symbol::new(name),
            ty,
            dir: None,
        })
    }
    /// Declare an argument local (appended to `params`).
    pub fn param(&mut self, name: &str, ty: TypeId, dir: ArgDir) -> LocalId {
        let l = self.body.locals.push(Local {
            name: Symbol::new(name),
            ty,
            dir: Some(dir),
        });
        self.body.params.push(l);
        l
    }
    /// Type of a value.
    pub fn ty(&self, v: ValueId) -> TypeId {
        self.body.values[v].ty
    }
    /// Bits shape of a value (panics if not `Bits`).
    pub fn info(&self, v: ValueId) -> BitsInfo {
        self.types
            .bits_info(self.ty(v))
            .unwrap_or_else(|| panic!("{v} is not a bit-vector"))
    }

    /// Append an op with an explicit result type.
    pub fn emit(&mut self, ty: TypeId, op: Op) -> ValueId {
        let v = self.body.values.push(ValueDef {
            ty,
            op,
            loc: self.loc,
        });
        self.body.blocks[self.cur].ops.push(v);
        v
    }
    fn emit_shape(&mut self, s: BitsInfo, op: Op) -> ValueId {
        let ty = self.types.bits(s.width, s.signed, s.four_state);
        self.emit(ty, op)
    }

    /// `Const`.
    pub fn konst(&mut self, ty: TypeId, c: Const) -> ValueId {
        self.emit(ty, Op::Const(c))
    }
    /// Unsigned two-state constant.
    pub fn uint(&mut self, width: u32, v: u64) -> ValueId {
        let ty = self.types.bits(width, false, false);
        self.konst(ty, Const::uint(width, v))
    }
    /// Signed two-state constant.
    pub fn sint(&mut self, width: u32, v: i64) -> ValueId {
        let ty = self.types.bits(width, true, false);
        self.konst(ty, Const::sint(width, v))
    }
    /// Four-state constant parsed from a Verilog literal such as `4'b10x1`.
    pub fn lit(&mut self, lit: &str) -> ValueId {
        let c = crate::types::ConstBits::parse(lit).unwrap_or_else(|e| panic!("{e}"));
        let ty = self.types.bits(c.width, c.signed, true);
        self.konst(ty, Const::Bits(c))
    }
    /// `Read`.
    pub fn read(&mut self, place: Place, ty: TypeId) -> ValueId {
        self.emit(ty, Op::Read(place))
    }
    /// `Write`.
    pub fn write(&mut self, place: Place, value: ValueId, kind: WriteKind) -> ValueId {
        let v = self.types.void();
        self.emit(v, Op::Write { place, value, kind })
    }
    /// Blocking write.
    pub fn assign(&mut self, place: Place, value: ValueId) -> ValueId {
        self.write(place, value, WriteKind::Blocking)
    }
    /// Non-blocking write.
    pub fn nba(&mut self, place: Place, value: ValueId) -> ValueId {
        self.write(place, value, WriteKind::NonBlocking { delay: None })
    }
    /// Unary op.
    pub fn un(&mut self, op: UnOp, a: ValueId) -> ValueId {
        let s = infer::un_shape(op, self.info(a));
        self.emit_shape(s, Op::Un(op, a))
    }
    /// Binary op.
    pub fn bin(&mut self, op: BinOp, a: ValueId, b: ValueId) -> ValueId {
        let s = infer::bin_shape(op, self.info(a), self.info(b));
        self.emit_shape(s, Op::Bin(op, a, b))
    }
    /// `{...}`.
    pub fn concat(&mut self, parts: &[ValueId]) -> ValueId {
        let infos: Vec<BitsInfo> = parts.iter().map(|&p| self.info(p)).collect();
        self.emit_shape(infer::concat_shape(&infos), Op::Concat(parts.to_vec()))
    }
    /// `{n{v}}`.
    pub fn replicate(&mut self, v: ValueId, n: u32) -> ValueId {
        let i = self.info(v);
        self.emit_shape(
            BitsInfo {
                width: i.width * n,
                signed: false,
                four_state: i.four_state,
            },
            Op::Replicate(v, n),
        )
    }
    /// Dynamic part-select of a value.
    pub fn extract(&mut self, value: ValueId, lsb: ValueId, width: u32) -> ValueId {
        let i = self.info(value);
        self.emit_shape(
            BitsInfo {
                width,
                signed: false,
                four_state: i.four_state,
            },
            Op::Extract { value, lsb, width },
        )
    }
    /// Zero-extend to `width` (keeps four-stateness; result unsigned).
    pub fn zext(&mut self, v: ValueId, width: u32) -> ValueId {
        let i = self.info(v);
        self.emit_shape(
            BitsInfo {
                width,
                signed: false,
                four_state: i.four_state,
            },
            Op::ZExt(v),
        )
    }
    /// Sign-extend to `width` (result signed).
    pub fn sext(&mut self, v: ValueId, width: u32) -> ValueId {
        let i = self.info(v);
        self.emit_shape(
            BitsInfo {
                width,
                signed: true,
                four_state: i.four_state,
            },
            Op::SExt(v),
        )
    }
    /// Truncate to `width`.
    pub fn trunc(&mut self, v: ValueId, width: u32) -> ValueId {
        let i = self.info(v);
        self.emit_shape(
            BitsInfo {
                width,
                signed: i.signed,
                four_state: i.four_state,
            },
            Op::Trunc(v),
        )
    }
    /// Same-width reinterpretation to the given signedness/four-stateness.
    pub fn cast(&mut self, v: ValueId, signed: bool, four_state: bool) -> ValueId {
        let w = self.info(v).width;
        self.emit_shape(
            BitsInfo {
                width: w,
                signed,
                four_state,
            },
            Op::Cast(v),
        )
    }
    /// `c ? a : b`.
    pub fn mux(&mut self, c: ValueId, a: ValueId, b: ValueId) -> ValueId {
        let s = infer::mux_shape(self.info(c), self.info(a), self.info(b));
        self.emit_shape(s, Op::Mux(c, a, b))
    }
    /// `Index` place helper.
    pub fn index(base: Place, i: ValueId) -> Place {
        Place::Index(Box::new(base), i)
    }
    /// `Slice` place helper.
    pub fn slice(base: Place, lsb: ValueId, width: u32, dir: SliceDir) -> Place {
        Place::Slice(Box::new(base), lsb, width, dir)
    }

    /// Set the terminator of the selected block.
    pub fn terminate(&mut self, t: Terminator) {
        let b = &mut self.body.blocks[self.cur];
        b.term = t;
        b.term_loc = self.loc;
    }
    /// `Jump`.
    pub fn jump(&mut self, to: BlockId) {
        self.terminate(Terminator::Jump(to));
    }
    /// `Branch` with LRM X handling.
    pub fn branch(&mut self, cond: ValueId, then_: BlockId, else_: BlockId) {
        self.terminate(Terminator::Branch {
            cond,
            then_,
            else_,
            x_is: XBranch::Else,
        });
    }
    /// `Return`.
    pub fn ret(&mut self, v: Option<ValueId>) {
        self.terminate(Terminator::Return(v));
    }
    /// `Delay`.
    pub fn delay(&mut self, amount: ValueId, resume: BlockId) {
        self.terminate(Terminator::Delay { amount, resume });
    }
    /// `Wait`.
    pub fn wait(&mut self, event: EventExpr, resume: BlockId) {
        self.terminate(Terminator::Wait { event, resume });
    }
    /// `$display`-family call with a format.
    pub fn display(&mut self, kind: DisplayKind, fmt: &str, args: &[ValueId]) -> ValueId {
        let v = self.types.void();
        self.emit(
            v,
            Op::SysCall(
                SysFn::Display {
                    kind,
                    fmt: fmt.to_string(),
                    fd: false,
                },
                args.iter().map(|&a| Arg::Val(a)).collect(),
            ),
        )
    }
    /// `$finish` (non-terminating, as in Verilator).
    pub fn sys_finish(&mut self) -> ValueId {
        let v = self.types.void();
        self.emit(v, Op::SysCall(SysFn::Finish { level: 1 }, vec![]))
    }
    /// Finish building. Panics if a block references a missing block.
    pub fn finish(self) -> Body {
        self.body
    }
    /// Look at the body so far.
    pub fn body(&self) -> &Body {
        &self.body
    }
    /// The real type (convenience).
    pub fn real_ty(&mut self) -> TypeId {
        self.types.intern(Type::Real(crate::types::RealKind::Real))
    }
}
