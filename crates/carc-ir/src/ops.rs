// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Operations (spec section 4.2).

use crate::body::{BodyId, ValueId};
use crate::design::{FuncId, ImportId, PkgId};
use crate::place::{HierPath, Place};
use crate::types::{Const, TypeId};

/// Unary bit-vector operators.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum UnOp {
    /// Arithmetic negation.
    Neg,
    /// Bitwise not.
    Not,
    /// `&x`
    RedAnd,
    /// `|x`
    RedOr,
    /// `^x`
    RedXor,
    /// `~&x`
    RedNand,
    /// `~|x`
    RedNor,
    /// `~^x`
    RedXnor,
    /// `!x`
    LogNot,
}

impl UnOp {
    /// Mnemonic.
    pub fn name(self) -> &'static str {
        match self {
            UnOp::Neg => "neg",
            UnOp::Not => "not",
            UnOp::RedAnd => "redand",
            UnOp::RedOr => "redor",
            UnOp::RedXor => "redxor",
            UnOp::RedNand => "rednand",
            UnOp::RedNor => "rednor",
            UnOp::RedXnor => "redxnor",
            UnOp::LogNot => "lognot",
        }
    }
    /// Result is a single bit.
    pub fn is_reduction(self) -> bool {
        !matches!(self, UnOp::Neg | UnOp::Not)
    }
}

/// Binary bit-vector operators. Signedness comes from the operand types: an operation is signed
/// when both operands are signed.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Pow,
    And,
    Or,
    Xor,
    Xnor,
    Shl,
    Shr,
    AShr,
    Eq,
    Ne,
    CaseEq,
    CaseNe,
    WildEq,
    WildNe,
    Lt,
    Le,
    Gt,
    Ge,
    LogAnd,
    LogOr,
    LogImpl,
    LogEquiv,
}

impl BinOp {
    /// Mnemonic.
    pub fn name(self) -> &'static str {
        use BinOp::*;
        match self {
            Add => "add",
            Sub => "sub",
            Mul => "mul",
            Div => "div",
            Mod => "mod",
            Pow => "pow",
            And => "and",
            Or => "or",
            Xor => "xor",
            Xnor => "xnor",
            Shl => "shl",
            Shr => "shr",
            AShr => "ashr",
            Eq => "eq",
            Ne => "ne",
            CaseEq => "caseeq",
            CaseNe => "casene",
            WildEq => "wildeq",
            WildNe => "wildne",
            Lt => "lt",
            Le => "le",
            Gt => "gt",
            Ge => "ge",
            LogAnd => "logand",
            LogOr => "logor",
            LogImpl => "logimpl",
            LogEquiv => "logequiv",
        }
    }
    /// Operands must have equal width; result has that width.
    pub fn is_arith_or_bitwise(self) -> bool {
        use BinOp::*;
        matches!(self, Add | Sub | Mul | Div | Mod | And | Or | Xor | Xnor)
    }
    /// Operands must have equal width; result is one bit.
    pub fn is_compare(self) -> bool {
        use BinOp::*;
        matches!(
            self,
            Eq | Ne | CaseEq | CaseNe | WildEq | WildNe | Lt | Le | Gt | Ge
        )
    }
    /// Operands of any width; result is one bit.
    pub fn is_logical(self) -> bool {
        use BinOp::*;
        matches!(self, LogAnd | LogOr | LogImpl | LogEquiv)
    }
    /// Result has the left operand's width; right operand may be any width.
    pub fn is_shift_or_pow(self) -> bool {
        use BinOp::*;
        matches!(self, Shl | Shr | AShr | Pow)
    }
}

/// Real-number binary operators (compare and logical ones give a 1-bit result).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum RealBinOp {
    Add,
    Sub,
    Mul,
    Div,
    Pow,
    Atan2,
    Hypot,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    LogAnd,
    LogOr,
}

impl RealBinOp {
    /// Result is a single bit.
    pub fn is_predicate(self) -> bool {
        use RealBinOp::*;
        matches!(self, Eq | Ne | Lt | Le | Gt | Ge | LogAnd | LogOr)
    }
}

/// Real-number unary operators and math functions.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum RealUnOp {
    Neg,
    /// Result is one bit.
    LogNot,
    Sqrt,
    Exp,
    Ln,
    Log10,
    Floor,
    Ceil,
    Sin,
    Cos,
    Tan,
    Asin,
    Acos,
    Atan,
    Sinh,
    Cosh,
    Tanh,
    Asinh,
    Acosh,
    Atanh,
}

/// String operations. Operand order is documented per variant.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum StrOp {
    /// `(s) -> int`
    Len,
    /// `(a, b, ...) -> string`
    Concat,
    /// `(s, n) -> string`, replicate.
    Replicate,
    /// `(s, lo, hi) -> string`
    Substr,
    /// `(a, b) -> bit`
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    /// `(a, b) -> int` (-1/0/1), `compare`.
    Compare,
    /// `(a, b) -> int`, `icompare`.
    ICompare,
    /// `(s) -> string`
    ToUpper,
    ToLower,
    /// `(s) -> int`, `atoi` (and friends).
    Atoi,
    Atohex,
    Atooct,
    Atobin,
    /// `(s) -> real`
    Atoreal,
    /// `(s, i) -> byte`
    Getc,
    /// `(bits) -> string`, assignment of an integral to a string.
    FromBits,
    /// `(string) -> bits`, assignment of a string to an integral (width from the result type).
    ToBits,
}

/// Aggregate (queue, dynamic array, associative array) intrinsics acting on a place.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum AggOp {
    /// `size()` / `num()` -> int
    Size,
    /// `push_back(v)`
    PushBack,
    /// `push_front(v)`
    PushFront,
    /// `pop_back()` -> elem
    PopBack,
    /// `pop_front()` -> elem
    PopFront,
    /// `insert(i, v)`
    Insert,
    /// `delete()`
    DeleteAll,
    /// `delete(i)`
    Delete,
    /// `exists(k)` -> bit
    Exists,
    /// `first(ref k)`: args none; returns the key, or the result type's X/0 when empty (see interp)
    FirstKey,
    LastKey,
    /// `next(k)` / `prev(k)`: returns the following/preceding key, or X/0 if none.
    NextKey,
    PrevKey,
}

/// How a `Write` is scheduled (spec section 4.2).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum WriteKind {
    /// `=`
    Blocking,
    /// `<=`, with an optional intra-assignment delay.
    NonBlocking {
        /// Delay in the definition's time unit.
        delay: Option<ValueId>,
    },
    /// `force`
    Force,
    /// `release` (the written value is ignored; pass any value of the right type)
    Release,
    /// Procedural continuous `assign` (snapshot semantics, see interp docs).
    ProcAssign,
    /// `deassign`
    ProcDeassign,
}

/// One item of an `inside` set.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum InsideItem {
    /// `==?` against a value.
    Value(ValueId),
    /// Inclusive range `[lo:hi]`.
    Range(ValueId, ValueId),
}

/// Who a `Call` calls.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum Callee {
    /// Function/task of the executing definition.
    Func(FuncId),
    /// Package function/task.
    Pkg(PkgId, FuncId),
    /// Function/task of another instance, by hierarchical path.
    Hier(HierPath, FuncId),
    /// Class method (dynamic dispatch on the handle).
    Method(ValueId, FuncId),
}

/// A call argument: input by value, output/inout/ref by place (copy-in, copy-out).
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum Arg {
    /// An input value.
    Val(ValueId),
    /// A place for an `output`/`inout`/`ref` argument.
    Place(Place),
}

/// Display flavours.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum DisplayKind {
    /// `$display`: prints with a trailing newline now.
    Display,
    /// `$write`: no newline.
    Write,
    /// `$strobe`: newline, printed in the postponed region.
    Strobe,
    /// `$monitor`: newline, printed in the postponed region whenever an argument changes.
    Monitor,
}

/// Severity system tasks.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Severity {
    Fatal,
    Error,
    Warning,
    Info,
}

/// System functions and tasks (a closed set; unknown names are an elaboration diagnostic).
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum SysFn {
    /// `$display`/`$write`/`$strobe`/`$monitor`. `fmt` is the Verilator-style format; arguments
    /// are the format arguments. If `fd` is true the first argument is the file descriptor.
    Display {
        kind: DisplayKind,
        fmt: String,
        fd: bool,
    },
    /// `$sformatf(fmt, args...)` -> string.
    SFormatF {
        fmt: String,
    },
    /// `$time` (integer, in the definition's time unit).
    Time,
    /// `$stime`
    STime,
    /// `$realtime`
    RealTime,
    /// `$random` / `$urandom` (arg optional: seed place for `$random(seed)`).
    Random,
    Urandom,
    /// `$urandom_range(max, min)`.
    UrandomRange,
    /// `$finish(level)` (non-terminating, as in Verilator).
    Finish {
        level: u8,
    },
    /// `$stop(level)`.
    Stop {
        level: u8,
    },
    /// `$fatal`/`$error`/`$warning`/`$info` with a format.
    Severity {
        sev: Severity,
        fmt: String,
    },
    /// `$clog2`
    Clog2,
    /// `$countones`, `$onehot`, `$onehot0`, `$isunknown`.
    CountOnes,
    OneHot,
    OneHot0,
    IsUnknown,
    /// `$fopen(name[, mode])` -> fd.
    Fopen,
    /// `$fclose(fd)`.
    Fclose,
    /// `$fflush([fd])`.
    Fflush,
    /// `$readmemh`/`$readmemb(file, mem)`: args = (file value, mem place).
    ReadMem {
        hex: bool,
    },
    /// `$test$plusargs(str)` -> bit.
    TestPlusargs,
    /// `$value$plusargs(fmt, place)` -> bit.
    ValuePlusargs {
        fmt: String,
    },
    /// `$timeformat(units, prec, suffix, width)`.
    Timeformat,
    /// `$printtimescale`.
    PrintTimescale,
    /// Accepted and ignored (`$dumpfile`, `$dumpvars`, ...).
    Ignored(String),
}

/// A DPI import identifier is in `design.rs`; calls are `Op::Dpi`.
#[derive(Clone, PartialEq, Debug)]
pub enum Op {
    /// Load from a place.
    Read(Place),
    /// Store to a place; the value of the op is void.
    Write {
        place: Place,
        value: ValueId,
        kind: WriteKind,
    },
    /// Constant.
    Const(Const),
    /// Unary bit-vector operation.
    Un(UnOp, ValueId),
    /// Binary bit-vector operation.
    Bin(BinOp, ValueId, ValueId),
    /// `value inside {items}` (X/Z in items are wildcards).
    Inside(ValueId, Vec<InsideItem>),
    /// `{a, b, ...}`, first element most significant.
    Concat(Vec<ValueId>),
    /// `{n{v}}`
    Replicate(ValueId, u32),
    /// Dynamic part-select of a value: `width` bits starting at bit offset `lsb`; bits outside the
    /// value read as X (four-state) or 0 (two-state).
    Extract {
        value: ValueId,
        lsb: ValueId,
        width: u32,
    },
    /// Zero-extend to the result width.
    ZExt(ValueId),
    /// Sign-extend to the result width.
    SExt(ValueId),
    /// Keep the low bits.
    Trunc(ValueId),
    /// Same-width reinterpretation of signedness; four-state to two-state turns X/Z into 0.
    Cast(ValueId),
    /// `c ? a : b` with the LRM X-merge when `c` is unknown.
    Mux(ValueId, ValueId, ValueId),
    /// Real binary op.
    RealBin(RealBinOp, ValueId, ValueId),
    /// Real unary op.
    RealUn(RealUnOp, ValueId),
    /// Integral to real (honours signedness).
    IntToReal(ValueId),
    /// Real to integral (round half away from zero, LRM 6.12.2).
    RealToInt(ValueId),
    /// `$bitstoreal`
    BitsToReal(ValueId),
    /// `$realtobits`
    RealToBits(ValueId),
    /// String operation.
    Str(StrOp, Vec<ValueId>),
    /// Aggregate intrinsic on the container at `target`.
    Agg {
        op: AggOp,
        target: Place,
        args: Vec<ValueId>,
    },
    /// `new` of a class (`ty` is a class type) or `new[n]` of a dynamic array.
    New { ty: TypeId, args: Vec<ValueId> },
    /// Function/task call (task calls may suspend).
    Call { callee: Callee, args: Vec<Arg> },
    /// System function/task.
    SysCall(SysFn, Vec<Arg>),
    /// DPI-C import call.
    Dpi(ImportId, Vec<ValueId>),
    /// `-> ev`
    Trigger(Place),
    /// `->> ev`
    NbTrigger(Place),
    /// `ev.triggered`
    Triggered(Place),
}

/// Value operands of an op, in a fixed order.
impl Op {
    /// Visit every `ValueId` the op reads.
    pub fn operands(&self, f: &mut impl FnMut(ValueId)) {
        match self {
            Op::Read(p) | Op::Trigger(p) | Op::NbTrigger(p) | Op::Triggered(p) => p.values(f),
            Op::Write { place, value, kind } => {
                place.values(f);
                f(*value);
                if let WriteKind::NonBlocking { delay: Some(d) } = kind {
                    f(*d);
                }
            }
            Op::Const(_) => {}
            Op::Un(_, a)
            | Op::Replicate(a, _)
            | Op::ZExt(a)
            | Op::SExt(a)
            | Op::Trunc(a)
            | Op::Cast(a)
            | Op::RealUn(_, a)
            | Op::IntToReal(a)
            | Op::RealToInt(a)
            | Op::BitsToReal(a)
            | Op::RealToBits(a) => f(*a),
            Op::Bin(_, a, b) | Op::RealBin(_, a, b) => {
                f(*a);
                f(*b);
            }
            Op::Inside(v, items) => {
                f(*v);
                for it in items {
                    match it {
                        InsideItem::Value(x) => f(*x),
                        InsideItem::Range(a, b) => {
                            f(*a);
                            f(*b);
                        }
                    }
                }
            }
            Op::Concat(vs) | Op::Str(_, vs) | Op::Dpi(_, vs) => vs.iter().for_each(|v| f(*v)),
            Op::Extract { value, lsb, .. } => {
                f(*value);
                f(*lsb);
            }
            Op::Mux(c, a, b) => {
                f(*c);
                f(*a);
                f(*b);
            }
            Op::Agg { target, args, .. } => {
                target.values(f);
                args.iter().for_each(|v| f(*v));
            }
            Op::New { args, .. } => args.iter().for_each(|v| f(*v)),
            Op::Call { callee, args } => {
                if let Callee::Method(v, _) = callee {
                    f(*v);
                }
                visit_args(args, f);
            }
            Op::SysCall(_, args) => visit_args(args, f),
        }
    }

    /// True if the op has an effect besides producing its value (must not be removed or reordered).
    pub fn has_effect(&self) -> bool {
        matches!(
            self,
            Op::Write { .. }
                | Op::Agg { .. }
                | Op::Call { .. }
                | Op::SysCall(..)
                | Op::Dpi(..)
                | Op::Trigger(_)
                | Op::NbTrigger(_)
                | Op::New { .. }
        )
    }
}

impl Op {
    /// Mutable form of [`Op::operands`]: visits the same operands in the same order.
    pub fn operands_mut(&mut self, f: &mut impl FnMut(&mut ValueId)) {
        match self {
            Op::Read(p) | Op::Trigger(p) | Op::NbTrigger(p) | Op::Triggered(p) => p.values_mut(f),
            Op::Write { place, value, kind } => {
                place.values_mut(f);
                f(value);
                if let WriteKind::NonBlocking { delay: Some(d) } = kind {
                    f(d);
                }
            }
            Op::Const(_) => {}
            Op::Un(_, a)
            | Op::Replicate(a, _)
            | Op::ZExt(a)
            | Op::SExt(a)
            | Op::Trunc(a)
            | Op::Cast(a)
            | Op::RealUn(_, a)
            | Op::IntToReal(a)
            | Op::RealToInt(a)
            | Op::BitsToReal(a)
            | Op::RealToBits(a) => f(a),
            Op::Bin(_, a, b) | Op::RealBin(_, a, b) => {
                f(a);
                f(b);
            }
            Op::Inside(v, items) => {
                f(v);
                for it in items {
                    match it {
                        InsideItem::Value(x) => f(x),
                        InsideItem::Range(a, b) => {
                            f(a);
                            f(b);
                        }
                    }
                }
            }
            Op::Concat(vs) | Op::Str(_, vs) | Op::Dpi(_, vs) => vs.iter_mut().for_each(f),
            Op::Extract { value, lsb, .. } => {
                f(value);
                f(lsb);
            }
            Op::Mux(c, a, b) => {
                f(c);
                f(a);
                f(b);
            }
            Op::Agg { target, args, .. } => {
                target.values_mut(f);
                args.iter_mut().for_each(f);
            }
            Op::New { args, .. } => args.iter_mut().for_each(f),
            Op::Call { callee, args } => {
                if let Callee::Method(v, _) = callee {
                    f(v);
                }
                visit_args_mut(args, f);
            }
            Op::SysCall(_, args) => visit_args_mut(args, f),
        }
    }
}

fn visit_args_mut(args: &mut [Arg], f: &mut impl FnMut(&mut ValueId)) {
    for a in args {
        match a {
            Arg::Val(v) => f(v),
            Arg::Place(p) => p.values_mut(f),
        }
    }
}

fn visit_args(args: &[Arg], f: &mut impl FnMut(ValueId)) {
    for a in args {
        match a {
            Arg::Val(v) => f(*v),
            Arg::Place(p) => p.values(f),
        }
    }
}

/// Edge sensitivity of one event term.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Edge {
    /// Any change of value (`@(x)`).
    Change,
    /// `posedge`
    Pos,
    /// `negedge`
    Neg,
    /// A named event being triggered.
    Event,
}

/// One term of an event expression: `edge place iff cond`.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct EventTerm {
    /// Edge kind.
    pub edge: Edge,
    /// Watched place. For `Pos`/`Neg` the LSB of the (selected) value is watched.
    pub place: Place,
    /// `iff` guard: a body evaluated (in the waiting instance) when the term fires; it must return
    /// a bit.
    pub iff: Option<BodyId>,
}

/// `@(t1 or t2 ...)`. `@*` is expanded by elaboration into the read set, or expressed with
/// `Sensitivity::Implicit` on a process.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct EventExpr {
    /// Terms; the wait completes when any fires.
    pub terms: Vec<EventTerm>,
}
