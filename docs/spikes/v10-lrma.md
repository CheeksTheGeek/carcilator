# v10-lrma: LRM failures in clauses 4, 10 and 13

Starting point: 22 rows listed as failing in `docs/lrm/ch04/10/13.tsv`. Re-running the probes on b4225afa showed
that most of them already passed (the map was stale) or that the probe, not the simulator, was wrong.

## Rows moved to pass (interp and native)

| Row | Cause | Fix |
|---|---|---|
| 10.3.3-assign-delay, -pulse-swallowed, -rise-fall | probe expectations wrong (fall checked before the delay elapsed; the initial z-to-0 change counted as a pulse); inertial delays were already right | probes corrected |
| 10.6.1-assign-overrides-proc | `assign` was a plain store, so a later procedural write replaced it | `assign` is now an engine force (`WriteKind::Force`); `deassign` releases it unless a `force` is in effect (`fon`). `--verilator-compat` (`lrm_strict` off) keeps the plain store: t_assign_dff races the `deassign` against `q = d` and expects Verilator's order. Row added to docs/divergences.md |
| 10.6.1-assign-deassign, 10.6.2-force-expression-reevaluated, 10.10-unpacked-concat, 10.11-net-alias, -three | already passing | map updated |
| 13.5.2-pass-by-ref, 13.5.2-ref-sees-changes | already passing | map updated |
| 13.5.2-ref-in-static, 13.4.3-constant-function-calls-nonconst | slang reports them (`RefArgAutomaticFunc` is only a warning; `ConstEvalFunctionIdentifiersMustBeLocal` was in the "Verilator accepts" table) and the router dropped both | by default both are errors; `--verilator-compat` keeps accepting. Test `lrm_defaults::static_ref_argument_and_nonlocal_constant_function_are_errors_by_default`. The 13.5-arg-direction-kinds probe used `ref` in a static task and was corrected to `automatic` |
| 4.4.2.1-preponed-sample | the `#1step` clockvar refresh is an `always @(clocking event)` process; a user `always @(posedge clk)` declared after the clocking block ran first (last-defined-first wake order) and read the previous value | the clockvar sampling items are appended after all other items of the definition so they are woken first (`defs.rs`, `clock_late`). Test `sem_regress::clocking_input_sample_precedes_users_of_the_same_event` |
| 4.4.2.6-reactive-program | probe: `int q = 0` with an output-port driver is the LRM 6.5 mixed-driver error, and a program that completes ends the simulation (24.7) before the module's later check | probe corrected |
| 4.9.5-switch-processing | probe used a `logic` terminal for `tranif1` (terminals must be nets) | probe corrected |
| 4.9.2-proc-continuous, 4.9.4-nba-intra-event, 4.9.4-nba-repeat-intra | already passing | map updated |

## Still failing

- 10.11-net-alias-partial (`alias v = {hi, lo};`): aliases are implemented by letting whole nets share one
  variable (`net_alias_groups`); a net joined to a concatenation or select of other nets needs bit-slice views of the
  shared variable (`var_of` maps a symbol to a whole variable only). Needs a design change, not started.
- 13.6-import-dpi-pure-context (interp only, not in this lane's list): no DPI host in the interpreter.

## Checks

Generated code for designs without clocking blocks and without `assign`/`deassign` is unchanged by construction
(`clock_late` is empty; the `assign` path is only taken by `ProceduralAssign` statements).
Tests: `cargo test -p carcilator --test sem_regress -- assign clocking` (interp and `CARC_TEST_NATIVE=1`),
`--test lrm_defaults`, `-p carc-front`.
