# IEEE 1800-2023 compliance map

Lane v8-lrmA: clauses 3-13 (`ch03.tsv` .. `ch13.tsv`, format in the programme rules). The LRM is the oracle, not Verilator.

## Clauses 3-13 (lane v8-lrmA)

### How the map is made

- `tests/lrm/clauses.tsv` lists every subclause of clauses 3-13 (436). `tests/lrm/chNN/*.sv` are self-checking probes: one
  `//@rule <id>` chunk per rule (prints `PASS <id>` / `FAIL <id>`), `//@neg <id>` chunks must be rejected by the front end.
  `tests/lrm/run.py` compiles all chunks of a file into one design, runs it twice (interpreter and native generated code,
  `CARCILATOR_CODEGEN=native-only`) and retries a failing chunk alone. Rule descriptions are in `tests/lrm/desc/*.tsv`,
  the final verdicts in `tests/lrm/verdicts.tsv`, manual overrides (rules a probe cannot decide) in `tests/lrm/overrides.tsv`.
  `python3 tests/lrm/gen_map.py tests/lrm/verdicts.tsv tests/lrm/desc docs/lrm` regenerates `ch03.tsv`..`ch13.tsv`.
- Every probe expectation was checked against the clause text; the first run had many wrong expectations (for example
  `**` is left-associative, `(s >>> 2) === 8'b..` is a logical shift because the unsigned literal makes the expression
  unsigned, and `x = f;` for a non-void function is illegal), so a "fail" below means the LRM clause was re-read and the
  simulator is wrong, not the probe. Probes that turned out not to be LRM rules (`enum_t::member`, class handle as a boolean,
  unknown system task, `const` without initializer) were removed or marked n/a.
- Flags: the probes run with `--four-state`. **The default must become LRM four-state** (user decision pending, default
  unchanged): without the flag the default is two-state (Verilator's model), x and z literals become 0, and many LRM rules
  (11.3.4, 6.3.1, 11.4.5 ...) cannot hold.

## Counts (rules: pass / partial / fail / untested / n/a)

`n/a` includes heading clauses whose rules are the rows of their subclauses, and tool-defined or PLI-only clauses.
The corpus rows (existing sv-tests / Verilator t_* coverage) are not counted here.

| clause | interpreter | native |
|---|---|---|
| 3 Design and units | 50 / 0 / 0 / 0 / 2 | 50 / 0 / 0 / 0 / 2 |
| 4 Scheduling semantics | 45 / 0 / 0 / 3 / 17 | 45 / 0 / 0 / 3 / 17 |
| 5 Lexical conventions | 68 / 0 / 0 / 0 / 5 | 68 / 0 / 0 / 0 / 5 |
| 6 Data types | 213 / 1 / 1 / 0 / 7 | 213 / 1 / 1 / 0 / 7 |
| 7 Aggregate data types | 200 / 0 / 1 / 0 / 0 | 200 / 0 / 1 / 0 / 0 |
| 8 Classes | 84 / 1 / 0 / 0 / 4 | 84 / 1 / 0 / 0 / 4 |
| 9 Processes | 112 / 1 / 0 / 0 / 6 | 112 / 1 / 0 / 0 / 6 |
| 10 Assignments | 65 / 0 / 1 / 0 / 5 | 65 / 0 / 1 / 0 / 5 |
| 11 Operators and expressions | 196 / 0 / 0 / 0 / 6 | 196 / 0 / 0 / 0 / 6 |
| 12 Procedural statements | 74 / 0 / 0 / 0 / 3 | 74 / 0 / 0 / 0 / 3 |
| 13 Tasks and functions | 63 / 0 / 0 / 0 / 1 | 63 / 0 / 0 / 0 / 1 |
| **total** | **1158 / 3 / 5 / 3 / 56** | **1158 / 3 / 5 / 3 / 56** |

Counts above are chapters 3-13 after lanes v10-lrma and v10-lrmb (the table was stale before: see `docs/spikes/v10-lrmb.md`; the
clause 20-40 maps are hand-edited rows, not counted here). Interpreter and native agree on every rule of clauses 3-13 except one: `6.3.1-logic-values` (native only: an undriven `wire c` reads `x` instead of `z` when the design also contains
`ch06/extra.sv`'s `r_6_20_1_parameter_syntax`; passes alone in native and in the interpreter; not reduced further).

Untested: 4.4.2.5/7/8 (observed, re-inactive, re-NBA need programs/SVA), 6.3.2.1/2, 6.6.4.1/2 (charge strength, decay),
6.7.2/3 (nettype initialization), 6.19.5.7, 8.26.1/8/9 (interface class syntax, defaults, rand), 9.2.2.2.2, 9.4.4 (sequences).

## Ranked gaps (by how much real-world SV they hit)

Every probe is under `tests/lrm/`; the snippet is the smallest failing form (verified in both engines unless noted).

1. **Mixed signed/unsigned operands are sign-extended (11.8.2).** The LRM extends an operand with sign only if the
   propagated type is signed. Here a signed operand next to an unsigned one is still sign-extended, so arithmetic,
   comparison and `?:` are wrong whenever widths differ.
   `logic [3:0] u=4'h1; logic signed [3:0] s=4'shF; logic [7:0] r; r = u + s;` gives 8'h00, LRM 8'h10;
   `s == 8'h0F` is false, LRM true; `c ? s : 8'h00` gives 8'hFF, LRM 8'h0F.
   Rules: `11.4.3.1-arith-expr-mixed-sign-unsigned`, `11.4.5-equality-mismatched-size`, `11.4.11-conditional-types`,
   `11.7-signed-expressions-mixed-unsigned-poisons`, `11.7-signed-expressions-ternary`.
2. **No short-circuit evaluation (11.3.5).** `&&`, `||`, `->` and `?:` evaluate the operand that must be skipped, so side
   effects (and run-time errors such as `p != null && p.x`) happen. `int i=0,n=0; if (i>0 && (n++>0)) ;` leaves n=1,
   LRM 0; `r = (i==0) ? 1 : (k++>0);` leaves k=1. Rule `11.3.5-short-circuit-side-effects-and-lazy`.
3. **Default is two-state, not LRM four-state** (see above). Not a rule row; every x/z rule needs `--four-state`.
4. **Stacked unary operators do not parse (11.3.2).** `x = !!i;`, `y = - -i;`, `z = ~ ~i;`, `w = -+i;` all give
   "expected expression"; `-(-i)` works. Rule `11.3.2-unary-stacked`.
5. **`ref` arguments are copy-in/copy-out (13.5.2).** `task automatic t(ref int r); #2 seen = r; endtask`
   with `fork t(v); join_none #1 v = 7;` sees 1, LRM 7; changes made inside a task with a delay appear only at return.
   Rules `13.5.2-ref-sees-changes`, `13.5.2-pass-by-ref`.
6. **Delays on nets and continuous assignments (10.3.3, 11.11).** Rise/fall/min:typ:max pairs are not applied per
   transition (`wire #(1,4) w = u[0];` falls after 1, not 4) and a pulse shorter than the delay is not swallowed
   (`assign #5 w = a;` with a 2-unit pulse still propagates; 10.3.3 steps a-c). Rules `10.3.3-assign-delay*`,
   `11.11-min-typ-max-rise-fall`.
7. **Procedural continuous assignment and force (10.6, 4.9.2).** `assign v = s;` does not follow later changes of `s`,
   does not override later procedural writes to `v`, and `force v = s + 1;` is not re-evaluated.
   Rules `10.6.1-assign-deassign`, `10.6.1-assign-overrides-proc`, `10.6.2-force-expression-reevaluated`, `4.9.2-proc-continuous`.
8. **Tagged unions and pattern matching (7.3.2, 11.9, 12.6.x), 12 rules.** `u = tagged I 4;` is unsupported or
   unparsable; `matches`, `case ... matches`, `&&&` and the conditional-operator form are rejected.
   Rules `7.3.2-*`, `11.9-tagged-union-expr`, `12.6.1-*`, `12.6.2-*`, `12.6.3-pattern-cond-op`.
9. **Aggregates.** `==`/`!=` on unpacked structs and arrays is unsupported (`typedef struct {int a;} s_t; s_t x,y; ... x == y;`,
   rules `6.4-singular-aggregate`, `7.2.2-struct-compare*`, `11.2.2-aggregate-expr`); assignment between fixed, dynamic
   and queue arrays is unsupported (`int d[]; int f[3]; f = d;`, `7.6-array-assign-*`); bit-stream casts to struct or array are
   unsupported (`6.24.3-bitstream-cast*`); unpacked concatenation into a fixed array (`10.10-unpacked-concat`);
   unpacked union field access in the interpreter (`7.3-unpacked-union`).
10. **Classes.** `new c1` shallow copy unsupported (`8.12-copy-*`, "CopyClass expression"); `class D extends B(7);` fails
    CIR verification (`8.17-chaining-args`); every interface-class program gets a null object dereference
    (`8.26-interface-class`, `8.26.2-*`, `8.26.7-*`); `weak_reference` is unsupported (`8.30.2`..`8.30.5`); class handles as
    associative keys all collide (`int a[C]; a[c1]=1; a[c2]=2;` reads back wrong, `7.8.3-assoc-class-index`); a static
    member initializer runs after module-level `C a = new;` constructors (`class C; static int count=0; ... C a = new;`
    gives count 0, probe `8.25-parameterized-static`).
11. **Timing and event controls.** Intra-assignment event control `a <= @(e) b;` and `repeat` forms (`9.4.5-intra-assignment-repeat`,
    `4.9.4-nba-*`); several `iff` in one event list (`9.4.2.3-iff-multi`); `@(a & b)` as an expression event (`9.4.2-event-expression-change`);
    `@(a[i])` does not re-trigger when `i` changes (`11.5.3-longest-static-prefix-nonconst`); `always @*` runs at time zero and
    reacts to variables read inside a called function (`9.4.2.2-implicit-event-star-no-func-body`); events: `= null`, `==`
    and aliasing (`6.17-event-null`, `6.17-event-compare`, `6.17-event-alias`); negative delay is treated as 0, LRM huge unsigned
    (`9.4.1-delay-negative`).
12. **Process control.** `disable blk` of a block outside the current thread, of a fork branch, or of an already finished
    block is unsupported (`9.6.2-disable-*`); `process::suspend/resume` (`9.7-process-suspend-resume`).
13. **Regions and hierarchy.** Program code does not resume in the Reactive region (`4.4.2.6-reactive-program`), a
    program does not end the simulation (`3.4-program-ends-sim`), a clocking-block input samples `x` instead of the preponed
    value (`4.4.2.1-preponed-sample`); `checker` instances (`3.6-checker`); hierarchical references into named blocks or
    static function variables (`3.11-block-names`, `9.3.4-block-names`, `6.21-hier-ref-static`); `tranif1` (`4.9.5-switch-processing`);
    net aliases (`10.11-net-alias*`); user nettypes (`6.6.7-nettype*`); `specparam` (`6.20.5-specparam`); an uninitialised `trireg` is not `x`
    (`6.6.4-trireg-init`).
14. **Numeric details.** `shortreal` does not narrow to 32-bit (`6.12-real`, `6.24.1-cast-real-shortreal`); a delay rounds to the
    global precision instead of the module's own (`5.8-time-round`: `1ns/1ns` module `#1.5ns` gives 1.5 when another module has
    `1ps`); `r++` on a real (`11.3.1-real-ops-unary-incr`, `11.4.2-incr-decr-types`); `0.0 || 0` crashes the interpreter
    (`11.4.7-logical-real-string`); `$timeunit`/`$timeprecision` (`3.14.2.2-timeunit-query`); `"-45".atoi()` returns -45,
    LRM 0 (leading sign and whitespace are not parsed, `6.16.9-atoi-no-sign-ws`); a `static` local declared in a loop body is
    re-initialised each iteration (`6.21-static-init-block-retains`).
15. **Array and queue methods.** Queue slice with x/z bound should be empty (`7.10.1-queue-slice-xz`) and a method call or index on a slice expression
    (`q[2:$].size()`, `q[$:$][0]`: "type '<error>'", `7.10.1-queue-slice`); `min/max with` (`7.12.1-min-max-with*`); `map` (`7.12.5-array-map`); associative array literal with
    `default:` (`7.8.6-assoc-default-literal`); `first(k)` with a narrower `k` is rejected by the front end although 7.9.4
    requires it (`7.8.7-assoc-method-arg-narrow`); slice at a run-time position (`7.4.3-array-slice-dyn-position`);
    `inside` on real values, ranges with variables, and array items (`11.4.13-inside*`); streaming `with` (`11.4.14.4-streaming-with`);
    `case inside` on an array (`12.5.4-case-inside-array-and-queue`, CIR verification failure).
16. **Illegal code accepted (diag rows).** Variable driven by more than one continuous assignment, or by a continuous
    assignment plus a procedural block (`6.5-var-*`); chandle assigned an integer or used in arithmetic (`6.14-*`);
    `'{a: 1}` missing members (`5.10-struct-missing-member`); reversed part-select accepted by `--lint-only`
    (`7.4.6-part-select-reversed`); `ref` argument in a static subroutine (`13.5.2-ref-in-static`); a constant function calling
    a function that reads a variable (`13.4.3-constant-function-calls-nonconst`). Several others are rejected only as
    fatal-by-default warnings (partial rows: `6.19-enum-unsized-literal-width`, `9.2.2.2-always-comb-multi-driver`,
    `11.3.1-real-case-equality`, `11.4.12-concatenation-unsized`, `13.4-function-output-with-void-no-block`).

Probe-quality notes for the next lane: none of the failing rows above is a probe defect after the re-check; the probes that
were defective were fixed (see git history of `tests/lrm`).
## Update of clauses 16 and 17 (lane v8-fchk, on lane v8-fsva)

Chapters 16 and 17 were re-measured with the binary of lane v8-fchk (`--four-state --coverage-user --no-stop-fail`, both
engines identical on every row): chapter 16 144 pass / 5 fail (was 99 / 46), chapter 17 59 pass, 2 partial, 3 fail, 4 untested
(was 6 / 21 fail / 15 untested). New probes: `ch17/c17_checker2.sv` (context inheritance, formal directions, Reactive output
assignment, sampled `always_ff`, free variables, packages/$unit/generate checkers, instance arrays, nesting, 17.9 example 1),
`ch16/c16_defdis.sv` (general `default disable iff`, its scope). The run output is `tests/lrm/lrmB/results/r16.txt`, `r17.txt`;
the maps are rebuilt with `LOGDIRS=<probe work dir> python3 tests/lrm/lrmB/mkmap.py . tests/lrm/lrmB/results
tests/lrm/lrmB/results/heads.json 16 17`. Remaining failures of chapter 17: covergroups declared in a checker (slang resolves the
covergroup variable's type to `<error>` inside the instance body; `sample()` from a sequence match item is also unsupported),
assume-based randomization of free variables (17.7.2). Remaining failures of chapter 16: see `docs/divergences.md`
"Checkers and the remaining SVA gaps". Gap 5 below (checkers) and the `default disable iff` and `$past` parts of gap 3 are fixed.

## Clauses 14-19 (lane v8-lrmB)

Maps: `ch14.tsv` ... `ch19.tsv` (one row per rule, 764 rows) and `vt_ch14.tsv` ... `vt_ch19.tsv` (the Verilator `t_*` family matched to the chapter, with the v63 verdicts). Probes: `tests/lrm/ch<NN>/` (self-checking `.sv` with a golden `.exp`
of the verdict lines the LRM requires; `d*.sv` are designs whose first line is `// EXPECT-ERROR: <rule>` and which
`--lint-only` must reject). A `.sv` file holds several independent designs split by `//// PROBE <name>` lines (text before the
first marker is a shared header), so one unsupported construct only loses its own rules. Run them with
`tests/lrm/lrmB/run.sh <carcilator> <workdir> <file.sv>...` (both engines: `--interp`, and `CARCILATOR_CODEGEN=native-only`;
`LRM_FLAGS` is appended to the command line). The TSVs are rebuilt from the measured run output by `tests/lrm/lrmB/mkmap.py`
(rule rows from the probes, hand-listed unprobed rules in `tests/lrm/lrmB/extra_ch*.tsv`; evidence = probe file + sv-tests
ids of the clause + the Verilator `t_*` family, with verdicts from `/mnt/bulk/carc-scratch-ia`). `tests/lrm/ch16/c16_gen_*.sv`
are generated by `tests/lrm/lrmB/svagen.py`: the expected counts come from a small reference model of 16.7/16.9
(match end points per attempt), cross-checked against an independent brute force on the failing rows.

Measured on main 3e88e17c in the default two-state mode, with `--coverage-user --no-stop-fail` for every SVA/cover probe
(without them the plain build fails the rows of gap 1; those are measured separately in `ch16/c16_defaults.sv`, run with
no extra flags). Chapters 14-16 (hand-written probes) were swept a second time with `--four-state`: one row changes
(`14.16.net-driver-initial-z`, the clocking-output net driver is `z` only in four-state mode) and that run's verdict is
the one recorded; `16.5.1.default-sampled-logic-x` still fails under `--four-state`. Interpreter and native-only gave the
same verdict on every row. No row is `partial`: a row is one observable rule.
To rebuild the maps from the committed run output: `python3 tests/lrm/lrmB/mkmap.py . tests/lrm/lrmB/results
tests/lrm/lrmB/results/heads.json 14 15 16 17 18 19` (the `results/` directory holds `r<NN>.txt` run output, the
build-error text per probe and the first compiler error of each `d*` design).

| clause | topic | rules | pass / partial / fail / untested / n-a (interp = native) |
|---|---|---|---|
| 14 | Clocking blocks | 113 | 105 / 0 / 1 / 5 / 2 |
| 15 | Interprocess synchronization (semaphore, mailbox, event) | 121 | 115 / 0 / 0 / 3 / 3 |
| 16 | Assertions | 235 | 214 / 15 / 0 / 3 / 3 |
| 17 | Checkers | 72 | 68 / 2 / 0 / 0 / 2 |
| 18 | Constrained random | 275 | 267 / 3 / 0 / 3 / 2 |
| 19 | Functional coverage | 201 | 195 / 2 / 0 / 2 / 2 |
| **all** | | **861** | **727 / 17 / 31 / 72 / 14** |

Rows 16 and 17 are recounted from `ch16.tsv` / `ch17.tsv` by lane v10-sva (they were stale: the maps had been hand-updated by lanes v9-lrm16* and v10-sva; see `docs/spikes/v10-sva.md`). Both engines agree on every row of chapters 16 and 17.

`untested` rows are rules with no probe yet (listed, not hidden): deep multiclock/local-variable-flow rules in 16, the
assume-based checker randomization in 17.
Rows for chapters 14 and 15 were re-measured by lane v8-lrm1415 (see gaps 6 and 7); the other chapters keep their v8-lrmB numbers.
Many `pass` rows are also carried by sv-tests (all 5 chapter-14 and 5 chapter-15 tests pass; chapter 16 25/52 and chapter 18
57/134 native, per `docs/svtests.md`), and the Verilator `t_clocking*` family passes only 14 of 43 (native), which agrees with
the gaps below.

### Gaps, ranked by how much real-world SV they hit (smallest failing probe in brackets)

1. **Assertion defaults differ from the LRM in a plain build** (every assertion testbench). (a) `cover property/sequence/(expr)`
   pass statements are deleted unless `--coverage-user`: `cover property (@(posedge clk) a) n++;` leaves `n == 0`
   [`ch16/c16_defaults.sv::cover_action`, `::immediate_cover_action`]. (b) A failed assert/assume without `else` stops the
   simulation (`$stop`, rc 1) unless `--no-stop-fail`; the LRM calls a non-fatal `$error` [`::default_error_continues`,
   `::immediate_default_error_continues`]. (c) Attempts that fail or succeed at the same tick are reported once: three attempts
   of `a |-> always [1:3] b` failing at tick 3 print one failure, `cover property (a ##[1:4] b)` counts 1 instead of 3 (same for
   `until`, followed-by, `or`) [`ch16/c16_min.sv::fail_same_tick`, `::cover_property_same_tick`, `::until_same_tick`; the
   generated `c16_gen_prop_ops` rows]. (d) The action block of a concurrent assertion reads sampled instead of current values
   [`ch16/c16_conc.sv::sampled_action`].
2. **Constraints silently ignored or wrong while `randomize()` returns 1** (constrained-random testbenches).
   `rand bit [127:0]` with a constraint (`operand wider than 120 bits`) [`ch18/c18_vars.sv::wide`]; a constraint on a packed
   struct member (`MemberAccess over a random variable`) [`::rand_struct`]; `foreach (a[i]) a[i] == i * 10` gives all zeros
   [`ch18/c18_constraints.sv::foreach`, `::foreach_adjacent`, `::foreach_2d`]; `a.sum() with (...) == 20`, a user function in a
   constraint, a static constraint's `constraint_mode`, member constraints of a rand sub-object (`w == i.v + 1`, `n != null ->
   n.v > 5` returns 0 although feasible; a null handle in a guard crashes) [`::reduction`, `::function_in_constraint`,
   `::global_constraint`, `::guard_value`, `::guards`]. Also `inside {[200:$]}` and `randomize(x)` of a non-rand member are
   unsupported [`::inside_dollar`, `ch18/c18_methods.sv::inline_var_nonrand`], solutions are not equiprobable without
   `solve...before` [`::no_solve_before`], `$urandom(seed)` is not repeatable [`ch18/c18_rng.sv::urandom_seed`], and `randsequence`
   production return values (`int v : { return 5; }`) fail [`::randsequence_return_value`].
3. **`$past` with a gating expression or explicit clocking event, and `$rose(x, @(clk))`, are unsupported** (build error):
   `$past(a,1,en)`, `$past(a,2,en)`, `$past(a,,en)`, `$rose(a,@(posedge clk))`; the other `$rose/$fell/$stable/$changed/$past(n)`
   forms pass [`ch16/c16_gen_sampled.sv::sampled_8`, `::sampled_9`, `::sampled_13`, `::sampled_12`]. Also unsupported or wrong:
   recursive properties [`ch16/c16_conc.sv::recursive`], `until` with sequence operands [`c16_gen_prop_ops.sv::prop_ops_18`],
   `disable` of a named deferred assertion [`ch16/c16_imm.sv::deferred_disable`], a `disable iff` condition that pulses
   between two ticks (LRM: the attempt is disabled) [`c16_conc.sv::disable_iff_async`], `default disable iff`
   [`::default_disable`], and the `$past` default sampled value of a `logic` is not `x` [`::default_sampled`].
4. **Sequence repetition**: a goto-repetition attempt only starts on a tick where the operand is true (`b[->2]` standalone
   matches once for `b = 0110`, the LRM equivalence `!b[*0:$] ##1 b` gives 3) [`ch16/c16_min.sv::goto_standalone`]. The remaining
   goto/nonconsecutive rows (`a ##1 b[->2:4] ##1 c`, `b[=n]`), `a ##1 b[*1:$] ##1 c`, `a ##[2:$] b` and the `cover property`
   count in `c16_gen_repeat.sv` / `c16_gen_concat.sv`, `first_match(a ##1 b[->1:3])` and `a |-> ##1 b[->2]` / `b[*2]`
   consequents differ from the reference model; the unbounded and multi-attempt ones are most likely the same-tick merging of
   gap 1(c) (the sim reports about as many matches as distinct end ticks). Confirmed for the unbounded delay: with `a` at ticks
   0,1 and `b` at 3,4, `cover sequence (a ##[1:$] b)` counts 2 (the bounded `a ##[1:4] b` counts the LRM's 4)
   [`ch16/c16_min.sv::cover_seq_unbounded`].
5. **Checkers are not supported at all** (`module item Checker`): every checker rule fails except the declaration-time errors
   slang reports; `d17_free_*`, `d17_assign_input`, `d17_always_ff_blocking`, `d17_hier_ref_checker_var`, `d17_automatic_ref`
   are accepted (no diagnostics) [`ch17/c17_checker.sv::static_basic`].
6. **Interprocess synchronization (15)**: refreshed by lane v8-lrm1415 on f9786e9a plus its fixes: every probe row passes in both
   engines. The v8-lrmB rows for mailbox methods, `wait_order`, event null/compare/merge, `->> #5 e`, semaphore subclasses
   and event arguments were stale (the features had landed since; the map was not rebuilt). Fixed in this lane: `wait_order`
   let a first event that had already triggered in the time step fail the statement (15.5.4: only the first event may rely on the
   persistent `triggered` state); `wait (obj.ev.triggered)` and `wait (obj.field == v)` over a class object never woke
   (interpreter: no subscription on the heap cell; native: silently no subscription, and the generator refused a local handle).
   Still untested: blocking `get/peek` with a non-equivalent variable type (run-time error text is tool-defined), a non-positive
   mailbox bound, re-evaluation of `.triggered` controls (15.5.3). Still failing (Verilator `t_semaphore_killed_proc`): a
   `kill`ed process blocked in `semaphore.get` keeps its ticket in the queue, so later waiters never run (`stdclass.rs`
   queues tickets, not process handles; the fix needs a "process is dead" test in the ticket check).
7. **Clocking blocks (14)**: refreshed likewise; all probe rows pass in both engines except `14.12.default-clocking-nested-module`
   (sv-lang rejects `##1` in a module nested in the one that declares the default clocking; the front end is not ours).
   Fixed in this lane: `@(inst.cb)` / `@(ifc.cb)` on a clocking block of another instance built a wait with no terms and fell
   through at once (silently); blocks with the same clocking event now share one synchronization event (14.6); a synchronous drive
   through a virtual interface handle (`vif.cb.x <= v`, also `virtual ifc.modport`, with one or several instances) was
   unsupported. The Verilator `t_clocking*` rows that still fail are (a) LRM-conforming rejections where Verilator accepts or
   expects other text (a concatenation as a drive target, a real-valued or non-cycle intra-assignment delay, `#1step;` as a statement), (b) tests whose golden is Verilator's own ordering of a race or its `--no-timing` mode
   (`t_clocking_sched*`, `t_clocking_timing_off`), and `t_clocking_output_iface` (not examined), (c) assertions in classes (`t_clocking_class_cycle`), and (d) not examined: `output #1step` and fractional-skew rounding
   (`t_clocking_skew_round`), whose rules the LRM leaves to the tool.
8. **Deferred assertions** (`assert #0` / `assert final`): pending reports are not flushed when the process resumes in the same
   time step (the glitch case reports 1 failure, 0 expected), `ref` actuals are read at assertion time instead of in the
   Reactive/Postponed region [`ch16/c16_imm.sv::deferred_flush`, `::deferred_args`, `::deferred_final`].
9. **Functional coverage** (the engine passes 77 of 122 rows; the basic bins/transitions/cross/options model is right,
   including the retained auto cross bins): item-level `cp.get_coverage()` / `cross.get_coverage()` unsupported
   [`ch19/c19_cov.sv::cross_coverage_value`]; `bins x[] = {..} with (..)`, `(a => b[->2] => c)`, `(a[=2])`, a transition bin
   array and an incomplete `[*3]` repetition give wrong coverage [`::bins_with`, `::transition_goto`, `::transition_nonconsec`,
   `::transition_array`, `::transition_repeat`]; `get_coverage(covered, total)`, `option.name`/`set_inst_name`,
   `option.comment` readback, `ref` covergroup arguments and `cg::get_coverage()` over per-instance groups fail
   [`::get_coverage_args`, `::inst_name`, `::goal_comment`, `::ref_arg`, `::per_instance`].

Not changed: no simulator or compiler source was touched (probes, maps and tools only).

## Clauses 20-40 (lane v8-lrmC)

Maps: `ch20.tsv` ... `ch40.tsv` (one row per rule, 892 rows). Probes: `tests/lrm/c<NN>/` (157 files: self-checking
`.sv` + golden `.exp` written from the LRM, `diag/` designs with a `.expect` of `error`, `ok` or `ok:<text>`). Rows are
rebuilt from the measured results by `tests/lrm/mkmap.py` out of the rule tables in `tests/lrm/rules/`. Run a probe with
`tests/lrm/run.sh <interp|native> <probe.sv>` and judge it with `tests/lrm/judge.sh`. All probes run with
`--four-state -Wno-fatal` (see gap 12). `untested` rows are rules with no probe yet (listed, not hidden); `n/a` rows are
descriptive clauses or tool-defined behaviour (reason in the note). A probe that fails to compile has its single `CHK`
line dropped and re-run, so one unsupported call does not mask the others (verdict `fail`, note `unsupported: ...`).

| clause | topic | rules | interp pass/partial/fail/untested/n-a | native pass/partial/fail/untested/n-a |
|---|---|---|---|---|
| 20 | Utility system tasks and functions | 160 | 131/0/15/9/5 | 125/0/21/9/5 |
| 21 | I/O system tasks | 124 | 85/0/29/9/1 | 92/0/22/9/1 |
| 22 | Compiler directives | 54 | 48/1/3/1/1 | 48/1/3/1/1 |
| 23 | Modules and hierarchy | 56 | 51/1/1/2/1 | 51/1/1/2/1 |
| 24 | Programs | 14 | 2/0/6/4/2 | 1/0/7/4/2 |
| 25 | Interfaces | 23 | 18/0/2/1/2 | 18/0/2/1/2 |
| 26 | Packages | 37 | 32/1/2/1/1 | 32/1/2/1/1 |
| 27 | Generate constructs | 29 | 25/0/1/1/2 | 25/0/1/1/2 |
| 28 | Gate- and switch-level modeling | 65 | 45/0/10/8/2 | 45/0/10/8/2 |
| 29 | User-defined primitives | 40 | 34/0/0/4/2 | 34/0/0/4/2 |
| 30 | Specify blocks | 24 | 1/0/17/4/2 | 1/0/17/4/2 |
| 31 | Timing checks | 20 | 10/0/2/6/2 | 10/0/2/6/2 |
| 32 | SDF back-annotation | 10 | 0/0/2/6/2 | 0/0/2/6/2 |
| 33 | Configurations and libraries | 14 | 11/1/0/0/2 | 11/1/0/0/2 |
| 34 | Protected envelopes | 9 | 4/1/0/1/3 | 4/1/0/1/3 |
| 35 | DPI | 40 | 34/1/1/1/3 | 34/1/1/1/3 |
| 36 | PLI/VPI overview | 15 | 2/0/7/2/4 | 4/0/5/2/4 |
| 37 | VPI object model | 85 | 0/0/0/0/85 | 16/37/0/0/32 |
| 38 | VPI routines | 57 | 0/0/0/1/56 | 50/2/0/0/5 |
| 39 | VPI assertion API | 5 | 0/0/0/3/2 | 0/0/0/3/2 |
| 40 | Coverage control and API | 13 | 8/0/0/2/3 | 8/0/0/2/3 |
| **all** | | **892** | **526/4/100/79/183** | **594/43/98/78/79** |

Notes on the counts: the VPI chapters (36-39) are native-only by design (`--vpi`; the interpreter links no VPI), so their
interp column is `fail` where a probe exists. Chapter 37 was re-measured by lane v10-vpi (the interp column is `n/a`: the interpreter links no VPI layer; the
native `partial` rows list what is still missing in their note) and chapter 38 with it; chapter 39 is mostly
`untested`/`n/a`. `pass` for 20-26 includes rules carried by passing sv-tests
(all of chapters 20-26 pass there, see `docs/svtests.md`); those rows say so in the note.

### Ranked gaps (by how much real-world SV they hit), smallest failing probe for each

1. **Specify blocks, specparam, timing checks, SDF (30, 31, 32)**: every design with a `specify` block, even an empty one,
   is rejected: `module t; specify endspecify endmodule` gives `Unsupported ... module item SpecifyBlock`; `specparam p = 3;`
   in a module body gives `module item Specparam`. Vendor cells, gate-level netlists and SDF flows all hit this. Parsing
   works (`--lint-only` passes every c31 design). Probes: `c30/spec.sv`, `c31/tchk.sv`, `c32/sdf.sv`. Both engines.
2. **Programs (24)**: no Reactive region (a program sampling a signal at a clock edge sees the pre-NBA value:
   `c24/prog.sv`), the simulation does not end when the last program `initial` finishes (`c24/prog_exit.sv`, native hangs to
   the probe timeout), `$exit` is unsupported (`c24/prog_exitcall.sv`). Hits every classic program-block testbench.
3. **Gate/switch level (28)**: `highz0/highz1` strengths unsupported (`c28/highz.sv`); `#(a:b:c)` min:typ:max delays
   unsupported (`c28/delay_mtm.sv`); two strength-specified drivers on a vector unsupported (`c28/strength_vec.sv`);
   rise/fall/turn-off gate delays collapse to one delay (`c28/delay.sv`); `buf` of z gives z, LRM says x (`c28/gates.sv`);
   `%v` prints `St1 ` for every strength (`c28/strength.sv`, `c21/display.sv`). tran/rtran/resistive reduction untested.
4. **User system tasks and VPI gaps (36, 38)**: `vpi_register_systf` is a stub, so `$my_task` from a PLI library is an error
   (`c36/vpi_systf.sv`); stubs also for `vpi_get64`, `vpi_get_cb_info`, `vpi_get_delays/put_delays`, `vpi_get/put_userdata`,
   `vpi_compare_objects`, `vpi_mcd_name`, `vpi_get/put_data`; `vpi_handle_multi` is absent. A 4-state `reg [3:0]` with x/z
   reads back wrong through `vpiBinStrVal` (`c36/vpi1.sv`, `38.15.get-value-x-binstr`).
5. **File I/O descriptors (21.3)**: `$fopen(name,"w")` returns small integers (3,4...) instead of values with bit 31 set;
   `32'h8000_0001/2` (stdout/stderr) write nothing; an mcd has two bits set (bit 0 stdout included) and `mcd|1` does not print
   to stdout; `$ferror` with no error leaves "Success" instead of clearing the string; `$sscanf("xyz","%d",a)` returns 1 and
   `$sscanf("1x","%d",a)` stores 82. Probes `c21/files.sv`, `c21/files_b.sv`. Native additionally rejects `$fread` into an
   unpacked array (`c21/fread_arr.sv`).
6. **`$monitor` arguments** are evaluated once: `$monitor("%0t", $time)` prints 0 at every later print, and
   `$monitoroff/$monitoron` is therefore wrong (`c21/strobe.sv`).
7. **Seeded random (20.14)**: `$random(seed)` does not update `seed`, equal seeds give different values, `$urandom(seed)`
   ignores the seed (`c20/random_seed.sv`); native rejects any inout seed (`place argument of a system task`), so all of
   `$random(seed)` and every `$dist_*(seed,..)` fail to build natively.
8. **VCD (21.7)**: the interpreter writes no VCD at all (`$dumpfile` ignored). Native writes a Verilator-style file:
   no `$date`, `reg` variables declared `wire`, no `$dumpvars ... $end` initial block, `$dumpoff/$dumpon/$dumpall/$dumpflush`
   ignored, vectors keep leading zeros, 4-state x not dumped (`c21/vcd.sv`).
9. **Query functions (20.5-20.7)**: `$shortrealtobits` unsupported (`c20/conv.sv`); `$bits` of a dynamic array or queue
   unsupported (`c20/query.sv`); `$left/$size/$low` with a non-constant dimension unsupported (`c20/query_oob.sv`);
   `$assertoff(0, scope)` is not selective and `$assertkill` does not stop later attempts (`c20/assertctl.sv`);
   `$printtimescale` omits the parentheses of the LRM format.
10. **Directive details (22)**: `` `line n "f" 0`` does not change `` `__FILE__`` (`c22/pp.sv`); an unknown `` `pragma`` name is
    an error (LRM: no effect) (`c22/diag/pragma_unknown.sv`); `` `timescale 10ns/1ns`` module b of `c22/ts.sv` (delay `#1.24` expected to round to 1.2 units) fails; cause not investigated
    (`c22/ts.sv`).
11. **Naming/scope**: DPI `svGetNameFromScope` returns `top.t` for module `t` (`c35/dpi1.sv`); (DPI open arrays
    and composite arguments work in both engines since v10-lrmd, `c35/dpi_open2.sv`, `dpi_comp2.sv`); `%m` in an unnamed generate block (`c27/gen.sv`).
12. **Default is two-state**: without `--four-state` x/z literals and uninitialised 4-state variables read as 0
    (`$display("%h", 8'bxz01_x10z)` prints `14`). Every probe here sets `--four-state`; the LRM default is four-state.
13. **Diagnostics too lenient**: duplicate module and duplicate package are warnings, `inout` connected to a variable and
    `import` after use of the name are accepted, `default_nettype none` implicit net is only a warning, genvar reuse in a
    nested loop accepted, `interface` with `specify` rejected although 25.6 allows it, `export task` modport implemented in a
    module not working (`c23/diag`, `c26/diag`, `c27/diag`, `c25/diag`, `c22/diag`).

Not covered by a probe (counted `untested`): tran/rtran switches, charge-decay strengths, `$q_*`/PLA tasks, `$assertcontrol`,
global-clocking sampled functions, library map files and multi-library configs, most of the VPI object model (37), VPI
assertion API (39), coverage counts (40), protected-envelope decryption.
