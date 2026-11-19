// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Operations (spec section 4.2).

use crate::body::{BodyId, Target, ValueId};
use crate::design::{FuncId, ImportId, PkgId};
use crate::place::{HierPath, Place};
use crate::types::{Const, TypeId};

/// Unary bit-vector operators.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug)]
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
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug)]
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
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug)]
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
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug)]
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
    /// Round to single precision (the value of a `shortreal`, LRM 6.12).
    ToShort,
}

/// String operations. Operand order is documented per variant.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug)]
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
    /// `(s) -> int`, `atoi`/`atohex`/`atooct`/`atobin` as LRM 6.16.9 words it: the leading run of
    /// digits and underscores, with no sign and no leading white space (radix 2, 8, 10 or 16).
    AtoLrm(u8),
    /// `(s) -> real`
    Atoreal,
    /// `(s, i) -> byte`
    Getc,
    /// `(s, i, c) -> string`: `s.putc(i, c)` as a value; elaboration assigns the result back to
    /// the string. No change when `i` is out of range or `c` is 0 (LRM 6.16.3).
    Putc,
    /// `(v) -> string`: `s.itoa(v)`, signed decimal, as a value to assign back (LRM 6.16.9).
    Itoa,
    /// `(v) -> string`: `s.hextoa(v)`, lower-case hex of the unsigned value, no leading zeros.
    Hextoa,
    /// `(v) -> string`: `s.octtoa(v)`
    Octtoa,
    /// `(v) -> string`: `s.bintoa(v)`
    Bintoa,
    /// `(r) -> string`: `s.realtoa(r)`, `%g` formatting.
    Realtoa,
    /// `(bits) -> string`, assignment of an integral to a string.
    FromBits,
    /// `(string) -> bits`, assignment of a string to an integral (width from the result type).
    ToBits,
}

/// Aggregate (queue, dynamic array, associative array) intrinsics acting on a place.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug)]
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
    /// `args = [v]`: sets the associative array's default, the value a read of a missing key returns
    /// (the `default:` of an assignment pattern, LRM 7.9.11).
    SetDefault,
    /// `exists(k)` -> bit
    Exists,
    /// `first(k)`: `args = [k]`, the current value of the key variable. Returns the smallest key,
    /// or `k` unchanged when the array is empty. The LRM status result (1 found / 0 empty) is
    /// `size() != 0` and is built by elaboration; so is the `-1` truncation case of 7.9.8.
    FirstKey,
    /// `last(k)`, like `FirstKey` with the largest key.
    LastKey,
    /// `next(k)`: `args = [k]`. Returns the smallest key greater than `k`, or `k` unchanged when
    /// there is none (so the LRM status is `result != k`).
    NextKey,
    /// `prev(k)`, like `NextKey` with the largest key smaller than `k`.
    PrevKey,
    /// `q[lo:hi]` of a queue or dynamic array; `args = [lo, hi]`; indices are clamped to the array
    /// (LRM 7.10.1). The result type is the queue type.
    Slice,
    // Array manipulation methods (LRM 7.12). Each takes the optional `with` clause of the
    // enclosing `Op::Agg`; `args` are then the values captured by that body (see `Op::Agg`).
    /// `find` -> queue of elements whose `with` is true.
    Find,
    /// `find_index` -> queue of indices (`int`, or the key type for associative arrays).
    FindIndex,
    /// `find_first` -> queue of 0 or 1 elements.
    FindFirst,
    /// `find_first_index`
    FindFirstIndex,
    /// `find_last`
    FindLast,
    /// `find_last_index`
    FindLastIndex,
    /// `min` -> queue of 0 or 1 elements (the first minimum).
    Min,
    /// `max` -> queue of 0 or 1 elements (the first maximum).
    Max,
    /// `unique` -> first element of each distinct `with` value, in array order.
    Unique,
    /// `unique_index`
    UniqueIndex,
    /// `sum` -> scalar of the `with` expression's width (the element width without `with`).
    Sum,
    /// `product`
    Product,
    /// `and` (bitwise)
    And,
    /// `or` (bitwise)
    Or,
    /// `xor` (bitwise)
    Xor,
    /// `sort`, ascending by the `with` expression (the element without `with`). Stable.
    Sort,
    /// `rsort`
    Rsort,
    /// `reverse`
    Reverse,
    /// `shuffle` (uses the design's `$urandom` stream)
    Shuffle,
    /// `map` (LRM 7.12.5): same shape as the source, each element replaced by the `with` value.
    Map,
    /// A reference to an element of a queue, dynamic array or associative array for a `ref` formal
    /// (LRM 13.5.2): `target` is the element place (`Index(container, i)`), the result is a handle to a
    /// one-field box object of the element's type that now stands in for the element (it moves with
    /// the element when the container changes and outlives the element's removal), so `ClassField(box,
    /// 0)` is the element for as long as the reference is held. Each call must be matched by
    /// `UnboxElem`.
    BoxElem,
    /// The end of a reference taken with `BoxElem`: `target` is the container place and `args = [box]`;
    /// once the last reference ends, the box in the container (if the element still exists) is
    /// replaced by the value in it.
    UnboxElem,
}

/// How a `Write` is scheduled (spec section 4.2).
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug)]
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
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum InsideItem {
    /// `==?` against a value.
    Value(ValueId),
    /// Inclusive range `[lo:hi]`.
    Range(ValueId, ValueId),
}

/// Who a `Call` calls.
#[derive(serde::Serialize, serde::Deserialize, Clone, PartialEq, Eq, Hash, Debug)]
pub enum Callee {
    /// Function/task of the executing definition.
    Func(FuncId),
    /// Package function/task.
    Pkg(PkgId, FuncId),
    /// Function/task of another instance, by hierarchical path.
    Hier(HierPath, FuncId),
    /// Non-virtual method of a class: `this` handle, the class that declares the method, method.
    /// Used for `super.f()`, constructors and non-virtual methods. The handle is passed as the
    /// callee's `params[0]`; `args` bind to the remaining parameters. A null handle is a runtime
    /// error.
    Method(ValueId, crate::types::ClassId, FuncId),
    /// Virtual method: `this` handle and a vtable slot, resolved through the object's runtime
    /// class (`Class::vtable`).
    Virtual(ValueId, u32),
    /// Static method of a class (no `this`).
    Static(crate::types::ClassId, FuncId),
}

/// A call argument: input by value, output/inout/ref by place (copy-in, copy-out).
#[derive(serde::Serialize, serde::Deserialize, Clone, PartialEq, Eq, Hash, Debug)]
pub enum Arg {
    /// An input value.
    Val(ValueId),
    /// A place for an `output`/`inout`/`ref` argument.
    Place(Place),
}

/// Display flavours.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug)]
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
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Severity {
    Fatal,
    Error,
    Warning,
    Info,
}

/// What an assertion asks of the assertion-control state (`VerilatedAssertCtlQuery`); `AnyOn`
/// is `VerilatedContext::assertOn()`, which unique/priority violations consult.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum AssertQuery {
    On,
    Kill,
    PassOnVacuous,
    PassOnNonvacuous,
    FailOn,
    AnyOn,
    /// No assertion control has run and the initial state holds: every assertion is on, no attempt is killed
    /// (a static assertion unit then skips the kill-counter acknowledgement, lane v9-sva2).
    Pristine,
}

/// System functions and tasks (a closed set; unknown names are an elaboration diagnostic).
/// The distribution of a [`SysFn::Dist`].
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum DistKind {
    Uniform,
    Normal,
    Exponential,
    Poisson,
    ChiSquare,
    T,
    Erlang,
}

impl DistKind {
    /// The code `carcilator_rt::probdist::DistKind::from_code` takes.
    pub fn code(self) -> u8 {
        self as u8
    }
}

/// What to read from the result of `SysFn::RandSolve`.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum RandOut {
    /// The success bit.
    Ok,
    /// The new RNG state string (`0`) or randc history (`1`).
    State(u8),
    /// The value of `w` bits at byte offset `off` of the packed variable values.
    Val { off: u32, w: u32 },
    /// The `idx`-th dynamic array or queue of the result (elements of `w` bits): the result
    /// type is the array type.
    Arr { idx: u32, w: u32 },
}

/// A clause 21.7.1 dump control task (see [`SysFn::DumpCtl`]).
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum DumpOp {
    Off,
    On,
    All,
    Limit,
    Flush,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, PartialEq, Eq, Hash, Debug)]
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
    /// The per-object RNG of a class instance, held in a hidden string property as its
    /// `get_randstate` text (empty: not seeded yet). `RngEnsure(state) -> string` seeds an
    /// empty state from the thread RNG (with no operand: a new object's RNG, seeded at construction); `RngSeed(seed) -> string` is `srandom`;
    /// `RngSet(old, new) -> string` is `set_randstate` (keeps `old` and warns on a bad string).
    RngEnsure,
    RngSeed,
    RngSet,
    /// `p.get_randstate()`, `p.set_randstate(s)` and `p.srandom(seed)` of a `process`
    /// (IEEE 1800-2023 18.13.3-18.13.5): operands `(handle[, state | seed])`. All processes
    /// share the one thread RNG here, so these read, replace and reseed it (a documented
    /// divergence: `docs/divergences.md`).
    ProcRandstate,
    ProcSetRandstate,
    ProcSrandom,
    /// `randomize()` (IEEE 1800-2023 18.6): `RandSolve { class }(rng, rc, args, inline, iargs) ->
    /// string`. `class` is the text of the class's constraint program (`carcilator_rt::solve`;
    /// empty: none), `rng` the object's RNG state string (empty: the thread RNG), `rc` its randc
    /// history, `args` the packed operands of the class program, `inline` the text of the
    /// inline `with {...}` program (a string value, empty: none) and `iargs` its packed operands.
    /// The result is the encoded outcome read by `RandOut`.
    RandSolve {
        class: String,
    },
    /// Streaming concatenation of operands that are not all fixed-size integral values
    /// (IEEE 1800-2023 11.4.14): `StreamPack { slice }(v...) -> string` flattens integral values,
    /// arrays, queues, structs and strings (a character is eight bits) into a run-time length
    /// bit stream (`carcilator_rt::stream`), then, for `slice` > 0 (`{<< slice {...}}`), reverses
    /// the order of its `slice`-bit blocks counted from the right.
    StreamPack {
        slice: u32,
    },
    /// `StreamReorder { slice }(stream) -> stream`: the block reversal alone.
    StreamReorder {
        slice: u32,
    },
    /// `StreamTake { off, w }(stream) -> bits(w)`: bits `off..off + w` from the left, zero past
    /// the end.
    StreamTake {
        off: u32,
        w: u32,
    },
    /// `StreamArr { off, w, dims }(stream) -> array`: the stream from bit `off` as elements of
    /// `w` bits (the last padded with zeros); `dims` are the element counts of the nested
    /// array dimensions, outermost first (0: as many as the rest of the stream fills, only
    /// for a queue or dynamic array). The result type is the array type.
    StreamArr {
        off: u32,
        w: u32,
        dims: Vec<u32>,
    },
    /// `StreamArrN { off, w }(stream, count) -> array`: `count` (a run-time value) elements of `w`
    /// bits from bit `off`, as a queue or dynamic array (a `with [a +: n]` unpack target, 11.4.14.4).
    StreamArrN {
        off: u32,
        w: u32,
    },
    /// `StreamSkip { off }(stream, bits) -> stream`: the stream without its first `off + bits`
    /// bits (`bits` a run-time value): the operands after a `with` item start there.
    StreamSkip {
        off: u32,
    },
    /// `ArrEq(a, b) -> bit`: two queues or dynamic arrays of the same type hold equal sizes and
    /// elements (`==`, `===`).
    ArrEq,
    /// `ObjCopy(h) -> handle`: a new object of the run-time class of `h` with a copy of its
    /// property values, no constructor run (`new h`, LRM 8.12). A null `h` is a fatal error.
    ObjCopy,
    /// `ObjId(h) -> longint`: a nonzero number identifying the object `h` points to (stable for
    /// the object's life), 0 for `null` (`weak_reference::get_id`, LRM 8.30.5).
    ObjId,
    /// `StreamStr(stream) -> string`: the whole bytes of the stream as a string (a stream
    /// assigned to a `string`).
    StreamStr,
    /// `RandPack(v...) -> string`: the values as packed little-endian bytes (`rt::randomize`).
    RandPack,
    /// A field of a `RandSolve` result.
    RandOut(RandOut),
    /// `rand_mode()` / `constraint_mode()` bits kept in a hidden string property (one byte per
    /// bit, set = disabled): `RandMode { set: false }(state, idx) -> bit` (1 = enabled),
    /// `RandMode { set: true }(state, idx, on) -> string`.
    RandMode {
        set: bool,
    },
    /// `$countbits(v, ctrl...)` (20.9): the number of bits of `v` equal to a control value.
    /// `set` has bit 0 for `'0`, bit 1 for `'1`, bit 2 for `'x`, bit 3 for `'z`.
    CountBits {
        set: u8,
    },
    /// `$dist_*` (20.15) as a pure function: operands `(seed, a[, b])` as 32-bit values, result
    /// a 64-bit value `{new_seed, result}` (`carcilator_rt::probdist`). The elaborator writes
    /// the new seed back to the seed variable.
    Dist(DistKind),
    /// The reset value of a variable under `--x-initial unique` / `--x-assign unique`
    /// (`VL_SCOPED_RAND_RESET_*`, `verilated.cpp:599-660`): no operands, the result type gives the
    /// width. The generator is seeded with `randSeed ^ H(scope) ^ salt`, where `H` is
    /// `VL_MURMUR64_HASH`, `scope` the name of the Verilator scope that holds the variable (the
    /// model's name, `""` for `--binary`, followed by the path of the enclosing `no_inline`
    /// module; a package's name for package code) and `salt` is `H` of the variable's name below
    /// that scope. `assign` is the `_ASSIGN_` form: random whatever `+verilator+rand+reset+` says
    /// (the value of an `'x` under `--x-assign unique`); otherwise 0 / all ones / random for
    /// 0 / 1 / 2.
    RandReset {
        scope: String,
        salt: u64,
        assign: bool,
    },
    /// `$finish(level)` (non-terminating, as in Verilator).
    Finish {
        level: u8,
    },
    /// Before a `$finish(n)` / `$fatal(n, ..)` in LRM mode (IEEE 1800-2023 20.2, the diagnostic level
    /// `n`): 0 prints nothing for the termination, 1 the location line and the simulation time, 2 adds
    /// the statistics (wall time, speed, cpu time, memory) of the simulation report.
    FinishLevel(u8),
    /// `$stop(level)`.
    Stop {
        level: u8,
    },
    /// The first half of a `$stop` (`vl_stop_maybe` with `maybe`): counts an error and gives 1
    /// when `+verilator+error+limit+` lets the run continue (printing the "ignored" note on the
    /// first). Elaboration follows a 0 with `Terminator::Finish(FinishKind::Stop)`.
    StopIgnored,
    /// `$fatal`/`$error`/`$warning`/`$info` with a format.
    Severity {
        sev: Severity,
        fmt: String,
    },
    /// `$clog2`
    Clog2,
    /// The strength of every bit of the net named by the place argument, from its drivers (LRM
    /// 28.12; `carcilator_rt::native::strength`): one byte per bit, bit `i` at bits `8i+7:8i`.
    /// Only `%v` of a net with several or unknown drivers emits it.
    NetStrength {
        /// Strength level of the charge a `trireg` holds (28.15.2): small 1, medium 2, large 4.
        charge: u8,
    },
    /// The strength of every bit of member `member` of a bidirectional switch network (LRM 28.8,
    /// 28.13, 28.14; `carcilator_rt::native::strength::switch_solve`). The arguments are the
    /// strength vectors (`NetStrength` of the hidden variable holding the member's own drivers)
    /// of the `n` members, then one control value per distinct control. `edges` are the switches:
    /// `(a, b, sense, resistive, control index, directed)`, sense 0 always on, 1 on at control 1, 2 on at 0;
    /// a directed edge (`rnmos` and kin) passes the signal of `a` to `b` only.
    SwitchSolve {
        n: u8,
        member: u8,
        edges: Vec<(u8, u8, u8, bool, u8, bool)>,
    },
    /// The four-state value of a strength vector (a `NetStrength` or `SwitchSolve` result); an
    /// ambiguous bit reads as `x`.
    StrValue,
    /// `$countones`, `$onehot`, `$onehot0`, `$isunknown`.
    CountOnes,
    OneHot,
    OneHot0,
    IsUnknown,
    /// `$fopen(name[, mode])` -> fd.
    Fopen,
    /// `$fclose(fd)`.
    Fclose,
    /// `$feof(fd)` -> int (1 once a read has hit the end of file).
    Feof,
    /// `$fgetc(fd)` -> int (the byte, or -1 at end of file).
    Fgetc,
    /// `$ungetc(c, fd)` -> int (0, or -1 on failure).
    Ungetc,
    /// `$ftell(fd)` -> int.
    Ftell,
    /// `$fseek(fd, offset, origin)` -> int (0 on success).
    Fseek,
    /// `$rewind(fd)` -> int (0 on success).
    Rewind,
    /// `$fflush([fd])`.
    Fflush,
    /// `$readmemh`/`$readmemb(file, mem[, start[, finish]])`: args = (file value, mem place,
    /// optional start and finish address values).
    ReadMem {
        hex: bool,
        /// IEEE 1800-2023 21.4 range rules (`Mode::lrm_sysio`): words past the end of the range are
        /// dropped, an `@address` outside it is a (non-fatal) error that ends the load. False keeps
        /// Verilator's fatal "address beyond bounds".
        lrm: bool,
    },
    /// `$writememh`/`$writememb(file, mem[, start[, finish]])`, same operands as `ReadMem`.
    WriteMem {
        hex: bool,
    },
    /// `$ferror(fd, str)`, split in two pure functions of the descriptor: the most recent file
    /// error number (`errno` of the last failed `$fopen`; 0 if none) and its `strerror` text.
    Ferror,
    FerrorMsg,
    /// `$monitoron` / `$monitoroff` (LRM 21.2.3). Turning it on prints once at the end of the
    /// current time step.
    MonitorOn,
    MonitorOff,
    /// `$fgets(str_place, fd)` -> int, characters read (0 at end of file).
    Fgets,
    /// `$fread(place, fd[, start[, count]])` -> int, bytes read. Operands: the place, the fd, then
    /// the optional start and count values (a missing start is passed as no operand).
    Fread,
    /// `$fscanf(fd, fmt, places...)` -> int, the number of assignments (-1 at end of file).
    /// `fmt` is the constant format.
    Fscanf {
        fmt: String,
    },
    /// `$sscanf(str, fmt, places...)`, same result as `Fscanf`.
    Sscanf {
        fmt: String,
    },
    /// `$test$plusargs(str)` -> bit.
    TestPlusargs,
    /// `$assertcontrol(control_type, assertion_type)` and `$asserton`/`$assertoff`/
    /// `$assertkill`/... (IEEE 1800-2023 20.11, `VerilatedContext::assertCtl`): the arguments
    /// are the control type and the assertion-type mask; `directives` is the directive mask.
    AssertCtl {
        directives: u8,
    },
    /// The assertion-control state for one assertion's type and directive masks
    /// (`assertCtlGet`) -> bit, or the 32-bit kill counter for `Kill`.
    AssertCtlGet {
        query: AssertQuery,
        types: u8,
        directives: u8,
        /// The assertion's label ("" when it has none), for a scoped control (`Design::assert_scoped`).
        label: String,
    },
    /// `$system(cmd)` -> int: runs `cmd` with the shell and returns its exit status
    /// (`verilated.cpp` `VL_SYSTEM_IN`, `std::system(..) >> 8`); no argument runs nothing.
    System,
    /// `$value$plusargs(fmt, place)` -> bit.
    ValuePlusargs {
        fmt: String,
    },
    /// `$timeformat(units, prec, suffix, width)`.
    Timeformat,
    /// `$printtimescale`; `true`: the LRM 20.4.2 layout `Time scale of (m) is ...`.
    PrintTimescale(bool),
    /// `$dumpfile(name)`: sets the context's dump file name (`VerilatedContext::dumpfile`).
    DumpFile,
    /// `$dumpvars(...)`. With `--trace*` (Verilator mode) the first one opens the model-internal
    /// dumper on the dump file (`_traceDumpOpen`) and the level and scope arguments are ignored, as
    /// Verilator ignores them (`V3EmitCFunc.h` `AstDumpCtl`). With `lrm` it is IEEE 1800-2023
    /// 21.7.1.2: the optional value operand is the number of levels (0: all) and `targets` name
    /// the scopes and variables (dotted hierarchical paths; none: every top scope); the first
    /// one writes the four-state VCD header and the initial values at the end of the time step.
    DumpVars {
        /// The model is built with `--trace*`; without it (and without `lrm`) the call only
        /// prints `-Info: <file>:<line>: $dumpvar ignored, as Verilated without --trace`.
        trace: bool,
        /// LRM clause 21.7 mode: `trace` is false and no Verilator compatibility was asked for.
        lrm: bool,
        targets: Vec<String>,
    },
    /// `$dumpoff`, `$dumpon`, `$dumpall`, `$dumplimit(n)`, `$dumpflush` in LRM mode (21.7.1.3 to
    /// 21.7.1.6): the operand of `Limit` is the size in bytes.
    DumpCtl(DumpOp),
    /// `$dumpports(scope_list, filename)` (21.7.3.1): the extended VCD of the ports of the
    /// instances `targets` (dotted hierarchical paths; none: the instance of the call). The
    /// operands are the instance path of the call (`%m`) and, when `file` is set, the file name
    /// (else `dumpports.vcd`). The file is written from the end of the current time step.
    DumpPorts {
        targets: Vec<String>,
        file: bool,
    },
    /// `$dumpportsoff`, `$dumpportson`, `$dumpportsall`, `$dumpportslimit(size, file)`,
    /// `$dumpportsflush` (21.7.3.2 to 21.7.3.5): the operands are the size (`Limit` only) and the
    /// file name when `file` is set (else every file opened by `$dumpports`).
    DumpPortsCtl {
        op: DumpOp,
        file: bool,
    },
    /// Accepted and ignored (`$dumpon`, `$dumpoff`, `$dumpall`, `$dumpflush`, `$dumplimit` with
    /// `--trace*`, where Verilator ignores them).
    Ignored(String),
    /// `process::self()`: the argument is a freshly allocated process object that becomes the
    /// calling thread's process handle unless it already has one; returns the handle.
    ProcSelf,
    /// `p.status()` -> `process::state` as an int (0 FINISHED, 1 RUNNING, 2 WAITING, 3 SUSPENDED,
    /// 4 KILLED).
    ProcStatus,
    /// `p.kill()`: end the process and its descendants.
    ProcKill,
    /// `p.suspend()`: the process stops running until `resume`.
    ProcSuspend,
    /// `p.resume()`.
    ProcResume,
    /// `$exit` (LRM 24.7): ends every initial procedure of the calling thread's program, and
    /// their descendants. A call from a thread that does not originate in a program initial
    /// procedure is ignored.
    ProgExit,
    /// A covergroup operation of the runtime coverage database (`carcilator_rt::cov::op`): `op`
    /// is the operation code, `text` its constant strings (`\u{1f}`-separated), the value
    /// arguments are widened to 128 bits. The result type says what comes back (an `int`, a real
    /// or a string).
    Cov {
        op: u16,
        text: String,
    },
}

/// A DPI import identifier is in `design.rs`; calls are `Op::Dpi`.
#[derive(serde::Serialize, serde::Deserialize, Clone, PartialEq, Debug)]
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
    /// `$bitstoshortreal`
    BitsToShort(ValueId),
    /// `$shortrealtobits`
    ShortToBits(ValueId),
    /// String operation.
    Str(StrOp, Vec<ValueId>),
    /// Aggregate intrinsic on the container at `target`.
    ///
    /// `with` is the body of a `with` clause. Its parameters are `item`, `index`, then one per
    /// element of `args` (values the clause captures from the enclosing body; a `with` body cannot
    /// see its caller's locals otherwise). It returns the clause's value. Only the array
    /// manipulation operations (`Find` .. `Map`) take a `with`; for them `args` holds only the
    /// captures.
    Agg {
        op: AggOp,
        target: Place,
        args: Vec<ValueId>,
        with: Option<BodyId>,
    },
    /// Queue or dynamic-array literal/concatenation `{a, b, c}`: each item is a value, or (flag
    /// set) an array whose elements are spread. The result type is the queue/dynamic type.
    Build(Vec<(ValueId, bool)>),
    /// `new` of a class (`ty` is a class type; `args` go to the constructor) or `new[n]` of a
    /// dynamic array (`args` = size, then optionally the array to copy).
    New { ty: TypeId, args: Vec<ValueId> },
    /// Handle comparison `a == b` (or `!=` when `ne`) for class handles, chandles and `null`:
    /// true when both refer to the same object. Result is one two-state bit.
    HandleEq { a: ValueId, b: ValueId, ne: bool },
    /// True if the handle is non-null and its object's class is `class` or derives from it.
    InstanceOf(ValueId, crate::types::ClassId),
    /// `$cast` core: the same handle retyped to `class` if the object is an instance of it, else
    /// `null` (also for a null source). The result type is `Class(class)`.
    DownCast(ValueId, crate::types::ClassId),
    /// Function/task call (task calls may suspend).
    Call { callee: Callee, args: Vec<Arg> },
    /// System function/task.
    SysCall(SysFn, Vec<Arg>),
    /// DPI-C import call.
    Dpi(ImportId, Vec<ValueId>),
    /// DPI import call with `output`/`inout` arguments: like `Call`, `Arg::Val` is an input and
    /// `Arg::Place` is copied in and back out. The value is the C return value (void: none).
    DpiCall { import: ImportId, args: Vec<Arg> },
    /// `-> ev`
    Trigger(Place),
    /// `->> ev`
    NbTrigger(Place),
    /// `ev.triggered`
    Triggered(Place),
    /// `disable fork` (`Target::ForkChildren`), `disable <task>` (`Target::Func`) or `disable
    /// <named block/fork>` (`Target::Scope`). Execution continues with the next op unless the
    /// executing thread is itself unwound or ended by the disable.
    Disable(Target),
    /// Leave the named block `scope` entered by `Terminator::ScopeEnter` (no effect if a `disable`
    /// already left it). The void value.
    ScopeLeave(u32),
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
            Op::Const(_) | Op::Disable(_) | Op::ScopeLeave(_) => {}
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
            | Op::BitsToShort(a)
            | Op::ShortToBits(a)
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
            Op::Build(items) => items.iter().for_each(|(v, _)| f(*v)),
            Op::HandleEq { a, b, .. } => {
                f(*a);
                f(*b);
            }
            Op::InstanceOf(a, _) | Op::DownCast(a, _) => f(*a),
            Op::Call { callee, args } => {
                if let Callee::Method(v, ..) | Callee::Virtual(v, _) = callee {
                    f(*v);
                }
                visit_args(args, f);
            }
            Op::SysCall(_, args) | Op::DpiCall { args, .. } => visit_args(args, f),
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
                | Op::DpiCall { .. }
                | Op::Trigger(_)
                | Op::NbTrigger(_)
                | Op::Disable(_)
                | Op::ScopeLeave(_)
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
            Op::Const(_) | Op::Disable(_) | Op::ScopeLeave(_) => {}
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
            | Op::BitsToShort(a)
            | Op::ShortToBits(a)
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
                if let Callee::Method(v, ..) | Callee::Virtual(v, _) = callee {
                    f(v);
                }
                visit_args_mut(args, f);
            }
            Op::SysCall(_, args) | Op::DpiCall { args, .. } => visit_args_mut(args, f),
            Op::Build(items) => items.iter_mut().for_each(|(v, _)| f(v)),
            Op::HandleEq { a, b, .. } => {
                f(a);
                f(b);
            }
            Op::InstanceOf(a, _) | Op::DownCast(a, _) => f(a),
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
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug)]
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
#[derive(serde::Serialize, serde::Deserialize, Clone, PartialEq, Eq, Hash, Debug)]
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
#[derive(serde::Serialize, serde::Deserialize, Clone, PartialEq, Eq, Hash, Debug)]
pub struct EventExpr {
    /// Terms; the wait completes when any fires.
    pub terms: Vec<EventTerm>,
}
