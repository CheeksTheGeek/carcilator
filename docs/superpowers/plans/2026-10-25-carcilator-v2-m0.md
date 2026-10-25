# Carcilator v2 M0 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The first designs go from SystemVerilog source through slang, then CIR, to the CIR interpreter
and to generated Rust, and both match the reference Verilator's output. This proves the v2 architecture
end to end.

**Architecture:** `docs/design-v2.md` and `docs/cir-spec.md`:
1. slang `Design` → `carc-elab` → CIR (`carc-ir`).
2. The interpreter `carc-interp` is the reference semantics.
3. `carc-codegen-rust` emits a crate that links `carcilator-rt`. It must equal the interpreter.

**Tech Stack:**
- Rust 1.97.1;
- sv-lang git rev 0252eefe1;
- rayon for per-Definition parallelism;
- reference Verilator 5.053 at `/mnt/bulk/carc-ref/install/bin/verilator`.

**Spec:** `docs/design-v2.md`, `docs/cir-spec.md`, `docs/lane-rules.md`.

## Global Constraints
- **Licence:** `LGPL-3.0-only OR Artistic-2.0` in every crate.
- **Commits:** `git -c user.name="Chaitanya Sharma" -c user.email="39400946+CheeksTheGeek@users.noreply.github.com" commit`. No AI
  attribution, never push.
- **Build output:** `CARGO_TARGET_DIR=/mnt/bulk/carc-target/<lane>` must always be exported, because
  `.cargo/config.toml` has no default.
- **Read-only:** `/root/verilator-og-reference`, `/root/lab/slang`, `/root/sv-sim` and `~/.cargo/registry`.
- **Semantics:** slang is authoritative for types, widths, signedness and constants. Where Verilator
  and the LRM disagree, follow the LRM and record it in `docs/divergences.md`.
- **Frozen crates:** the v1 crates (`carc-ast`, `carc-passes`, `carc-sched`, `carc-emit`, and
  carc-front's `build` module) are frozen. v2 crates must not depend on them.
- **Reusable crates:**
  - `carc-util`, `carc-options`, `carc-number`, `carcilator-rt`, `carcilator-trace`;
  - `carc_front::compile` and `DiagRouter`.

## Review Focus
1. **Same Definition, several instances with different parameters.** Two Definitions must result, with
   no shared state. Pinned in Task 3.
2. **Blocking and non-blocking writes to the same variable from two processes in one time step.** The
   interpreter must match LRM region order and Verilator's output. Pinned in Task 2.
3. **X/Z in four-state designs.** `if (x)` takes the else branch; arithmetic on X gives X. The values
   `$display` prints must match the reference. Pinned in Task 2.
4. **Widths of 64, 65 and 128 bits.** Signed arithmetic, shifts, compares and concatenations in both
   the interpreter and generated Rust. Pinned in Tasks 2 and 5.
5. **An unsupported construct.** It must give `%Error-UNSUPPORTED` with file:line from slang, never a
   panic or silent wrong output. Pinned in Task 3.

---

### Task 1 (V2-1): Spike S1, rustc build time at scale (running as lane s1-spike)

Deliverable: `docs/spikes/s1-build-time.md`, containing:
- tables comparing the reference Verilator with g++ against synthetic Rust under LLVM and Cranelift, for
  each crate layout, clean and incremental;
- the run-time comparison;
- a recommendation that fixes the crate-layout and backend defaults used by Task 5.

### Task 2 (V2-2): `carc-ir` + `carc-interp`, the IR and its executable semantics

**Files:**
- `crates/carc-ir/src/{lib.rs,types.rs,body.rs,place.rs,ops.rs,design.rs,print.rs,verify.rs,builder.rs}`
- `crates/carc-interp/src/{lib.rs,value.rs,eval.rs,sched.rs,sys.rs}`
- Tests:
  - `crates/carc-ir/tests/{print.rs,verify.rs}`
  - `crates/carc-interp/tests/{ops.rs,regions.rs,golden.rs}`

**Interfaces:**
- **Produces, `carc-ir`:**
  - every type in `docs/cir-spec.md` §2–4, with `IndexVec`-style typed ids;
  - `Builder` for constructing bodies;
  - `print(&Design) -> String`, a stable textual form used for golden tests;
  - `verify(&Design) -> Result<(), Vec<String>>`, which checks SSA dominance, types and places.
- **Produces, `carc-interp`:**
  - `Interp::new(&Design, &RtOptions) -> Interp`;
  - `run(&mut self) -> ExitStatus`;
  - output goes through `carcilator_rt::fmt` and `carcilator_rt::Context`, so the text is exactly what
    generated code prints.
- **Values:** a `BitVec` with value and unknown planes over `u64` limbs. It must agree with `carc-number`
  on every operation: the golden test reuses the 7,334-row `crates/carc-number/tests/golden/v3number.tsv`.

- [ ] **Step 1: Write failing tests.**
  - `print_roundtrip_counter`: a hand-built counter Design prints a fixed text.
  - `verify_rejects_use_before_def`.
  - `bitvec_matches_v3number_golden`: every row of the V3Number golden table, through the interpreter's
    op implementations.
  - `regions_blocking_vs_nba`: Review Focus #2, with the expected output taken from the reference
    Verilator on the same SV.
  - `four_state_if_x_takes_else`: Review Focus #3.
- [ ] **Step 2:** Run the tests. Expected: FAIL.
- [ ] **Step 3:** Implement `carc-ir`, then `carc-interp`: a stratified event queue with active,
  inactive, NBA, observed, reactive and postponed regions; delays; events; and `$finish`.
- [ ] **Step 4:** Run the tests. Expected: PASS.
- [ ] **Step 5:** Commit.

### Task 3 (V2-3): `carc-elab`, slang to CIR

**Files:**
- `crates/carc-elab/src/{lib.rs,defs.rs,types.rs,expr.rs,stmt.rs,timing.rs,sys.rs,loc.rs}`
- Tests: `crates/carc-elab/tests/elab.rs`
- Fixtures: `crates/carc-elab/tests/fixtures/*.sv`, plus their `.cir` goldens.

**Interfaces:**
- Consumes `carc_front::compile` (Design plus Diag) and `carc-ir`.
- Produces `elaborate(design: &sv_lang::Design, diag: &mut Diag) -> carc_ir::Design`.
  - It runs in parallel per unique instance body, with rayon over the frozen, `Sync` Design.
  - Each `SrcLoc` is taken from slang source ranges.

- [ ] **Step 1: Write failing tests.** A golden `.cir` print for each of the 8 designs in
  `crates/carc-emit/tests/designs/` (counter, alu, wide_shift, hier, arrays_nba, pipeline3, fsm,
  display_all), plus:
  - `param_instances_two_defs`: Review Focus #1;
  - `functions_and_loops`;
  - `delays_and_events`;
  - `unsupported_has_location`: Review Focus #5.
- [ ] **Step 2:** Run. Expected: FAIL.
- [ ] **Step 3:** Implement, following the mapping table in `cir-spec.md` §7.
- [ ] **Step 4:** Run. Expected: PASS.
- [ ] **Step 5:** Commit.

### Task 4 (V2-4): The `carcilator` v2 driver and the differential harness

**Files:**
- Modify `crates/carcilator/src/main.rs` so that v2 is the default pipeline. `--reference-port`
  selects v1, which lane w1 wires.
- Create `xtask/src/v2diff.rs`.

**Interfaces:**
- **Produces:**
  - `carcilator --interp [opts] files` elaborates and runs in the interpreter. It is a debug and oracle
    mode.
  - `carcilator --binary` (Task 5).
  - `cargo xtask v2-diff <file.sv> [--mode interp|rust|both]` runs the reference Verilator and
    Carcilator on the same source and compares stdout and exit status.

- [ ] **Step 1:** Write the failing test `v2diff_eight_designs_interp`: all 8 designs, in interp mode,
  match Verilator.
- [ ] **Step 2:** Run. Expected: FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** Run. Expected: PASS.
- [ ] **Step 5:** Run `cargo xtask regress` with the v2 interpreter as the simulator (add `--simulator
  carcilator-interp`). Record `docs/regress-status-v2.tsv` and the counts.
- [ ] **Step 6:** Commit.

### Task 5 (V2-5): `carc-codegen-rust`, CIR to a Rust crate

**Files:**
- `crates/carc-codegen-rust/src/{lib.rs,layout.rs,body.rs,ops.rs,sched.rs,crate_gen.rs}`
- Tests: `crates/carc-codegen-rust/tests/codegen.rs`

**Interfaces:**
- **Consumes:** `carc-ir`, the `carcilator-rt` `Model` trait, and the Task 1 recommendation (crate
  layout, codegen units, backend defaults).
- **Produces:** `generate(&carc_ir::Design, &GenOptions, out_dir) -> io::Result<()>`. Requirements:
  - one module or crate per Definition, per Task 1;
  - instance state structs with `u8..u128` / `[u64; N]` fields;
  - straight-line SSA as Rust locals;
  - the M0 schedule is dynamic: a generated event loop equivalent to the interpreter. Static scheduling
    is M1.

- [ ] **Step 1:** Write the failing test `rust_equals_interp_eight_designs`: `v2-diff --mode both` on
  all 8 designs.
- [ ] **Step 2:** Run. Expected: FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** Run. Expected: PASS. Report build times and run times against the reference Verilator
  for each design.
- [ ] **Step 5:** Commit.

## Execution notes
- **Order:** Task 1 is running. Task 2 is the foundation; Tasks 3 and 5 build on Task 2's types. Task 3
  can start once the `carc-ir` types compile, before the interpreter is finished.
- **M1 (next plan):**
  - analyses and the static scheduler (`opt ≡ interp`);
  - optimisation passes;
  - the full `test_regress` push;
  - RTLMeter benchmarking.
