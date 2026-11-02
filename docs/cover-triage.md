# Functional coverage triage (lane v4-cover2)

Filter `t_(covergroup|vlcov|typename_class|cover_)` (217 tests). Baseline (main ec9f3e8): 46 pass in
the interpreter and the same 46 native-only. After this lane: see "Results". Numbers come from
`xtask regress --simulator carcilator-interp` and `--simulator carcilator` with
`CARCILATOR_CODEGEN=native-only`.

## Results

Filter `t_(covergroup|vlcov|typename_class|cover_)` plus `t_(class|assert_cover)`, no pass->fail
against `docs/regress-status-v2.tsv` / `docs/regress-status-native.tsv`:

| | before | after |
|---|---|---|
| interpreter, covergroup filter (219 tests) | 47 | 75 |
| native-only, covergroup filter (219 tests) | 47 | 75 (same set, pure native, no hybrid) |
| interpreter, `t_(covergroup|vlcov|typename_class|cover_|class|assert_cover)` | 203 | 231 |
| native-only, same | 203 | 226 (the 5 `t_class_*` differences are generator rejections already in the baseline) |

## Triage of the failures at the start (first error line of driver.log / vlt_compile.log / vlt_sim.log)

| Cause | Tests | Fix location | Status |
|---|---|---|---|
| `--coverage-fsm` (FSM extraction from always blocks, `fsm_state`/`fsm_arc` records) | 29 (`t_cover_fsm_*`, `t_vlcov_fsm_report`) | new pass over the design; `verilator_coverage` itself is the reference binary | out of this lane's scope (not covergroups); not started |
| line / toggle / branch / expr coverage (`--coverage-line` ...; `coverage_all` in `pipeline.rs` is a no-op) | 18 (`t_cover_toggle*`, `t_cover_per_instance_*`, `t_cover_expr*`, `t_cover_main`, ...) | needs a real instrumentation pass | not started (not functional coverage) |
| `$c` inline C | 16 (11 cover tests) | out of scope per brief | not done |
| C++ harness (`--exe` + .cpp, cmake, `-cc`) | 10 | out of scope per brief | not done |
| SVA cover sequences / traces | 7 | lane v4-sva3 | not touched |
| Covergroup bins that depend on sampling, naming, options (the bulk) | ~110 | `carc-elab/src/covergroup.rs`, `carcilator-rt/src/cov.rs` | see below |
| Expected-diagnostic tests (`*_bad`, `*_unsup`) | 26 | `carc-front` lints with Verilator's exact text | mostly not done |
| `--protect-ids` name hashing in coverage.dat | 4 | runtime | not done |

## Covergroup causes, in the order fixed (gain = tests that went red to green in interp and native)

1. Clocked covergroups (`covergroup cg @(posedge clk)`): the module instance gets an owner token
   (`op::OWNER`), `new` passes it to the runtime, and one `always @(event)` process per
   covergroup type walks that instance's handles (`op::NEXT`) and samples. A thread forked by
   `new` is rejected by the native generator ("variable initialiser that suspends"), so this
   mirrors Verilator's `always` block of the owner. Class-embedded clocked groups
   (`t_covergroup_embedded_timing`, `t_covergroup_ctor_event`) are NOT sampled: a class
   constructor cannot suspend natively. +2 (`clocked_sample`, `auto_sample_timing`).
2. Type names as `$typename` prints them (`V3AstNodes.cpp` `dtypeName*`): module parameter
   values (`byte_parameter#(8'h2).cg`), class scope and parameters (`cov_pkg::CovBase#(32,64)::cg`,
   `t.Cls::cg_emb`), escaped identifiers (`\gen_esc.cg `), generate iterations (`t.gen[1].cg`),
   `$unit::`/package scopes, string/real/enum/X parameter values. `$typename` of a class or
   covergroup type uses the same function (`names_class_type` stops slang's constant folding).
   The body's parent instance is `instance_body_parent_instance()` (the body's `parent()` is
   the compilation unit). +6 (`scope`, `scope_hier`, `param_class`, `weight`, `embedded_method`
   x2).
3. `iff` guards on bins, crosses and cross bins; a coverpoint's `iff` now short-circuits the
   coverpoint expression (`t_covergroup_iff` counts calls). slang cannot bind `this.member` inside
   a covergroup, so that one spelling is read from the source. Unnamed crosses are named
   `__cross<N>` with Verilator's parser counter (8 + earlier anonymous struct/union/enum and
   unnamed crosses). +1 (`iff`), part of `cross_bins*`.
4. Wildcard array bins: one bin per matched value named by the value (`b[12]`), patterns kept at
   their own width and signing (a pattern wider than the coverpoint matches the sample extended
   by the pattern's signing; a narrower one must hold the value without loss), `--coverage-max-bins`
   (arrays over the limit are dropped; ignore/illegal ones collapse to one bin). +2 (`wildcard_bins`,
   `cross` partly).
5. Illegal-bin hits are reported as Verilator's failed assertion
   (`[t] %Error: file:line: Assertion failed in top.t.cg.sample: Illegal bin ...` + `$stop` at the
   bin's line). Nothing reported them before. +3 (`wildcard_max_bins_illegal*`, `with_illegal_bad`).
6. Cross bins: ignore/illegal cross bins remove their tuples from normal bins whatever the order;
   `bins x = <the cross itself>` selects everything; cross-bin `iff`; names of escaped crosses
   (`cross__02eref`). +5 (`cross`, `cross_bins`, `cross_bins_off`, `cross_no_coverage`, `binsof`).
7. Bins: valueless array `bins b[4];` only when no value set was written (a dropped 4-state value is
   not "no set"), `'1` takes the coverpoint's width and signing, enum auto bins through the implicit
   conversion, real coverpoints (`f64` bits ordered as numbers) and real bounds on integral
   coverpoints (the integers they contain), unsigned values that fill a signed coverpoint's width
   read as negative, wildcard bins dead by pattern exclusion, `auto_bin_max = 0`. +6
   (`bins_fill`, `enum_autobins`, `array_bins`, `auto_exclusions*` (3 tests, one is
   `excl_protect_ids`-adjacent and still red), ...).
8. `--coverage-merge-instances` and merged type coverage (`type_option.weight` of items, merged hits,
   `option.get_inst_coverage`), `--coverage-user`, the `coverpoint` keyword column of auto bins,
   `$` parameters that bound ranges. +3.

## Not done, with the reason

* `with (item ...)` bin filters (`t_covergroup_with*`, `cross_with*`, `wildcard_max_bins`'s
  `with_ign`): needs the filter evaluated per candidate value at construction with design state
  (functions, parameters named `item`); about 6 tests, each also needs Verilator's limit diagnostics.
* `t_covergroup_option*`: slang gives `<error>` to `cg.option.per_instance` (not in its option set).
* `t_covergroup_negative_ranges`, `param_bins`: Verilator elides the NBA of a variable that is only
  read by a covergroup, so `sample()` sees the new value; the LRM (and `t_covergroup_sample_order`)
  say the old one. Carcilator follows the LRM (divergence, not changed).
* Class-embedded clocked groups, `@(inner_cg)` events, virtual-interface formals
  (`t_covergroup_args`), `t_covergroup_embedded` (`CopyClass`).
* `t_covergroup_limits*` (decision-graph limit warnings are Verilator-internal), `sized_run_bad`
  (run-time `%Error` for non-positive bin counts), `t_vlcov_covergroup_report` (per-instance dat
  records for non-constant weights).
* `--protect-ids` obfuscation, FSM/line/toggle/expr coverage, diagnostics (`*_bad`).

# Code coverage triage (lane v4-codecov)

Filter `t_(cover_|coverage|vlcov)` without `covergroup` (about 95 tests), interpreter, main 5fb6655, first error of
`driver.log`/`vlt_sim.log`. `--coverage`, `--coverage-line/-branch/-toggle/-expr/-fsm` were accepted and wrote no
`coverage.dat` (only covergroups did).

| Cause | Tests | Needs |
|---|---|---|
| FSM, annotate only (`verilator_coverage --annotate` of an absent dat) | `t_cover_fsm_{basic,beginif,case_next_ok_multi,empty_reset,expand_auto,expand_auto_expand,expand_full,expand_pragma,multi_inst,negative_extract,noreset,policy_accept_multi,reset,sel,sel_assign,wide_sparse,two_proc_multi}`, `t_vlcov_fsm_report` (18) | FSM extraction, `fsm_*` keys in the dat; annotation is the reference `verilator_coverage` |
| FSM, dat compared with a golden | `t_cover_fsm_{plain_always_ignore_multi,plain_always_zerohit_multi,transition_shapes_multi,transition_shapes_no_inline}` (4) | same, plus point order/naming |
| FSM diagnostics (verilator must fail / warn text) | `*_bad`, `*_warn*`, `*_unsup` (8) | FSM detector warnings; some need `--exe` C++ harness |
| `--dump-tree` expected | `t_cover_fsm_nonenum_literal`, `t_cover_otherdecl_dump` (2) | Verilator tree dump, out of scope |
| line / branch points | `t_cover_main`, `t_cover_line_wide_ternary`, `t_cover_fsm_flag_off` (3) | `V3Coverage` line/branch points + dat writer |
| per-instance | `t_cover_per_instance_{inline,noinline,user}` (3) | line/branch/toggle/user points, `P` key per instance hierarchy |
| toggle | `t_cover_toggle`, `_underscore`, `_width` (3) | toggle points; the interpreter also fails on a union field (`field of Union`) |
| `--coverage-user` hierarchy | `t_cover_sva_notflat` (1) | `cover` directive point naming |
| `$c` inline C | `t_cover_branch_only`, `_line_only`, `_line_cc`, `_line_cc_vlt`, `_line_trace` (5) | out of scope |
| `find_first` array method / `$dist_erlang` | `t_cover_expr`, `_expr_max`, `_expr_trace`, `_line_expr_cc`, `_sys_line_expr` (5) | expression coverage after those system calls exist |
| C++ harness (`--exe`) | `t_cover_hier_{inline,noinline}`, `t_cover_lib`, `_lib_legacy` (4) | out of scope |
| `--trace-coverage` VCD | `t_cover_trace_always`, `t_cover_sva_trace` (2) | trace of coverage counters |
| SVA cover sequences | `t_cover_sequence*`, `t_coverage_prop_seq` | lane v4-sva3 |

## What this lane built (v4-codecov)

Filter `t_(cover|covergroup|vlcov|typename_class|class|assert_cover)` (468 tests), no pass->fail against
`docs/regress-status-v2.tsv` / `docs/regress-status-native.tsv`:

| | before | after |
|---|---|---|
| interpreter | 232 | 234 (`t_cover_main`, `t_cover_fsm_flag_off`) |
| native (pure native, no hybrid) | 227 | 235 (the same two, `t_cover_toggle_underscore`, `t_cover_toggle_width` (the interpreter cannot run their real-valued union), and four `t_class_*` that earlier lanes fixed) |

Design (`crates/carc-elab/src/codecov.rs`, `crates/carcilator-rt/src/covpts.rs`):

* A walk over the slang AST of each procedure/subroutine (`CovGen::procedure`) makes the same decisions as
  `V3Coverage.cpp` (a handle per block/if leg/case item, `linesCov`, the elsif/half-if/branch rules, `$stop` switching
  a block off, `?:` arms for assignment right-hand sides) and records *sites*; the lowering of `if`, `case`, loops,
  `?:` and the end of a procedure asks for the site and emits `SysFn::Cov(PT_HIT, id)`. With coverage off the table
  does not exist and the CIR is unchanged.
* Toggle points are a hidden shadow variable and an `always_comb`-style process per variable
  (`PT_TOG`: `VL_COV_TOGGLE_CHG` on the old and new value), over the leaves of packed arrays, packed structs and
  enums (`toggleVarRecurse`), with `varIgnoreToggle`'s exclusions (non-`bit`/`logic` types, consts, reals, strings,
  leading underscore unless `--coverage-underscore`, wider than `--coverage-max-width`).
* The points of a definition are declared by `PT_REG` in the initialiser of a hidden variable, so a point that never
  ran is written with a zero count. Counters belong to the definition; `h` is `combineHier` over the instance paths
  (which is why `combine_hier` now follows the reference exactly: it does not back up to a `.`).
* `coverage.dat` keys: `f l n t page o S` (+ `Fv Ff Ft Fg` for FSM) then `h`, sorted by record text, as
  `VerilatedCovImp::write` does.

Not done, with the reason:

* **FSM** (29 tests): needs `V3FsmDetect` (2.5k lines: enum state recognition, reset arc reconstruction, `*_multi`
  policies, `--coverage-fsm-expand`). The dat format side exists (`fsm_*` fields of a record, the `P`/`Fv..Fg` keys);
  there is no detector. `t_cover_fsm_flag_off` passes because the file is now written.
* **`--coverage-per-instance`** (`t_cover_per_instance_*`): counters are per definition. Per-instance counts need the
  instance path at run time (a string argument to `SysFn::Cov`, or an instance ordinal), i.e. an edit of both backends.
* **User coverage points** (`cover property` / `cover` with `--coverage-user`; `t_cover_sva_notflat`,
  `t_cover_per_instance_user`): `page v_user`, the label as comment and `hier` suffix, the label's position.
  `lower_proc`/`assertion.rs` run the pass action but declare no point.
* **Expression coverage** (`--coverage-expr`): not started; its five tests also need `find_first` / `$dist_erlang`.
* **Unpacked arrays and class members** get no toggle points; classes get no line/branch points; `coverage_off`
  pragmas and `.vlt` `coverage_off` are not read; `assert` statements get no `if` branch points.
* **Always-comb activation counts**: the interpreter and native kernels run a comb process once more at time 0 than
  Verilator's static order does (`t_cover_line_wide_ternary`: 11 against 10); the points themselves match the
  reference file exactly. That is a scheduling question (perf3's area), not a coverage one.
* `$c` (5 tests), C++ harness (4), `--trace-coverage` VCD (2), `--dump-tree` (2): out of scope.

### The four FSM tests that still fail (v8-trifsm)

* `t_cover_fsm_nonenum_literal`, `t_fsm_metacmt_dump` grep `obj_dir/*.tree` (`COVEROTHERDECL ... fv= ft=`, `[aFSMSTATE]`,
  `"attrFsmState":true` in `.tree.json`). They check Verilator's internal tree dump, which the slang -> CIR pipeline never
  builds (`--dump-tree` is only honoured by the unfinished reference-port `Pipeline`, which a `--lint-only` run bypasses and
  which has no FSM pass). A file written from the FSM detector's own tables would not be the tree, so these are left failing.
* `t_cover_fsm_empty_reset`, `t_cover_fsm_two_proc_multi` differ only in the counts of `always_comb` lines. Measured with
  the reference: a comb block that reads a variable written by clocked logic (directly or through other comb logic) runs
  once at settle and then once per NBA-region evaluation, i.e. once per posedge of the upstream clock, whether or not an
  input changed (`two_proc_multi`: `finish + 2 = 10` for `state_d = state_q`; `empty_reset`: 9). A block whose outputs
  nobody reads (V3Dead removes the assignments, only the coverage increments stay) runs only at settle: 1. The interpreter
  and the native kernel (dirty-bit steps) run a comb block when an input value changes (4/5/8 for the same lines). Matching
  needs a count-mode scheduler in both engines (unconditional re-run after the clocked unit commits, plus output liveness
  over the instance graph), which changes what every `--coverage-line` test sees; not attempted.
