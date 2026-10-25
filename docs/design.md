> **SUPERSEDED (2026-10-25)** by [`design-v2.md`](design-v2.md). v1 was a faithful pass-by-pass Verilator port; the user redirected to a Carcilator-native architecture. Kept for history; the v1 code is frozen as the reference port.

# Carcilator — design

Carcilator is a Verilator-style transpile-then-compile SystemVerilog simulator, written in Rust:

- slang, through the sv-lang Rust bindings, is the front end.
- Verilator's elaboration-to-scheduling backend logic is re-implemented pass for pass.
- The output is Rust, compiled by `rustc`/`cargo`, rather than C++.

**The goal is to beat Verilator on every axis:**
- language correctness;
- speed of the front end and of the generated-code build;
- simulation speed, single- and multi-threaded;
- memory;
- features and usability.

The supporting research is in `docs/recon/01..06` (pipeline, AST, runtime, emit/scheduling, tests/benchmarks, CLI/warnings/features). The sv-lang API reference is `/root/lab/sv-lang-bindings-guide/`.

## 1. Decisions

Unless marked as the user's, every decision here is the author's call.

1. **The user's direction:** slang is the front end and is authoritative, the output language is Rust, all of Verilator's logic is ported, and Verilator is beaten everywhere.
2. **Slang-faithful.** slang decides the meaning of every construct:
   - name resolution, parameter values and generate unrolling;
   - types, widths and signedness (including context-determined width propagation);
   - constant values.

   Carcilator never re-derives these. Where Verilator's own width pass would compute something different, slang's answer wins, and the difference is recorded in `docs/divergences.md`.
3. **The pipeline starts after width resolution.** The front end, `carc-front`, builds Carcilator's AST in the form Verilator's AST has after `V3Width`/`V3WidthCommit`: resolved dtypes, explicit extend/extract/cast, and the signed/unsigned/double operator variants (the "D/N/S" forms). The parser and link nodes never appear. The node spec still contains all 496 concrete node kinds, so type-id order, the visitor default chain and hashing stay identical to Verilator's, which makes ports mechanical.

   **Residual logic carried in `carc-front`:**
   - **Access marking** (`V3LinkLValue`).
   - **Loop and jump lowering** (`V3LinkJump`).
   - **Increment and decrement lowering** (`V3LinkInc`).
   - **`widthMin`.** This is Verilator's self-determined width, needed by V3Const, V3Clean and the WIDTH warnings. slang does not expose the self-determined type. It retypes interior nodes in place and wraps context-extended leaves in `Conversion(Propagated)`. So `widthMin` is recomputed bottom-up by the LRM 11.6 rules: strip Propagated conversions at the leaves to recover declared widths, then apply the operator width rules upward. This is a pure function over the slang tree, tested against Verilator's `--dump-tree` `w`/`wm` fields.
4. **Every Verilator pass after `V3WidthCommit` is ported faithfully**, in the same order and under the same names, with the same option gating (`-O0..-O3`, `-f*`). The exception is a pass whose output is C++-specific, which is replaced by its Rust-emission equivalent (recon/01 tags each step). A port keeps the algorithm, the invariants and the statistics names, so differential debugging against Verilator's `--dump-tree` stays possible.
5. **IR** (recon/02 §6):
   - an arena of nodes with 32-bit `NodeId`s and typed `Id<K>` handles;
   - intrusive `next`/`back` sibling lists, with `replace_with`/`unlink`/iterator fix-up semantics identical to Verilator's;
   - four op slots per node;
   - per-pass user data in generation-stamped side tables behind a typed `InUse` guard (`user1..4`).

   Node definitions come from `crates/carc-ast/nodes.spec`, bootstrapped from Verilator's headers, through a `build.rs` generator (the astgen equivalent).
6. **Two-state by default, four-state as an option.** Code generation defaults to Verilator-compatible two-state values with `--x-assign`/`--x-initial` semantics. `--four-state` emits LRM-exact four-state values with value and X planes. Both modes use the same IR, and the dtype records four-stateness.

   This is the one place where the default deliberately follows Verilator rather than the LRM. RTLMeter and Verilator's regression suite are defined against two-state behaviour, and two-state is what makes the speed gate meaningful. It is a documented, selectable mode, not a silent divergence, so it does not violate the §6 anti-goal.
7. **The generated model is a Rust crate.** It holds:
   - one `#[repr(C)] Root` state struct;
   - functions grouped into modules (hot/cold split, each module one codegen unit), with no generics other than `trait Model`.

   It links a prebuilt `carcilator-rt`. Wide values are `u128` up to 128 bits, then `[u64; N]` with carry chains. Delays and event waits (`--timing`) are emitted as `async fn` and run on a small custom executor in the runtime, with no tokio.

   **State access under timing.** N suspended processes cannot each hold `&mut Root`. As in Verilator's C++ coroutines, a process future captures a `RootPtr` (`*mut Root`). Its body is emitted as segments that each create a short-lived `&mut Root` between await points; no reference is held across an `.await`. The executor is single-threaded per model, so segments never overlap. Consequences:
   - the noalias optimisation benefit applies to the synchronous evaluation functions (all non-timing logic, the hot path);
   - in process bodies it applies only within a segment.

   recon/04's hand-written state machines remain the fallback if `async` codegen proves slower.
8. **Runtime** (recon/03):
   - `carcilator-rt`: the scheduler loop as a `trait Model` with region hooks, types, operators, formatting, files, random, coverage, tracing (VCD/FST/SAIF), threads (a static-DAG pool mirroring `VlThreadPool`) and timing;
   - `carcilator-dpi` and `carcilator-vpi`: bit-exact C ABIs (`svdpi.h`, `vpi_user.h`);
   - `carcilator-capi`: a C/C++ facade with Verilator-shaped headers (`Vtop.h`, `VerilatedContext`), so hand-written C++ testbenches keep working.

   SystemC comes later, as C++ glue over the C API.
9. **The CLI is a drop-in for `verilator`.** The `carcilator` binary accepts Verilator's options (recon/06 Part 1), `.vlt` control files and metacomments.
   - Diagnostics: slang's diagnostics are relabelled to Verilator codes and rendered in Verilator's format (`DiagRouter`). Verilator warnings with no slang equivalent are implemented in Carcilator (~70 codes).
   - C++ flags map to Rust equivalents: `-CFLAGS` → `--rustflags`, `--build` → `cargo build`, `-j`.
10. **Include resolution follows Verilator:** relative to the current directory unless `--relative-includes` is given.
11. **License:** LGPL-3.0-only OR Artistic-2.0, matching Verilator, because the passes are a derivative port.
12. **Bindings:** sv-lang is used from the local fork (`/root/lab/slang/rust`) as a path dependency, not from crates.io, whose copy of slang is 40 commits stale. The fork is read-only for this project unless the user lifts that rule.

    Missing accessors whose C functions already exist go in a `carc-svlang-ext` crate over `sv-lang-sys`:
    - trivia text;
    - `slang_symbol_location`;
    - `slang_constant_flat_int`;
    - typed accessors for children reached by position.

    The ones that need new C or C++ capi code are listed in `docs/binding-requests.md` and wait for permission:
    - dataflow `getReturnStates`;
    - the `DriverInfo` bit range.

## 2. Workspace

| Crate | Role |
|---|---|
| `carc-number` | V3Number: 4-state arbitrary-width constants, all operators, bit-exact with Verilator |
| `carc-ast` | IR (generated from `nodes.spec`), dtype table, visitor/mutator traits, clone, hashing (V3Hasher), V3Broken checks, `--dump-tree` text format |
| `carc-util` | V3Graph and its algorithms, V3DupFinder, V3SymTable, V3Stats, FileLine, V3Error, options, thread pool for the compiler |
| `carc-front` | sv-lang → AST builder; residual Width/LinkLValue/LinkJump/LinkInc logic; DiagRouter; `.vlt` and metacomment parsing |
| `carc-passes` | One module per ported V3 pass (`v3_const.rs`, `v3_gate.rs`, …), named after the C++ file |
| `carc-dfg` | The V3Dfg family |
| `carc-sched` | V3Sched*, V3Order*, V3ExecGraph |
| `carc-emit` | EmitRust: generated crate layout, functions, constant pool, symbol table, trace, the Cargo manifest |
| `carcilator-rt` | Runtime (§1.8) |
| `carcilator-dpi`, `carcilator-vpi`, `carcilator-capi` | C ABIs and the C++ facade |
| `carcilator` | CLI binary, plus `carcilator_coverage`, `carcilator_gantt` and `carcilator_profcfunc` |
| `xtask` | spec bootstrap, test_regress runner, RTLMeter harness, perf gate |

## 3. Pipeline

```
sv-lang Driver (options -I/-D/-f/--top/-G…)
 → Compilation.compile() → frozen Design
 → carc-front: build post-Width AST + diagnostics (DiagRouter) + control files
 → ported passes in Verilator order: LinkLValue … Inst/Inline/Param-residue … Const/Gate/Life/Dfg …
   Scope/Active/Sched/Order … Task/Unroll/Expand/Subst … Combine/Reloop/Split … Descope (REPLACE)
 → carc-emit: generated crate in --Mdir
 → cargo build (when --build/--binary/--exe)
```

The exact step list, gating and classification for each step are in recon/01 §2. That table is the porting checklist.

## 4. Correctness gates

1. **Unit:** each ported pass has golden tree tests. The same input is run through Verilator `--dump-tree` and through Carcilator, and the dumps are compared on a node-kind/structure basis wherever slang-faithful types allow.
2. **Verilator's own regression suite** (`test_regress`, 4612 tests), run through a ~3-line driver patch that points at `carcilator`:
   - Tier S (exit status) and Tier T (severity/code/file/line) gate.
   - Tier E (byte-exact text) gates only for Carcilator-owned diagnostics.
   - Tests that inspect Verilator internals run their simulation part, with internal assertions skipped (`CARC_SKIP_INTERNALS`).
   - Per-test status is tracked in `docs/regress-status.tsv` and must never regress.
3. **Differential:** every executing test is also run on Verilator (the reference build), and the outputs must match except for entries in `divergences.md`.
4. **Conformance:** sv-tests, plus vj's LRM probe corpus.

## 5. Performance gates ("beat everything")

- **RTLMeter, unmodified**, with `carcilator` presented as `verilator` on PATH. For every case and every metric (verilate CPU/memory, build CPU/elapsed/code size, execute speed/memory) Carcilator must be ≤ Verilator, judged per case rather than by geomean. Clock counts and checksums must be identical. Both tools get the same machine, pinned cores and ≥5 repeats.
- **Compiler gates:**
  - `rustc` time on generated code is the top risk. Mitigations: function-size caps, codegen-unit grouping, hot/cold opt levels, a prebuilt runtime, deterministic output for sccache/incremental, mold, and Cranelift for debug builds.
  - Verilator's own runtime is recompiled per project; Carcilator's is not.
- **Levers:** `&mut Root` noalias, LTO across the runtime, PGO including mtask costs, `target-cpu=native`, and better wide arithmetic.

## 6. Non-goals and anti-goals

- **Not a goal:** byte-identical Verilator error text for errors slang reports. slang's diagnostics are better, so they keep slang's wording under Verilator codes and locations.
- **Anti-goal:** any silent semantic divergence from slang/LRM in order to match Verilator.
- **Anti-goal:** a pass "port" that only passes tests without the algorithm. Each ported pass cites the C++ file and lines it mirrors.
- **Anti-goal:** coverage claims without a gate that can fail (see recon/05 tiers and the per-test TSV).

## 7. Milestones

| M | Content | Exit gate |
|---|---|---|
| M0 | Workspace, `carc-number`, `carc-ast` (spec + generator), dump format, CLI skeleton, runtime skeleton | Unit tests; spec covers all 496 kinds |
| M1 | Vertical slice: front end for modules, nets/vars, assign, always_comb/ff, if/case, operators ≤64 bits; minimal Scope/Active/Sched/Order; EmitRust; `--binary` | Counter/ALU designs run and match Verilator; first test_regress run recorded |
| M2 | Full expression and statement set, wide values, functions/tasks, generate, arrays/structs, `$display` family, files, `$readmem` | ≥60% of semantic tests pass |
| M3 | Faithful optimisation passes: Const/Gate/Life/Dead/Inline/Table/Split/Combine/Reloop/Expand/Subst/Premit/Dfg | Beat Verilator single-thread on a first set of RTLMeter cases |
| M4 | Timing (`async`), fork/join, events, classes, queues/assoc arrays, strings | Timing and class tests pass |
| M5 | Multithreading (mtasks, exec graph), hierarchical/incremental builds | Beat `--threads 4` |
| M6 | Tracing VCD/FST/SAIF, coverage, assertions, randomize/constraints (SMT-LIB), covergroups | Corresponding test families pass |
| M7 | DPI/VPI ABIs, the C++ facade (`Vtop.h`), SystemC glue, coverage/gantt/profcfunc tools | Own-C++ tests pass |
| M8 | Four-state mode, all lint warnings, RTLMeter beaten on every case and metric | All gates green |

## 8. Work organisation

- **Integration:** the author integrates on `main` in `/root/carcilator`.
- **Lanes:** each lane is one Sonnet agent per pass or feature, in its own worktree under `/root/carcilator/.claude/worktrees/`. The agent ports the whole unit, commits after each piece, and hands back the test evidence.
- **Hygiene:**
  - target directories live on `/mnt/bulk/carc-target-*` and are deleted at merge;
  - temporary directories go under `$TMPDIR` with a sweeper;
  - worktrees and branches are pruned after merge.
- **Reference Verilator:** built out of tree on `/mnt/bulk` from a copy of `/root/verilator-og-reference`, which is never modified. It provides `--dump-tree` diffs and the benchmark baseline. The installed 5.032 serves as a second baseline.
