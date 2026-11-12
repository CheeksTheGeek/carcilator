# SVA regress triage (lane v4-sva3)

Filter: `t_(assert|property|sequence|cover_sequence|cover_property|past|iff|prop_)`, 207 tests.
Baseline (main ec9f3e8): 96 pass, interpreter and native-only (same set). After this lane: 111 pass in
the interpreter and 111 in native-only (the same set, no test that passed before fails). Causes are ranked by test
count; "fix" says where the work belongs. Tests are listed by name; `_bad`/`_unsup` are the ones that
expect Verilator's own diagnostic.

## Fixed in this lane

| Cause | Tests gained | Where |
|---|---|---|
| `cover` pass action ran without `--coverage-user` (Verilator deletes the whole `cover`, V3Assert.cpp:777) | `t_assert_pre` | `assertion.rs`, `stmt.rs`, `Mode::coverage_user` |
| Pass action once per tick, `(pass, fail)` pair per failing attempt (`attachActionHandlers`), `not` of an unbounded sequence passes on non-failing ticks, `not` replays its fail handler per failing operand attempt, `cover property` counts a tick once | `t_property_nfa_edge_shapes`, `t_property_nfa_counts` | `assertion.rs`, `sva_prop.rs` |
| Sequence and property local variables (match items, initializers, arguments by name), IEEE 1800-2023 16.10 | `t_sequence_local_var`, `t_property_local_var_delay`, `t_property_nested_instance`, `t_property_nested_instance_cover` | `sva.rs`, `sva_ast.rs`, `sva_prop.rs` |
| Global clocking: `$global_clock` events, `*_gclk` sampled value functions, future functions (`$future_gclk`, `$rising_gclk`, ...) evaluated one tick late | `t_assert_future`, `t_property_untyped` | `sampled.rs`, `timing.rs`, `clocking.rs`, `expr.rs` |
| `s_eventually` obligations still open at the end of the simulation run the `else` action; `$finish` no longer advances time before `final` (Verilator `eventsPending()` is false after a finish) | `t_property_s_eventually` | `sva_prop.rs`, `assertion.rs`, `carcilator-rt` main loops |
| `$cast` to an enum | `t_assert_basic`, `_basic_cover`, `_basic_off`, `_basic_fail` | `class.rs` |
| `case` property with the `default` item written first | `t_property_case` | `sva_ast.rs` |

## Not fixed, by cause

### Out of scope: needs Verilator's C++ build flows, `$c`, coverage files or statistics

* `--exe` harness without `--binary` (`--interp cannot run a C++ harness`): `t_assert_ctl_arg`,
  `t_assert_ctl_arg_noinl`, `t_assert_ctl_immediate_noinl`, `t_assert_iff_bad1`, `t_assert_iff_bad2`,
  `t_prop_followed_by_bad`, `t_sequence_intersect_nevermatch_bad`, `t_sequence_intersect_range_unsup`.
* Coverage database or `--stats` file checks: `t_assert_cover` (`coverage.dat`), `t_property_sexpr_cov`,
  `t_cover_sequence_overflow_off`, `t_cover_sequence_range`, `t_property_delay_large`,
  `t_property_nfa_edge_perf`, `t_assert_opt_check` (internal dump).
* Tests that expect Verilator's UNSUPPORTED/error text for constructs Carcilator accepts or reports
  differently ("Exec of verilator ok, but expected to fail", 23 tests, plus the `*_bad` diagnostics):
  `t_assert_*_unsup`, `t_prop_*_unsup`, `t_property_*_unsup`, `t_property_local_var_range_unsup`
  (Verilator rejects a local variable read across a range delay; Carcilator reports its own
  unsupported message for the same shape), `t_cover_sequence_unsup`, ... These need a diagnostic
  lane, not a simulation one.

### slang front end (cannot be changed from here)

* Parser rejects the syntax: `var int` / `untyped` property and sequence ports (`t_property_named`,
  `t_sequence_ref`), a sequence with its clock before the declaration body (`t_assert_seq_clocking`),
  `$stable(a, clk)` and `[+]` (`t_assert_consec_rep`).
* `$rose(x, $global_clock)` and friends bind to an error type (`t_past_funcs`).
* `sequence must not admit an empty match` is a slang error (`t_cover_sequence`).
* `$inferred_disable` in an action block gives an `Invalid` statement (`t_assert_assert`).
* `default disable iff (...)` is not exposed by the Rust bindings (`Compilation::getDefaultDisable`):
  `t_property_default_clocking_sexpr` (the top module's four assertions run without it, 39 vs 35).
  Request: a binding that returns the default-disable `Expression` of a scope.
* slang types the Verilator-only `$past_gclk` / `$future_gclk` as one bit, so they are correct only on
  one-bit operands (documented in `divergences.md`).

### Expression lowering, not SVA

* `!==` / `==` of associative arrays of structs (`checkh(results, expected)`): `t_property_until`,
  `t_property_sexpr_multi`, `t_property_sexpr_disable` (no aggregate comparison op in CIR).
* Four-state `===` on X in `$past`/`$sampled` initial values: `t_assert_sampled_const` (2-state mode).
* `t_assert_disable_count`, `t_property_nfa_final_past`, `t_past`: `$past`/`type` in contexts without a
  clock or a `final` block; separate small items.
* `synopsys full_case`/`parallel_case` pragma assertions: `t_assert_synth_*`, `t_assert_unique_case*`.

### Same-timestep ordering of the assertion process (scheduler, not owned)

Verilator orders a clocked reader before the writer of the same variable; Carcilator's interpreter runs
same-event processes in reverse subscription order (native in declaration order) and the static
schedule orders writers first. The assertion process writes its counters, so a testbench reading them
in the same time step sees them one tick early or late: `t_property_if_else` (10 vs 9),
`t_property_pexpr` (50/25/49 vs 48/24/47), `t_property_nfa_stop_error_limit` (the `$past` in `final`),
`t_property_nfa_stop_error_limit_crossing` (needs `$stop` to end the time step at once so the
same-slot assertion action does not run). The brief's "region placement" item is this; it needs a
scheduler policy ("a process that only reads a variable runs before the one that writes it"), not a
change in the SVA lowering. Not attempted: `carc-schedule`/`carc-interp` are outside this lane.

### Verilator-specific counts for ambiguous multi-match cases (not LRM)

* `t_assert_nonconsec_rep`, `t_sequence_within`, `t_sequence_intersect_varlen`,
  `t_sequence_sexpr_throughout` (36 vs 25), `t_property_abort_implication`: the expected counts are
  Verilator's NFA merging; the in-tree behavioural models agree with the LRM.
* `t_property_nfa_composites`: `a |-> ((1 ##1 0) or (1 ##1 0))` never reports a failure in Verilator
  (checked on the reference: no fail action at all), the test encodes it. Carcilator reports the
  LRM failure.
* `t_property_local_var` family with an initializer: Verilator's `int x = 3` in a property
  behaves as a once-only static initialization (30 vs the LRM's 24 failures in the lane model).

### Not done: needs new engine work

* `disable iff` asynchronous abort between clock ticks (`t_assert_disable_iff_async`): needs a process
  sensitive to the disable condition that clears every attempt, including the glitch that rises and
  falls in one time step.
* `.triggered` / `.matched` on a sequence: Verilator rejects `s.triggered` ("Can't find definition of
  method"), there is no regress test, and slang models the receiver as a `sequence` typed value. The
  hidden-event machinery of `@seq` (`lower_seq_event`) is the place to build it.
* `first_match` killing later matches of a level-matrix box (see `divergences.md`); the unbounded-wait
  shapes (goto, `[=]`, `##[k:$] b`) are fixed by a rewrite (v9-lrm16).
* Local variables read across a range delay or composite operator (Verilator rejects these too; they
  are reported as unsupported, not mis-simulated).

## Numbers

Interpreter 96 -> 111, native-only 96 -> 111 on the filter above. Broader slice (799 tests, `t_(final|finish|
timing|time|stop|event|display|sys|clk|dly|delay|wait|cover|clocking|std|class)`, interpreter): no status
change against `docs/regress-status-v2.tsv`.
