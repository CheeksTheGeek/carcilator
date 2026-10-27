# Carcilator design v2: a native design

Supersedes `docs/design.md` (v1, a faithful pass-by-pass port of Verilator). The user's direction on 2026-10-25:

> maybe we should do it best for what a simulator borrowing some methodological ways from verilator but
> instead of blatantly copying, read it but take inspiration and then implement it the way which would be
> best for carcilator's needs, which is slang is the parser, rust is the transpile in transpile and
> compile and it supports all rustc and other backends instead of details meant for gcc

**From Verilator we keep:**
- the method: transpile, then compile, with static scheduling;
- its regression suite and benchmarks, as the bar to beat;
- its knowledge, read for semantics and algorithms.

**What changes:**
- no 496-kind AST mirror;
- no ~100-pass pipeline shaped around a C++ emitter;
- no g++-driven decisions.

Everything below is designed for three facts: slang is the front end, Rust is both the implementation and
the generated language, and the generated code must compile well with every rustc backend.

## 1. Why the v1 port is the wrong shape

Verilator's pipeline exists to turn a Verilog parse tree into C++ that g++ compiles well:

- **slang already does about a third of it.** Parsing, linking, parameters, generate blocks, widths and
  constant evaluation (`V3Link*`, `V3Param`, `V3Width`) are what slang computes, more correctly.
- **About a quarter exists only because the target is C++.** `V3Clean` (masking narrow values),
  `V3Premit` (temporaries), `V3Expand` (splitting into 32-bit words), `V3Cast`, `V3Depth`, `V3CCtors`,
  `V3Descope`, `V3Common`, and raw C++ text nodes in the final tree.
- **The design is built around g++'s cost model.** Everything is flattened into one class; output is
  split by instruction count; `-Os` is the default.
- **One mutable 496-kind tree with global per-node scratch slots makes the compiler serial and
  non-incremental.**

## 2. What we take from where

| Source | Taken |
|---|---|
| Verilator | Static scheduling of combinational logic and triggers; IEEE region semantics and the convergence rules; multithreaded partitioning (mtasks, cost model); `--x-assign`/`--x-initial` options; CLI, warnings and `test_regress`; RTLMeter as the performance bar |
| slang | All semantics: elaboration, types, widths, constant values, drivers, sensitivity (`Analysis`) |
| CIRCT Arcilator | The state + "arc" model: registers and memories are state; everything between them is a pure transfer function. Simple, fast, and parallel-friendly |
| ESSENT | Activity-based conditional evaluation: skip partitions whose inputs did not change. This is the major single-thread win over Verilator on large designs |
| LLHD / MLIR | Typed SSA IR for processes; a dialect-like split between structural, dataflow and behavioural code |
| rustc | Parallel codegen units, incremental compilation, LTO/PGO, and the LLVM, Cranelift and GCC backends |

## 3. Architecture

```
sv-lang (slang) Design  ──frozen, Send+Sync; parallel traversal──▶  carc-elab
   carc-elab: instance tree → CIR (one Definition per unique body + Instances w/ params)
CIR  (Carcilator IR, three layers, all in one arena per Definition)
   Structure: definitions, instances, ports, nets, variables, memories, typed storage
   Dataflow:  pure combinational graph (continuous assigns, always_comb, inlined functions)
   Process:   SSA CFG per behavioural process (initial/always/tasks), suspension points for timing
          │
   carc-analyze: whole-design driver/reader graph, clock domains, sensitivity, comb SCCs
   carc-opt:     const-prop, CSE, DCE, bit-level simplification, width narrowing, memory
                 inference, arc extraction, partitioning (activity groups, thread partitions)
   carc-sched:   static schedule (levelized comb, triggers, NBA commit, settle only where cyclic),
                 dynamic event-driven fallback for what cannot be statically scheduled
          │
   carc-codegen-rust : readable Rust crate ──▶ rustc (LLVM release/PGO, Cranelift dev, GCC)
   carc-codegen-jit  : (later) Cranelift JIT straight from CIR, for zero build time on test iteration
          │
   carcilator-rt (eval loop, async timing executor, fmt, files, rand, DPI/VPI C ABI, threads)
   carcilator-trace (VCD/FST/SAIF)
```

### 3.1 CIR: the one internal representation

- **Per Definition, not per instance.** Each elaborated body type is compiled once.
  - Instances become state structs plus calls into shared code.
  - Verilator flattens everything, and code size grows with the instance count. That is a major cause
    of its long C++ builds.
  - Flattening is an optimisation decision made by carc-opt when it pays off: small or hot instances
    are inlined. It is never forced by the representation.
- **Values:** arbitrary-width bitvectors with an explicit domain, either two-state or four-state, plus
  real, string, and aggregate types (packed and unpacked structs, arrays, queues, associative arrays,
  class handles). Every type comes from slang, never re-derived.
- **Typed ops on bitvectors of any width.** There are no word-splitting nodes; widths become native
  `u8..u128` or `[u64; N]` only at code generation.
- **Storage:**
  - Each instance has a state struct of plain fields.
  - Memories are separate arrays.
  - A layout pass orders fields by access affinity for the cache.
- **Implementation:**
  - Arena plus typed ids, with plain Rust enums for nodes: a few dozen kinds, not 496.
  - Per-pass data lives in pass-local maps.
  - The arena is not shared and mutated globally, so analyses run in parallel across Definitions
    (rayon), and results are cacheable per Definition (incremental).

### 3.2 Semantics

- **slang is authoritative** for elaboration, types, widths, signedness, constants and drivers.
- **Process semantics follow IEEE 1800 regions:** active, inactive, NBA, observed, reactive and postponed.
- **Verilator's static-scheduling approximations are used only where they are provably equivalent;**
  everything else falls back to the dynamic scheduler. Where Verilator diverges from the LRM, Carcilator
  follows the LRM and documents the difference.
- **Four-state:**
  - Two-state is the fast default, matching Verilator's model, with `--x-assign`/`--x-initial`.
  - `--four-state` is LRM-exact: value plus unknown planes.
  - The choice is made per Definition.
- **Timing:**
  - Processes with delays or event waits compile to Rust `async` state machines on a single-threaded
    executor.
  - Purely clocked RTL never pays for the timing machinery.
  - **Aliasing rule, carried over from v1 §1.7:** a suspended process cannot hold `&mut` state across an
    `.await`. A process future captures a state pointer (`StatePtr`, i.e. `*mut State`). Its body is
    emitted as segments that each create a short-lived `&mut` between await points.
  - The executor is single-threaded per model, so segments never overlap. `noalias` benefits apply to
    synchronous evaluation code and within a segment.
  - This rule is checked by Miri on generated timing tests.

### 3.3 Code generation, designed for rustc

**Layout of the generated crate.** Crate granularity is the central build-time decision, and it is
decided by measurement (see §6, spike S1), not assumed:
- sccache and cargo cache whole *crates*. rustc's per-module codegen units only stay separate in
  incremental/debug mode; release merges them to `codegen-units=N`.
- So per-Definition incremental rebuilds need per-Definition (or per-group) *crates*. That costs
  cross-crate inlining unless hot paths are `#[inline]` or LTO is used.
- The candidates measured by S1:
  - (a) one crate with N codegen units;
  - (b) one crate per Definition group plus a top crate;
  - (c) (b) with thin-LTO.
- Verilator recompiles everything it touches; whichever option wins must beat that on RTLMeter-sized
  designs.
- The runtime is a prebuilt rlib. It is never rebuilt per design, unlike Verilator's `libverilated`.

**Generated code:**
- No generics, except that the runtime's `Model` trait is implemented once per design.
- Functions are sized for rustc's optimiser: split at natural partition boundaries, not by
  instruction counts tuned for g++.
- Wide values use `u64` limbs (Verilator uses 32-bit words) and `u128` where available, with carry chains.
- Aliasing: `&mut` to disjoint state, so LLVM gets `noalias` for free.

**Backends and builds:**
- LLVM release builds, with optional LTO and PGO.
- Cranelift (`-Zcodegen-backend`) for fast debug builds.
- `rustc_codegen_gcc`.
- The generated Rust is readable and debuggable: names from the source, `#[track_caller]`-free hot paths.

**Status (2026-10-25): the current `carc-codegen-rust` is an interim hybrid, not this design.** It
embeds the optimised CIR in the binary, links `carc-interp`, compiles only two-state ≤64-bit op
sequences natively and delegates everything else (and all scheduling) to the interpreter. It is
correct by construction but about 2000× slower than Verilator on a 100-Definition design, and it has no
`V<top>` model struct. It exists so `--binary` and the regression run end to end. The target remains:
a standalone generated model (no `carc-interp` dependency, no embedded IR) that executes the static
schedule from `carc-schedule` with native code for every op, four-state and wide included, and
implements `VerilatedModel` (§3.6). New codegen work builds toward that and must not deepen the
dependency on the interpreter.

**Update (lane v2-native): the standalone generator now takes hierarchies, packages, classes
(inheritance, virtual calls, statics), queues, dynamic and associative arrays, with no interpreter
linked.** `crates/carc-codegen-native/src/hier.rs` emits one `World` for all instances on the event
kernel in the interpreter's order; `carcilator-rt/src/native/dynv.rs` is the runtime `Value` layer for
composite storage. `docs/native-gaps.tsv` ranks what it still rejects; `rust_run.rs` keeps the hybrid
fallback for those designs until the table is empty.
Measured with `--native-check` (emission-level acceptance, not a pass count): of the 1997
interp-passing tests, 1428 reach the generator and 1239 are accepted; the 189 rejected are ranked in
`docs/native-gaps.tsv` (fork 55, suspending tasks 33, preponed/observed/reactive regions 22, drive
strengths 11, DPI in a hierarchy 10, place arguments of `$fgets`/`$fscanf`/`$writemem` 9, and a tail).
Event control on array elements is still unsupported natively.

Two build-level facts found while measuring the real pass count. (1) Every generated top crate used
to be called `n_top`, and cargo uplifts the artifact to `<target>/release/n_top`; the regression
harness shares one cargo target dir, so concurrent verilate steps copied each other's binary (a test
printed another test's assertion). The top crate now declares a `[[bin]]` named by a hash of its
workspace path (`GenReport.exe`), in both the native and the hybrid generator. (2) Generated code is
one function per process, so very large designs (XuanTie-E902: 742k lines, VeeR-EL2: 1.48M lines,
t_clang_constructor_limit) pass the generator but rustc needs 25 GB to 150 GB; splitting generated
functions into smaller crates/units is the next step for those.

#### Static hierarchy by inlining (lane v2-static-hier)

The per-Definition static plan (`carc-codegen-native` `stat::plan`) refuses three things in a
hierarchy: aliased ports (`PortBinding::Alias`), a dynamic unit of a child instance (an `initial`,
`final`, `$display`-ing or timed process) and `%m` below the top. When it does, `emit()` now calls
`carc_schedule::flatten::flatten`, which merges every instance into the top Definition and returns
a single-instance design; that design then takes the ordinary static path (the single-instance
walk already allows dynamic units at the top). When the flat design gets no static unit, the
hierarchy goes to the event-kernel hierarchy emitter (`hier.rs`); the flat kernel design is used only
when `hier.rs` rejects the hierarchy and the flat source is small.

* Aliased ports become one flat variable (union-find over (instance, variable); same type, at most
  one initialiser, the topmost instance's variable represents). Top variables keep their `VarId`s.
* Every other instance's variables, processes, functions and bodies are cloned once per instance
  with hierarchical places resolved to flat variables; `Connect` bodies become continuous-assign
  processes. Named-block scope ids are offset per instance.
* `%m` in a hoisted `$display`/`$sformatf`/severity text becomes `%m.<path below the top>`.
* Unsupported (original error kept): program instances, `context` DPI imports, exports outside the
  top, differing time units or value domains, unresolved hierarchical references, aliases of
  different types or with two initialisers.

* Copy-only connections (`child.port = parent.var`, whole variable, equal type, the target has no
  other writer and no initialiser) are folded into one shared variable before allocation
  (`Flat.merged_copies`), as V3Inline relinks pins.
* A flat design that is not static is kept only as the fallback of `hier.rs`, and only when its
  source is small (`FLAT_KERNEL_MAX_SRC`, 4 MiB). A big flat kernel design is one Definition = one crate = serial
  rustc (XuanTie-E902 never finished one), which is worse than `hier.rs`'s grouped crates.
* Related changes that the RTLMeter designs needed:
  * `carc-elab`: a casez/casex `?` wildcard no longer sets `saw_z` (it forced every net four-state).
  * `carc-schedule`: two edges of one clock (`posedge`/`negedge`) cannot race each other.
  * `stat.rs`: a level-sensitive process (`always @(a or b)`) runs on the static path, gated on its
    event terms (first evaluation, then on change). Verilator 5.032 on the fixture prints
    `40 109 39`, equal to the interpreter (`__VactDidInit`/`__Vtrigprevexpr` in the trigger code).

Not done: unpacked arrays (memories) and `string` values in the static path (`nat_width` accepts
two-state packed variables of 1..=128 bits only), and four-state/tri-state designs. Servant,
Example:kind and VeeR therefore run the flat or grouped kernel path.

Verilator: `V3Inline.cpp:16-26, 41-42, 691-738` (`InlineMarkVisitor`, `INLINE_MODS_SMALLER`) and
`InlineRelinkVisitor` (pins become the parent's variables). Departure: Verilator decides per
module with a size heuristic; Carcilator inlines the whole design, and only as a fallback.

### 3.4 Multithreading

- Partitions come from the CIR dataflow and state graph. Verilator-style mtask contraction with a cost
  model is the algorithm to beat.
- Each thread gets disjoint `&mut` slices of state, proven at codegen, plus a static schedule and
  barrier-free handoff where possible.

### 3.5 Compiler performance (the verilate step)

- Parse and elaborate with slang, a frozen `Design`, and parallel traversal.
- CIR construction and optimisation run in parallel per Definition. Results are cached by a content
  hash of (slang syntax tree, parameters, options). `sv-lang-db` can drive incremental re-elaboration.

## 3.6 The model API is Rust (user requirement, 2026-10-25)

The equivalent of Verilator's `Vtop.h` / `verilated.h` / `VerilatedContext` is a **Rust** API, not a C++
facade. The user's direction: "the compatible interface like verilator.cpp or Vtop.h has to be in RUST".

- **The generated crate exports a `V<top>` struct.** Its public port fields have native types
  (`clk: u8`, `data: u64`, `wide: [u64; N]`). Its methods are `new(&Context)`, `eval()`, `eval_step()`,
  `final_()`, `events_pending()`, `next_time_slot()`, `trace(&mut Tracer, depth)` and `model_name()`.
  It works alongside `carcilator_rt::Context`, which provides time, finish, command arguments and
  seed. Names follow Verilator's API so it feels familiar, but they are Rust-idiomatic: `Result`
  errors and `&mut self`.
- **Testbenches are Rust.**
  - `--exe tb.rs` adds a Rust testbench file to the generated crate.
  - `--main` / `--binary` generate a Rust `main`.
  - Public signals (`/*verilator public*/`) are exposed as typed accessors.
- **Verilator's `test_regress`.**
  - When the driver generates a C++ `main`, Carcilator generates the equivalent Rust `main`.
  - Tests that ship their own C++ testbench (`t_*.cpp`, about 357) are ported to Rust testbenches
    under `tests/regress-tb/` and selected by the harness. This is a mechanical translation of each
    file's `main` against the Rust API.
- **The only C ABIs are the ones the IEEE standard defines:** DPI (`svdpi.h`, so existing C DPI code
  links) and VPI (`vpi_user.h`). Both are implemented in Rust behind `extern "C"`.

### 3.7 Fork, tasks that wait, disable (native, hierarchical emitter)

A process or task that has more than one live control point (a `fork`, or a call of a task that
suspends) cannot be a block-resume state machine in the world: the activation needs a stack.
The native generator emits such bodies as Rust `async` machines; plain suspending processes keep the
frame state machine (it is cheaper and already validated).

- **What becomes async** (`carc-codegen-native/src/asyn.rs`): a task or function that suspends
  (`Delay`/`Wait`/`WaitCond`/blocking `Fork`), contains any `Fork`, or calls an async function
  (through any call form, every virtual target); a process whose body contains a `Fork` or calls an
  async function. Everything else is generated exactly as before.
- **Machine shape.** One generated `m<id>(tc, vs, lcr, blk, stop)` per body, returning a boxed
  future. `vs` is a cloneable struct of the SSA values, `lcr: Lc<L<id>>` the shared locals; the body
  is the usual `'run: loop { match blk {..} }`, and `blk == stop` ends the machine (a fork branch ends
  where its `resume` block starts, as in `carc-interp`). A suspension is `kernel call; suspend().await`.
  Calling an async task is `m<callee>(tc, ..).await`, so recursion, output/ref arguments and class
  methods need nothing special. A process is a wrapper future that loops: run the machine, then the
  completion code the plain process would run (`k.end`, re-arm, `k.wake`).
- **Kernel** (`carcilator-rt/src/native/coro.rs`, additive): threads own a future, polled by
  `coro_run` through the normal `ThreadFn` (a no-op waker: every wake-up is a `delay`, `subscribe`,
  `wake` or fork-group wake, exactly the interpreter's). Fork groups, per-thread children, recursive
  `kill`, `disable fork` mirror `sched.rs` `do_fork`/`child_finished`/`kill`. A branch is a new thread
  queued in branch order, never run synchronously; the parent waits for all/first/none.
  `join_any`/`join_none` branches that do not write locals get a deep copy of the locals
  (`sched.rs` `branch_writes_locals`), the others share them.
- **Process handles** (`process::self/status/kill`) are implemented in `coro.rs`: the kernel tracks
  the running thread (`cur`), each thread's handle object (field 0 = thread id, field 1 = version
  bumped by `proc_ended` on end/kill, which notifies the heap cell so `await` re-checks) and a
  killed flag. `disable fork` is implemented. **Not implemented yet**: `disable <block>`/`<task>`
  (needs a cooperative per-thread redirect checked after every await; `sched.rs` `disable_op`
  redirects the frames of other threads, which a Rust future cannot allow), `wait fork`.
- **Event controls** the plain emitter rejected (named events, non-bit variables, array elements and
  class places and array elements) become waiter terms. Cell places use a `Getter` over the cell's
  value; class fields and other heap places watch one kernel "heap cell" that every store to a
  heap location notifies (only emitted when the design has such a term), as `carc-interp`
  `event_terms` does. Package variables and locals are not covered (no kernel cell / aliasing risk
  of `Lc::get`).
- Departure from Verilator: no per-construct awaiter classes (`VlForkSync`, `VlDelayScheduler`,
  `VlTriggerScheduler`); the kernel queues stay the only scheduler, so ordering equals the
  interpreter's by construction.

## 4. What is kept from the current tree

- **Kept as is:**
  - `carc-util` (diagnostics, file lines, graph library);
  - `carc-options` (Verilator-compatible CLI);
  - `carc-front::compile` and `DiagRouter`;
  - `carc-number` (a 4-state constant engine, useful for constant folding and as an oracle);
  - `carcilator-rt` (eval loop, `$display` formatting, Verilator-exact RNG, timing executor);
  - `carcilator-trace` (lane p14);
  - the regression harness (`xtask regress`), `dump-ref`, and the reference Verilator build.
- **Frozen as the "reference port":** (lane w1 makes it reachable as `carcilator --reference-port`,
  while v2 is the default pipeline once it exists)
  - `carc-ast`, `carc-passes`, `carc-sched`, `carc-emit` and the front end's Verilator-AST builder.
  - Lane w1 finishes wiring them end to end, which gives a working baseline and regression numbers to
    beat. They receive no further development.
  - They are deleted once v2 passes more of `test_regress` than they do. Their branches stay archived.

## 5. Gates

- **Reference semantics: the CIR interpreter.** v1 had a per-pass oracle (Verilator's tree dumps); CIR
  has no counterpart in Verilator, so v2 brings its own.
  - `carc-interp` executes unoptimised CIR directly, slowly and obviously correctly, with full IEEE
    region semantics.
  - Every optimisation level and every backend must produce identical output to the interpreter on the
    whole regression corpus (`opt(N) ≡ interp`, `rust(N) ≡ interp`). That makes optimiser bugs local
    instead of end-to-end debugging sessions.
  - The interpreter is also the dynamic-scheduler fallback's model and the starting point for the
    Cranelift JIT.
- **Correctness:**
  - Verilator's `test_regress` (tiers S/T/E);
  - sv-tests;
  - vj's LRM probe corpus;
  - differential testing against Verilator, vj (four-state, LRM-exact) and iverilog.
- **Performance:** RTLMeter, unmodified, per case and per metric:
  - verilate CPU/memory;
  - build CPU/elapsed;
  - execute speed/memory;
  - clocks must be identical.
- **Every gate prints match counts and is tested in both directions** (`gates-that-cannot-fail`).

## 6. Open questions to settle in the plan

- **S1 (first task, before building CIR): compile-time spike.**
  - Generate synthetic Rust of the size and shape of a real large design (OpenTitan/VeeR scale: tens of
    thousands of signals, hundreds of thousands of operations).
  - Measure with LLVM `-O2/-O3`, Cranelift, and the reference Verilator's g++ build of a comparable
    real design, for each crate-granularity option in §3.3. Measure clean and incremental builds.
  - If rustc loses badly at that size, the backend strategy changes (JIT-first, or C-level emission)
    before anything else is built.

- CIR node set and process SSA form: write the spec first, then review it against 20 representative
  `test_regress` designs.
- Dynamic scheduler fallback: when exactly static scheduling is provably equivalent (the
  read-before-write and multi-driver rules). **Settled in `crates/carc-schedule/src/lib.rs`
  (module doc, "The equivalence rule")**: three whole-design preconditions plus per-unit checks
  A-F; anything not proven goes to the `Dynamic` partition. Hierarchical designs are scheduled over
  a whole-design view (`carc_analyze::global`: per-instance storage cells and units, shared
  bodies), not by flattening the IR; the schedule is per `(instance, unit)`. Only `program`
  instances under a parent, package/class/heap storage and unresolved or retyped hierarchical
  references stay dynamic.
- Arc extraction vs ESSENT partitioning: benchmark both on RTLMeter designs before committing.
- JIT backend timing: after the Rust backend beats Verilator, not before.
