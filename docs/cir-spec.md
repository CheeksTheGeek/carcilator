# CIR: Carcilator IR (draft 1, 2026-10-25)

CIR is the single internal representation between slang and code generation (`docs/design-v2.md` §3.1).
This document fixes its shape. It is reviewed against representative `test_regress` designs before
implementation (plan task V2-2).

## 1. Principles

1. **slang decides semantics, CIR records them.**
   - Every type, width, signedness and constant comes from slang's frozen `Design`.
   - CIR never re-derives widths.
   - Implicit conversions are explicit ops, because slang's `Conversion` nodes map one-to-one.
2. **One body form for all behaviour.** Continuous assigns, `always_*`, `initial`, `final`, functions,
   tasks and assertion bodies are all an SSA control-flow graph (CFG).
   - "Combinational graph", "clock domains" and "arcs" are analyses (views) over bodies.
   - They are not separate representations, so every optimisation sees one IR.
3. **Places vs values.** Storage is addressed by *places*: variables, elements, slices and fields.
   - Places are read into SSA *values* and written from them.
   - Writes carry their scheduling kind (blocking, non-blocking, force, release, procedural assign).
   - This keeps the IEEE region semantics explicit in the IR.
4. **Per Definition, not per instance.** A Definition is one unique elaborated body (module, interface
   or program, with its parameter values). Instances form a tree that references Definitions.
   - Each Definition compiles once.
   - Cross-instance references are explicit and resolved to (instance path, variable).
5. **Arena plus typed ids, plain enums.** No global mutable tree. Every Definition is an independent arena.
   - Passes take `&Definition` / `&mut Definition`, so they run in parallel across Definitions.
   - The node set is small: about 60 operation kinds in total, against Verilator's 496.

## 2. Top level

```rust
pub struct Design {
    pub types: TypeTable,                 // interned, shared, immutable after elab
    pub defs: IndexVec<DefId, Definition>,
    pub packages: IndexVec<PkgId, Package>,   // package-scope vars + functions (a Definition-like body)
    pub classes: IndexVec<ClassId, Class>,
    pub insts: IndexVec<InstId, Instance>,     // the elaborated hierarchy
    pub tops: Vec<InstId>,
    pub timescale: TimeScale,                  // global precision; per-def units in Definition
    pub files: SourceMap,                      // file table for SrcLoc
}
pub struct Instance {
    pub name: Symbol,                // instance name (for %m, hierarchy, tracing)
    pub def: DefId,
    pub parent: Option<InstId>,
    pub children: Vec<InstId>,       // in declaration order
    pub ports: Vec<PortBinding>,     // one per port of def, in port order
    pub loc: SrcLoc,
}
pub enum PortBinding {
    /// Input or output: a continuous connection between a parent-side place/expression and the
    /// child port var. Direction and width conversion are explicit in `conn` (a parent-side body).
    Connect { port: VarId, conn: BodyId /* in the parent's definition */ },
    /// inout / ref / interface: the child port aliases parent storage (net merge or reference).
    Alias { port: VarId, target: HierPlace },
    Unconnected { port: VarId },
}
```

`Definition`:

```rust
pub struct Definition {
    pub name: Symbol, pub kind: DefKind /* Module | Interface | Program */,
    pub time_unit: TimeUnit, pub time_precision: TimeUnit,
    pub vars: IndexVec<VarId, Var>,            // ports, nets, variables, params (as consts), memories
    pub procs: IndexVec<ProcId, Process>,
    pub funcs: IndexVec<FuncId, Func>,
    pub bodies: IndexVec<BodyId, Body>,        // every CFG lives here
    pub modports: Vec<Modport>,                // interfaces only
    pub loc: SrcLoc,
}
pub struct Var {
    pub name: Symbol, pub ty: TypeId,
    pub kind: VarKind,     // Port{dir} | Net{kind: NetKind, resolution: Resolution} | Variable{lifetime}
                           // | Param{value: Const} | Genvar-free (genvars are elaborated away)
    pub init: Option<BodyId>,                  // declaration initializer (static: time 0 semantics)
    pub attrs: VarAttrs,   // public, tracing on/off, split_var, isolate... (from metacomments/.vlt)
    pub loc: SrcLoc,
}
pub struct Process {
    pub kind: ProcKind,    // ContAssign | Initial | Final | Always | AlwaysComb | AlwaysLatch | AlwaysFF
    pub sens: Sensitivity, // explicit event list, implicit (@*, always_comb: computed read set), or none
    pub body: BodyId,
    pub loc: SrcLoc,
}
```

## 3. Types

Interned (`TypeId`), shared by all definitions:

| Kind | Fields | Notes |
|---|---|---|
| `Bits` | width, signed, four_state | every integral and packed type lowers here; packed structs, unions and arrays keep a **view** (field and dimension map) for `Field`/`Index` places and tracing |
| `Real`, `ShortReal`, `RealTime` | | |
| `String`, `Chandle`, `Event` | | |
| `Unpacked` | elem, dims: `[Range]` | fixed-size unpacked arrays; memories |
| `Dynamic`, `Queue { bound }`, `Assoc { key }` | elem | |
| `Struct` / `Union` (unpacked) | fields `(name, TypeId)` | |
| `Class` | `ClassId` | handle type |
| `Enum` | base `Bits`, items `(name, Const)` | values for `%p`/`.name()`; arithmetic uses the base |
| `Void`, `Null` | | |

`four_state` is decided by elaboration. With `--four-state` it comes from slang (`logic`/`reg`/nets are
four-state, `bit`/`int` two-state). By default (Verilator's model) elaboration lowers every type to two-state
and replaces X/Z bits of literals by 0 (1 with `--x-assign 1`), except in wildcard positions (case items,
`===`/`!==`/`==?`/`!=?` and `inside` operands), which keep their four-state constants. A design with a Z
literal, `tri*` net or `inout` port is elaborated a second time with four-state nets and `inout` ports so
that Z survives resolution; reads cast to two-state. `Definition.four_state` records which mode produced a
definition (printed as the `two-state` suffix). DPI signatures must keep their declared four-state types when
elaboration lowers them (the ABI differs: `svLogicVecVal` vs `svBitVecVal`).

## 4. Bodies (SSA CFG)

```rust
pub struct Body {
    pub blocks: IndexVec<BlockId, Block>,
    pub values: IndexVec<ValueId, ValueDef>,    // type + defining op + loc
    pub locals: IndexVec<LocalId, Local>,       // automatic variables and temporaries (places)
    pub entry: BlockId,
    pub params: Vec<LocalId>,                   // functions/tasks: arguments by direction
}
pub struct Block { pub ops: Vec<ValueId /* op results, in order */>, pub term: Terminator }
```

- **SSA:** values are defined once and blocks take no arguments.
- **Mutable locals.** Automatic variables and the loop variables of `for`/`foreach` are `Local` places,
  written and read by ops. A later pass promotes locals to SSA where profitable. The front end stays
  simple, and the IR still supports full SSA optimisation.

### 4.1 Places

```rust
pub enum Place {
    Var(VarId),                         // this definition's storage
    Local(LocalId),                     // body-local
    Hier(HierPath, VarId),              // cross-module reference (resolved instance path relative/absolute)
    Pkg(PkgId, VarId),
    ClassField(ValueId /*handle*/, FieldId),
    Index(Box<Place>, ValueId),         // unpacked element, or packed dim (bit/word select)
    Slice(Box<Place>, ValueId /*lsb*/, u32 /*width*/, SliceDir),  // part-select, +: / -:
    Field(Box<Place>, u32),             // struct/union member
    Concat(Vec<Place>),                 // {a, b} = ... lvalue concatenation
}
```

Out-of-range index semantics (reads give X/0; writes are dropped) are part of `Index`/`Slice`.

### 4.2 Ops (value-producing or effectful), about 60 kinds

- **Storage**
  - `Read(Place)`.
  - `Write { place, value, kind }`, where `kind` is one of `Blocking`, `NonBlocking { delay: Option<ValueId> }`,
    `Force`, `Release`, `ProcAssign`, or `ProcDeassign`.
- **Constants:** `Const(Const)`, holding a `carc-number`-backed bitvector, a real, a string, or an
  aggregate literal.
- **Bitvector arithmetic:** `Add Sub Mul Div Mod Pow Neg`, with signedness from the operand types.
- **Bitwise and reduction:** `And Or Xor Not Xnor RedAnd RedOr RedXor`.
- **Shifts:** `Shl Shr AShr`. The shift amount is any width, with LRM semantics.
- **Comparisons:**
  - `Eq Ne CaseEq CaseNe WildEq WildNe`;
  - `Lt Le Gt Ge`, signed or unsigned per the operand types;
  - `Inside(value, ranges)`.
- **Logical:** `LogAnd LogOr LogNot LogImpl LogEquiv`.
- **Bit layout:**
  - `Concat(Vec)`, `Replicate(value, n)`;
  - `Extract(value, lsb: ValueId, width)` (a dynamic part-select on a value);
  - `ZExt SExt Trunc`, `Mux(cond, a, b)` (`?:` with LRM X-merge).
- **Real and string:**
  - real arithmetic, comparisons and math functions;
  - conversions `IntToReal RealToInt BitsToReal RealToBits`;
  - string ops (`len`, `substr`, compare, concat, `toupper`, `atoi`, `getc`, and the mutators `putc`, `itoa`, `hextoa`, `octtoa`, `bintoa`, `realtoa` which are value-returning: elaboration assigns the result back to the string).
- **Aggregates:** `Agg{op, target, args, with}` for queues, dynamic arrays, associative arrays and
  (for the array manipulation methods) fixed arrays; `Build` for queue/dynamic literals and
  concatenations; `New` (class or array). Details in section 9, "Containers".
- **Calls:**
  - `Call(FuncId | PkgFunc | Method, args)`;
  - `SysCall(SysFn, args)`. `SysFn` is a closed enum: `$display` family (with a pre-parsed format),
    `$time`, `$random`, `$urandom`, `$readmem*`, `$fopen`, `$fwrite`, `$finish`, `$stop`, `$clog2`, ...;
  - `Dpi(ImportId, args)` (input-only imports) and `DpiCall { import, args: Vec<Arg> }` (any import; `output`/`inout` arguments are `Arg::Place`).
- **Events:** `Trigger(event place)` and `NbTrigger`.
- **Assertions:** `AssertImmediate { kind, cond, pass: BlockId, fail: BlockId }`. Concurrent assertions
  are lowered by `carc-elab` into processes (sampled values plus a state machine), as their own phase.

### 4.3 Terminators

```rust
pub enum Terminator {
    Jump(BlockId),
    Branch { cond: ValueId, then_: BlockId, else_: BlockId, x_is: XBranch /* LRM: x/z -> else */ },
    Switch { value, cases: Vec<(CaseLabel, BlockId)>, default: BlockId,
             mode: CaseMode /* case | casez | casex | inside */, check: UniqPrio /* unique|priority|none */ },
    Return(Option<ValueId>),
    // Suspension points: only in processes/tasks; make the body a coroutine.
    Delay { amount: ValueId, resume: BlockId },
    Wait  { event: EventExpr, resume: BlockId },       // @(posedge a or b iff c), named events, @*
    WaitCond { cond_body: BodyId, resume: BlockId },   // wait(expr)
    Fork { branches: Vec<BlockId>, join: JoinKind, resume: BlockId },
    Disable(Target), Finish(FinishKind), Unreachable,
}
```

Bodies without suspension terminators are plain functions. This is the "purely clocked RTL never pays
for timing" property (design-v2 §3.2).

## 5. Semantics of evaluation (what the interpreter implements)

- **The IEEE 1800 stratified event queue:**
  - preponed;
  - active (with inactive `#0`);
  - NBA;
  - observed;
  - reactive (with re-inactive and re-NBA);
  - postponed.
- **Continuous assigns and port connections** are processes sensitive to their read sets.
- **`always_comb` and `always @*`** use the read sets computed by analysis, with LRM rules: functions
  are included, and variables written in the block are excluded for `always_comb`. `always_comb` also
  runs at time 0.
- **Nets with multiple drivers** resolve per `Resolution` (wire, wand, wor, tri0/1, trireg, and
  user-defined nettypes) with strengths where they are modelled.
- **Four-state operators** follow the LRM tables, and two-state lowering is semantics-preserving where
  values are known. `--x-assign` and `--x-initial` choose how X is materialised.

The interpreter (`carc-interp`) is the executable definition of the above. The optimiser and the backends
must match it: `opt(N) ≡ interp`, `rust(N) ≡ interp`.

## 6. Analyses (views, not representations)

1. **Read and write sets** per process, at place granularity (variable, element or bit range).
2. **Driver graph:** which processes write which places; multi-driver detection.
3. **Clock domains:** processes whose sensitivity is an edge of a clock-like signal.
4. **Combinational graph:** processes without suspension and with implicit or level sensitivity. Its
   strongly connected components (SCCs) give the cycles, where Verilator would report UNOPTFLAT.
5. **Arcs:** for each state element, the combinational cone that computes its next value (as in Arcilator).
6. **Activity partitions:** groups of combinational logic that can be skipped when their inputs are
   unchanged (as in ESSENT).

The scheduler, `carc-sched`, builds a static schedule from these:
- triggers;
- levelised combinational evaluation;
- non-blocking-assignment (NBA) commits;
- settle loops only for SCCs.

Anything that cannot be scheduled statically keeps dynamic event-driven evaluation through the same
runtime the interpreter models.

## 7. Mapping from slang (carc-elab)

| slang | CIR |
|---|---|
| Instance body (deduplicated by `instance_body_has_same_type` plus parameter values) | `Definition` |
| `Instance` symbol | `Instance` plus `PortBinding`s; `port_internal_symbol` gives the child var |
| Net / Variable / Parameter symbols | `Var` (parameters become `Param{value}` from slang constants) |
| ContinuousAssign, ProceduralBlock | `Process` (+ `Body`) |
| Subroutine | `Func` |
| Expression tree | SSA ops; `Conversion` becomes ZExt/SExt/Trunc/IntToReal; selects become Extract or Place |
| Statement tree | CFG blocks and terminators; loops become back-edges; `disable` becomes Jump/Disable |
| TimingControl | `Delay` / `Wait` / `WaitCond` terminators |
| Hierarchical references | `Place::Hier` with a resolved path |
| System subroutines | `SysCall` by name (closed enum; unknown names produce an UNSUPPORTED diagnostic) |
| Diagnostics locations | `SrcLoc` from slang source ranges, resolved through the Session |

The binding traps (bindings guide T1–T13) apply. In particular:
- match on kinds rather than relying on `left()`/`right()`;
- check `kind()` before using enum getters;
- `IntegralFlags::UNSIGNED` is 0.

## 8. Open points for review

- Whether `Place::Concat` should exist, or be lowered to multiple `Write`s with a single read of the RHS.
  The lowering affects non-blocking-assignment atomicity.
- How interfaces and modports map: keep them as Definitions with alias bindings (current proposal), or
  flatten them into the parent.
- Classes: dispatch representation and memory policy are **decided**, see section 9, "Classes".
- Constraint and randomize representation: a separate `Constraint` IR attached to classes.

## 9. Implementation notes: where `carc-ir` differs from the draft above (2026-10-25)

The Rust types in `crates/carc-ir` are the source of truth; these are the departures from the prose
above, with reasons.

- **Grouped ops.** Unary and binary operators are `Op::Un(UnOp, a)` and `Op::Bin(BinOp, a, b)` (with
  `RealBin`/`RealUn`/`Str`/`Agg` likewise) instead of one `Op` variant per operator. Result shapes
  come from `carc_ir::infer`, shared by the builder and the verifier. Reason: one place defines each
  operator's width/sign/four-state rule.
- **`Type::Unpacked` has one `range`**, nested for multi-dimensional arrays, instead of a `dims` list.
- **`Assert` is a terminator** (`Terminator::Assert{kind,cond,pass,fail}`), not an op, because the
  pass/fail actions are control flow.
- **Constants** are `Const::Bits(ConstBits)` with explicit value and unknown planes on `u64` limbs, not
  backed by `carc-number`, so `carc-ir` has no dependencies.
- **Index conventions.** `Place::Index` on unpacked arrays, queues, dynamic and associative arrays and
  on packed array views uses the declared SV index; on a plain bit-vector it is a zero-based LSB
  offset (elaboration normalises). `Place::Slice` always takes a zero-based LSB offset.
- **Sensitivity.** `EventExpr` has no `*`; `@*` / `always_comb` / `always @(*)` are
  `Sensitivity::Implicit`. `Sensitivity::None` is for `initial`/`final` and processes whose body
  starts with its own `Wait`.
- **Port bindings.** `PortBinding::Connect{port, conn}`: `conn` is a body of the parent's definition,
  run as an implicit continuous-assign process in the parent instance, reaching the child's port
  through `Place::Hier(HierPath::child(i), port)`. `Alias` shares storage between the two cells.
- **Calls.** `Op::Call` and `Op::SysCall` take `Vec<Arg>` where `Arg::Val(v)` is by value and
  `Arg::Place(p)` is by reference (output/inout/ref arguments).
- **Hierarchical places** are `HierPath{root: Up(n)|Top(n), steps}` with child indices, not names.
- **Fork children (`carc-interp`).** Each branch of `Terminator::Fork` starts a thread at the branch
  block with a copy of the parent's SSA values and the parent's locals (shared). A child ends when it
  executes `Return` or *enters the fork's `resume` block*; the parent resumes there once the join
  condition holds. `JoinNone` resumes the parent immediately.
- **`Explicit` sensitivity** places are resolved once, at process start, with only the body's
  `Const` ops evaluated. An event place whose index depends on a non-constant value is an error.
- **`Alias` target paths** are relative to the *binding instance's parent*, like `Connect`.
- **`Var.init` bodies** return the initial value (`Return(Some(v))`) and run once before time 0.
- **Classes (decision, 2026-10-25).** The §8 questions are settled as follows.
  - *Representation.* A parameterized class is an elaborated specialization: one `Class` per
    specialization, with no generics in CIR. `Class::fields` are the class's own instance fields; a
    `FieldId` indexes the flattened layout (base fields first, `Design::class_fields`). Statics live
    in `Class::statics` and are addressed by `Place::ClassStatic(class, index)`; their initialisers
    are `Class::static_inits`, run once before time 0. `Class::ctor` is called by `Op::New` with
    `this` as `params[0]` followed by the `new` arguments. Elaboration emits, in every constructor,
    the explicit `super.new(...)` call (`Callee::Method(this, base, base_ctor)`, implicit
    `super.new()` when the source has none, LRM 8.15) and then the property initialisers in
    declaration order, then the user body. A non-static method's `params[0]` is `this`
    (`Type::Class(self)`).
  - *Dispatch: a vtable by slot, not a match on class id.* `Class::vtable` maps a slot number to the
    implementing `(class, function)`. A derived class's table begins with its base's, so a slot
    number is valid for every subclass; an override replaces the entry and a new virtual method
    appends a slot. `Callee::Virtual(this, slot)` reads the object's runtime class and calls
    `vtable[slot]`, which is O(1) per call. A match on class id would be O(depth) in the interpreter
    and would have to be regenerated whenever a class is added, whereas the table is a plain
    data structure that `carc-emit` can lay out as a static array and that survives separate
    compilation of packages. `super.f()` and calls to non-virtual methods use `Callee::Method`
    (statically bound); static methods use `Callee::Static`. `Op::InstanceOf`, `Op::DownCast` and
    `Op::HandleEq` cover `$cast`, up/down casts and handle comparison.
  - *Memory policy: reference counting* (as Verilator's `VlClassRef`). A handle is a counted
    reference, an object dies the moment its last handle is dropped, and `null` is the empty handle.
    SystemVerilog has no destructors, so the policy is unobservable except through memory; a
    deterministic count needs no collector thread, no stop-the-world pause and no
    scheduler/GC interaction, which matters for `carc-emit` output that must be a plain library.
    The cost is that reference cycles leak, exactly as in Verilator; no cycle collector is
    planned. The interpreter uses `Rc`.
  - *Errors.* Dereferencing a null handle (field access, method call) is a runtime error:
    the interpreter returns `ExitStatus::Error("null object dereference")`.
  - *Analysis note.* Reads and writes through a handle are dynamic: `carc-interp`'s read/write set
    discovery (`collect_rw`, used for `wait (cond)` sensitivity) does not follow handles, so a
    `wait` on a condition that reads class fields re-evaluates only on changes to the cells the
    condition reads directly. Constraints/`randomize` remain open (section 8).
- **Containers (decision, 2026-10-25).**
  - Interpreter values: queues and dynamic arrays are `Value::Array`, associative arrays are
    `Value::Map`, kept sorted by key. Integral keys compare numerically and independent of width
    (signed when the key type is signed; wildcard keys are unsigned, LRM 7.8.1), `string` keys
    lexicographically. A read of a missing entry yields the nonexistent-element value of the element
    type and creates nothing; a write creates it.
  - Queue index rules (LRM 7.10.1): an out-of-range or x/z read is the nonexistent-element value,
    a write at `len` appends (`Q[$+1]`), any other out-of-range write is ignored. Dynamic arrays
    never grow by indexing.
  - `Type::Queue{bound: Some(n)}`: `n` is the highest legal index (`[$:n]`), so the queue holds at
    most `n + 1` elements; every store discards the excess (LRM 7.10.5). Verilator agrees.
  - `AggOp::FirstKey/LastKey/NextKey/PrevKey` take the key variable's current value as `args[0]`
    and return the new key, or that value unchanged when there is none. The LRM status result is
    `size() != 0` for `first/last` and `result != k` for `next/prev`; elaboration builds it, and the
    `-1` truncation case of 7.9.8.
  - `with` clauses are bodies with parameters `(item, index, captures...)` returning the clause
    value; `args` of an array manipulation `Agg` are the captures. The result of `sum/product/and/or/
    xor` has the width of `Op::Agg`'s type (elaboration sets it to the `with` expression's width, or
    the element's, LRM 7.12.3); reductions of an empty array are 0 (as Verilator). `find*`, `min`,
    `max`, `unique*` return queues (`*_index` of `int`, or of the key type for associative arrays);
    `min`/`max` return the first extreme element. `shuffle` draws from the design's `$urandom`
    stream, so the permutation differs from Verilator's `std::shuffle`.
  - `pop_front/pop_back` on an empty queue return the nonexistent-element value and leave the queue
    unchanged (LRM 7.10.2.4).
- **System tasks (decision, 2026-10-25).** `$sscanf`/`$fscanf` (`SysFn::Sscanf`/`Fscanf`, constant format, destinations are `Arg::Place`) return the number of assignments, or -1 when the input is exhausted before any conversion; `%d %h/%x %o %b %s %c %e/%f/%g %%`, a width and `*` are supported, and `x`/`z`/`?` digits give unknown bits. `$fgets(place, fd)` returns the characters read (0 at end of file). `$readmem*`/`$writemem*` take optional start and finish addresses, counted in the declared index range, lowest address first. `$monitoron` re-arms the monitor so it prints once at the end of the current time step; `$monitoroff` suppresses it.
- **User-defined nettypes (decision, 2026-10-25).** `Resolution::User(f)` names a function in the net's defining definition (package nets: the package) taking the driver values as one dynamic array and returning the net value; the net may have any data type, not only vectors. It is evaluated once at time zero with an empty array, then after every driver write (LRM 6.6.7). Drivers are tracked per continuous-assignment/port driver, so the array order is driver creation order.
- **DPI-C (decision, 2026-10-25).** `Design.imports` hold `DpiImport {name, args, ret, dirs, pure_fn, context, is_task}`; `Design.exports` hold `DpiExport {c_name, pkg|def, func}`. The interpreter converts values to `DpiArg` (svdpi.h layouts) and calls a `DpiHost`; it contains no `unsafe`. The `carc-dpi` crate provides the C-ABI host (`dlopen`, SysV x86-64 / AAPCS64 register calls). Type mapping (LRM H.7.2, H.9): two-state 1-bit `svBit`; two-state signed 8/16/32/64-bit `char`/`short`/`int`/`long long`; other two-state `svBitVecVal*`; four-state 1-bit `svLogic` (0, 1, 2 = z, 3 = x); other four-state `svLogicVecVal*` (`aval`, `bval` per 32-bit word, least significant word first; bits 0 = (0,0), 1 = (1,0), z = (0,1), x = (1,1)); `real` `double`; `shortreal` `float`; `string` `const char*`; `chandle` `void*`. Unsigned integer atoms are indistinguishable from `bit [N-1:0]` in CIR and take the `svBitVecVal*` form; elaboration casts. `output`/`inout` are passed by pointer and copied back after the call. A `context` import may call exports through `DpiExports` (Rust hosts only: C code calling an export needs a C-callable symbol per export, which `carc-dpi` does not generate). An export called from a `context` import runs in the nearest enclosing instance of its defining module (LRM 35.5.3). The interpreter ignores `pure_fn`, `context` and `is_task` (every call is executed, in program order); an exported task that blocks, and import-to-export-to-import re-entry, are `ExitStatus::Error`. Limits: 6 integer-class and 8 floating-point arguments per C call; no host installed is an `ExitStatus::Error`.
- **Drive strengths (decision, 2026-10-25).** `Definition.drives` lists `(ProcId, DriveStrength{zero, one})` for `ContAssign` processes (`Strength` = highz < weak < pull < strong < supply; unlisted = strong). `pullup`/`pulldown` are a `ContAssign` of constant 1/0 with `pull` strength. On `wire`/`tri`/`tri0`/`tri1`/`trireg` nets the strongest contribution per bit wins, equal strengths that disagree (or an `x` at the top level) give `x`, and a `highz` side contributes nothing (LRM 28.12). Strengths are not observable except through the resolved value: there is no `%v`, no ambiguity ranges, `wand`/`wor` stay value-based, and port-connection drivers are always strong.
- **Interpreter limits.** Unsupported (reported as `ExitStatus::Error` or ignored as stated): charge decay and `trireg` capacitor strengths (a `trireg` simply holds its last value, LRM 28.16 sizes and decay times are not modelled), `%v` strength display. Observed-region assertion evaluation is inline, not deferred.
