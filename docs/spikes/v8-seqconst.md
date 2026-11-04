# v8-seqconst: logic that never changes after reset, found statically and taken out of the per-pass work

Branch `lane/v8-seqconst` from integ/v35 (main + v8-layout) with lane/v8-cluster merged. The machine's load average was
25-35 the whole time, so **instructions** (`perf stat`, user) are the reliable number; cycles are ranges over four
interleaved rounds on one core and are good to about +-5 %. Every number below was measured on the models built by the
final binary of this lane (HEAD) unless it says otherwise.

Result in one line: **a sequential constant propagation (`carc-opt::seqconst`) removes 1.4-8.5 % of the live comb steps of
a flattened design, cuts instructions 3.8-5.2 % on EL2, E902, E906 and OpenTitan hello (0.06 % on C906), never lost on
instructions or cycles, and the output stays identical (md5) to the baseline and (OpenTitan) to Verilator's. It is on by
default (`CARC_NO_SEQCONST=1` turns it off).** The brief's hypothesis (the never-woken steps are flops that only hold their
reset value) is mostly false: the pass explains 3 % of EL2's never-woken steps; the rest are state the workload never
writes, which no structural analysis can prove constant (section 4).

## 1. What was built (`crates/carc-opt/src/seqconst.rs`, hook in `carc-codegen-native/src/design.rs`)

A pass over a single-instance design (a plain top module or the hierarchy the planner flattened; the per-Definition
hierarchical plan is not covered) that finds variables holding one value for the whole run after the time-0 settle,
deletes their writes, replaces their reads by constants (which then fold into the readers), and removes the processes
that only wrote them. It runs in `emit_planned`, before the plan, on a clone; if the rewritten design cannot be emitted
the original is. `CARC_NO_SEQCONST=1` switches it off (A/B in one binary), `CARC_SEQCONST_LOG=1` prints the census,
`CARC_SEQCONST_DUMP=<file>` lists the constant variables (`F|K value name`).

### The rule that decides soundness: the assumed value is the initial value, not the reset value

"Assume constant, refute" is only sound if a flop is assumed to hold its *storage initial value* (its initialiser, else 0;
X for a four-state variable when `Design::x_initial`). Seeding at the reset value is wrong: in
`if (!rst) q <= 1; else q <= q;` seeding q at 1 "proves" q is 1 forever, but q starts at 0 and a clock edge before reset
keeps it 0. Seeded at the initial value the reset arm (1 != 0) refutes the candidate at once. That is the brief's "keep
the time before reset release" with no temporal reasoning: a flop whose reset value differs from its initial value is
never folded (`reset-valued but not constant` in the census counts them).

* **F (flop-like, constant from the start)**: assumed `init`; refuted when any write anywhere in the design can store
  something else, evaluated under the current facts. Greatest fixpoint, valid by induction over time (base: the initial
  state; step: every write stores what the variable already holds).
* **K (settled comb value)**: every writer is a straight-line `assign`/`always_comb` whose written value folds to one
  constant `c` under the current facts; the variable holds `c` from the end of the time-0 settle. Least fixpoint (derived,
  never assumed), so K variables on a combinational cycle (Tarjan SCC over the K candidates) are excluded.
* F and K facts may depend on each other through time (a flop enabled by a tied-off wire); that is sound by induction.
* How a body is evaluated: the constant variables are substituted into a *copy*, the real optimiser pipeline runs on it
  (`fold` calls the interpreter's own operator evaluation: four-state semantics are the interpreter's, there is no second
  evaluator), and the values of the writes to candidates are read back. Incremental: a body is evaluated again only when a
  variable it reads changed status; a final full pass re-checks the fixpoint. OpenTitan: 572 k body evals in 39 batches,
  about 2 s.

### Eligible variables and exclusions (each one is a way the rewrite would remove an observable event)

* `Bits`/enum variables written only as whole variables or by constant part selects (the select must write the initial
  bits), by `=`/`<=`; any `Arg::Place`, aggregate, trigger, force/release/procedural-assign use disqualifies.
* Not a top `input`/`inout`/`ref` port, not `public`/`public_rd`/`forceable`/`proc_tri`; nets only with exactly one driver.
* A constant with an x/z bit is never used; a four-state variable under `x_initial` starts at X and so never qualifies.
* K variables watched by an edge or event term are excluded when the settle's change (initial -> c) would fire it
  (`posedge` of a net settling 0 -> 1 fires at time 0; `negedge` does not).
* K variables read by an `always @*` that reads what it writes, calls something, or has local state are excluded: the
  original re-runs such a body at the settle and the rewrite would not (a *stateless* `always @*` computes the same on one
  more run, so it does not exclude its inputs).
* An `always @*` keeps its sensitivity: a body whose every read would fold away is left unsubstituted, because the
  interpreter never runs an `always @*` with an empty event list (`reads_nothing`, LRM 9.4.2.2) while the original ran at
  time 0. (This was found by the census: the first version made 17 units "forced dynamic" on C906 and E906 with the message
  "`always @*` with an empty event list".)
* Not applied to a model with a testbench, C++ main, `--lib-create` glue (`needs_model`), VPI, tracing or `force`.
* A removed net driver turns the net into a plain variable with the constant as its initialiser.

## 2. Measurements

Models built by the HEAD binary, `perf stat` user instructions and cycles, one core, 4 interleaved rounds (min-max),
stdout md5 identical between baseline and pass in every row. "base" = the same branch with `CARC_NO_SEQCONST=1`
(integ/v35 code), Verilator = the `-O3` models of `/mnt/bulk/carc-scratch-ia/prof/vltd`, OpenTitan = RTLMeter's own Vsim.

| design / workload | Verilator instr (cycles) | base instr (cycles) | **seqconst instr (cycles)** | instr change |
|---|---|---|---|---|
| E902 cmark | 16.265 G (9.07-9.68) | 13.107-13.110 G (7.59-7.75) | **12.550-12.556 G (6.47-7.20)** | -4.2 % |
| EL2 dhry (100 it) | 4.300 G (2.06-2.45) | 4.481-4.482 G (2.20-2.48) | **4.248-4.253 G (1.83-2.33)** | -5.1 % |
| C906 memcpy (300 it) | 14.32-14.34 G (8.0-13.8) | 11.285-11.290 G (8.2-11.5) | **11.277-11.285 G (9.3-11.4)** | -0.06 % |
| E906 cmark (2 it) | 42.47 G (26.8-27.5) | 37.777-37.781 G (24.6-25.2) | **35.801-35.810 G (22.7-25.6)** | -5.2 % |
| OpenTitan hello | 78.37 G (61.8-71.3) | 38.172-38.179 G (26.9-29.3) | **36.709-36.716 G (24.2-26.9)** | -3.8 % |

C906's cycles are pure noise on this machine (the baseline alone ranges 8.2-11.5 over eight rounds; medians 10.95 base,
10.8 pass) and its instruction count barely moves although 761 of 36 511 comb steps go (the removed steps do not share
clusters with woken ones, so the executed work stays): neutral, not a win. The OpenTitan model against Verilator: 2.1x
fewer instructions, about 2.4x fewer cycles (medians), stdout identical.

Steps removed (generation census, `schedule has` lines; the dead-logic pass already removes steps nothing observes, so
the live comb steps are what is left after both):

| design | comb steps base -> pass | static units | clocked groups | processes removed | constant variables (F / K) | pass time |
|---|---|---|---|---|---|---|
| E902 | 12 194 -> 11 550 (-5.3 %) | 13 476 -> 12 792 | 95 -> 95 | 1 028 | 1 005 (844 / 161) | 0.5 s |
| EL2 | 14 202 -> 14 009 (-1.4 %) | 17 160 -> 16 941 | 42 -> 41 | 1 036 | 2 238 (2 153 / 85) | 1.2 s |
| C906 | 36 511 -> 35 750 (-2.1 %) | 43 484 -> 42 704 | 813 -> 811 | 1 994 | 2 046 (1 712 / 334) | 1.2 s |
| E906 | 29 405 -> 28 471 (-3.2 %) | 31 870 -> 30 880 | 638 -> 636 | 2 920 | 2 912 (2 298 / 614) | 0.8 s |
| OpenTitan | 149 408 -> 136 729 (-8.5 %) | 188 780 -> 175 993 | 402 -> 402 | 19 640 | 29 349 (26 701 / 2 648) | 2.1 s |

The dynamic units are unchanged in every design (E902 31/18 forced, EL2 3/0, C906 33/20, E906 32/18, OpenTitan 94/82).
The pass alone is 0.5-2 s of generation time (OpenTitan: 572 k body evaluations in 39 batches).

How the gain depends on the cluster layout, measured: the first version (before the `always @*` rule below) folded three
more K variables (`u_dut.u_ast.u_{vcc,vioa,viob}_pok.gen_supp_a`, a tied-to-1 wire read by an `always @*`) and measured
36.72 G on OpenTitan; the conservative second version left those three in and measured 38.14 G (-0.1 %), because the
Keccak round function `f0_67` ran 4.95 G instead of 3.73 G instructions: three comb steps shifted the 32-step cluster
membership and woke a Keccak cluster more often (the same composition effect v8-pass measured for narrowed reads). The
third version (stateless `always @*` readers may read K variables) is back at 36.71 G. A gain of this size on one design
is therefore partly layout luck; the stable part is the work the removed steps no longer do.


## 3. Soundness evidence

* **Comb steps, against a measured wake profile (EL2 dhry)**: `tools/seqconst_check.py` joins the exact per-step counts of a
  `CARC_CLUSTER=1 CARC_PROF_CL` run (made without the pass) with the constants the pass dumped. 159 comb steps write only
  constant variables (86 all-F, 73 with a K); **0 of them changed an output in the run** (14 683 steps, 5 371 of which
  changed an output at least once, so the counter discriminates). A step may still be *run* by a changing input and compute
  the same constant (`bitmanip_packu_result`: 47 785 runs, 0 changes); the pass removes those steps too, because the write
  folds to a constant.
* **F flops** live in clocked units, which the profile does not cover. Their evidence is output identity (md5 of the whole
  stdout) on the five workloads and Verilator's output on OpenTitan, the crate tests, and the regress runs below.
* Mutation check: with the F refutation switched off the crate tests fail (qb/qc/qd become constant and the interpreter
  oracle differs); with the K/`always @*` exclusion off the classification test fails.

## 4. Where the never-woken steps are (the brief's hypothesis, checked)

EL2 dhry: 5 345 of 14 683 comb steps never wake. The pass marks 159 of them (3 %); **5 191 are not structurally
constant.** By instance (written variable's path): `bpred` 1 060 of 4 304 steps, `ifu.mem_ctl` 667, `pmp.region_addr_mask`
512 of 512, `pic_ctrl` 336 + 8 x 45, `dec.tlu` 333, triggers 157 + 152. These are CSR / predictor / controller state the
workload never writes: the flops hold their reset value because dhry never loads them, which is data, not structure (their
next-state function is not constant, it is `en ? d : q` with a run-time `en`). The census of what a "constant after reset"
variant could add: variables that are not constant but whose every write is one constant different from the initial
value or a hold (`q <= q`): E902 9, EL2 4, C906 27, E906 13, OpenTitan 11 (log field `reset-valued but not constant`).

## 5. Tests

* `crates/carc-opt/tests/seqconst.rs` (written after the code, so **not red first**; the mutations in section 3 show they
  fail when the rule is broken): classification (tied-off enable, reset-0 hold register, part-select writes, reset-1 flop
  not constant, toggling / stimulus-written / varying-input / `iff` cases, posedge vs negedge watcher of a settled wire,
  stateless and stateful `always @*` readers), rewrite (writes gone, reads folded, processes removed, K initialisers),
  `interp(rewritten) == interp(original)` under both initial-value policies, public/input ports left alone, and the
  four-state case (X initial: nothing folds; zero initial: folds and the interpreter agrees).
* `static_path::sequential_constants_keep_the_result` (`tests/sv/seqconst.sv`, a hierarchy flattened with
  `CARCILATOR_FORCE_FLATTEN`): native == interpreter with the pass off and on, fewer static units with it on, the reset-1
  register still reaches 1.
* `cargo test --release -p carc-opt` and `-p carc-codegen-native -- --test-threads 1` (pass on by default): 359 passed in the
  native crate, 0 failed; clippy with the brief's exclude list clean.

## 6. Regress

Native-only, the pass on by default, `-j 2`, against `docs/regress-status-native.tsv` / `regress-status-v2.tsv`
(`t_fork_finish` excluded), 0 pass->fail and 0 fail->pass everywhere:

| run | rows | pass | baseline pass on those rows |
|---|---|---|---|
| scheduling filter, native, default | 402 | 283 | 283 |
| scheduling filter, native, `CARCILATOR_FORCE_FLATTEN=1` (every hierarchy flattened, so the pass sees it) | 402 | 283 | 283 |
| scheduling filter, interpreter | 402 | 267 | 267 |
| wider filter (bitsel, case, const, dff, ff, flop, func, gen, inst, math, param, reg, sel, struct, array, mem, cond, pipe, fsm, shift, vector, packed, enum, sign, width, wide, concat, reduc, reset, latch ...), native, `FORCE_FLATTEN=1` | 1 050 | 688 | 688 |

The same native runs with the pass opt-in (`CARC_SEQCONST=1`, earlier commits) gave the same numbers. The interpreter does
not run the pass. Hybrid cannot run in this harness (see v8-pass).

## Not done
* **Hierarchical (per-Definition) designs**: the pass needs one instance. Every design measured here (and OpenTitan) is
  flattened by the planner; a design the per-Definition plan takes (the regress's small hierarchies) is not changed.
* Unpacked arrays, per-bit facts (a variable with one non-constant bit is not constant), indexed writes `q[i]`, a variable
  written through a function's output argument.
* The "constant after the proven point" variant (a flop that holds its initial value until reset and one constant after;
  it needs a run-time "reset seen" flag or a temporal argument). The census says it is tiny here (4-27 variables per design,
section 4), so it is not worth a run-time flag.
* Hybrid regress cannot run in this harness (`Vt_x.mk: No such file`, see v8-pass) and nothing here touches the hybrid
  generator.

## Edits outside my area
None. (`cargo fmt --all` reformats `crates/carc-codegen-native/src/fast.rs:2236`, which is not mine; I did not commit
that drift.) The hook is `seqconst_apply` / `emit_planned` in `design.rs` (v8-layout/gaps2 territory, separate small
commits: the `needs_model` guard).
