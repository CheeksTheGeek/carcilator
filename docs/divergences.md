# Deliberate divergences from Verilator

## LRM default and `--verilator-compat` (lane v8-lrmdef, user decision 2026-11-09)

Plain runs follow IEEE 1800-2023. `--verilator-compat` selects every Verilator behaviour that departs
from it at once; each row also has its own switch (an explicit switch beats `--verilator-compat`,
whatever the order of the options, so a single behaviour can be A/B-ed). The Verilator test_regress
driver (`xtask regress`) and the RTLMeter harness (`tools/bench/rtlmeter_carc.py`) pass
`--verilator-compat`, because they compare with Verilator's goldens and outputs; the sv-tests runner
(`tools/svtests`) uses the defaults. Tests: `crates/carcilator/tests/lrm_defaults.rs`,
`crates/carc-options/tests/options.rs` (`lrm_defaults_and_verilator_compat`).

| Behaviour | LRM default | `--verilator-compat` | Switch |
|---|---|---|---|
| Value domain (6.3, 6.8, 4.2) | four-state: a variable nothing wrote starts as X, an undriven net is Z, X/Z literal bits stay | two-state: X/Z bits are 0 (`--x-assign`), everything starts at 0, `$isunknown` is 0 | `--four-state` / `--two-state` (`--fourstate` / `--no-fourstate`) |
| Failed assertion without an else, immediate, deferred or concurrent (16.3, 16.14.1), and a `$error` call (20.10) | reports `$error` and the simulation continues (`$fatal` still ends the run) | the report is followed by `$stop` (exit status 1) | `--no-stop-fail` / `--stop-fail` |
| Pass action of `cover property`, `cover sequence`, immediate `cover` (16.14.3) | runs (once per tick for `cover property`, once per match for `cover sequence`) | dropped unless `--coverage-user` or `--coverage` (V3Assert.cpp:777-779 deletes the directive) | `--cover-actions` / `--no-cover-actions` |
| Two drivers of equal strength and opposite value (28.12) | X | 1: Verilator's two-state domain ORs the drivers of one strength (`V3Tristate`). Follows the value domain: any two-state net (`--two-state` as well) resolves this way, as a two-state net cannot hold X | `--four-state` / `--two-state` |
| `inout` port of packed-struct type (23.3.3; Verilator #4925) | connected like any inout | the connection is dropped and the inner side floats (`t_tri_struct_packed` expects the `$stop`) | `--no-legacy-packed-inout` / `--legacy-packed-inout` |
| Change terms of `always @(a or b)` at time 0 (9.4.2) | fire only on a change | fire once at time 0 (Verilator 5.053; master stopped doing so in #8911) | `--no-legacy-change-init` / `--legacy-change-init` |
| `always @*` at time 0 (9.2.2.2.2) | does not run without an event (only `always_comb` does); it is `always @(everything it reads)`, the reads being the statement's own (a called function's reads are not part of it) minus variables it assigns first (9.4.2.2) | runs once at time 0 like `always_comb` (V3Active makes it combinational; OpenPiton's NoC routers depend on it) | `--no-legacy-star-init` / `--legacy-star-init`. Elaboration turns the block into an explicit change-event process with `Body::no_time0` set (so `carc_ir::runs_at_time0`, the Verilator rule for `always @(x)`, does not apply), which every engine runs as an `always @(a or b)`. A body that reads a class member or an unpacked array (the engines watch its elements one by one under the implicit event; a whole-array change term loops under static writers) suspends or reads nothing keeps the old path (an array reader still runs at time 0, which LRM 9.2.2.2.2 forbids: docs/spikes/v10-lrmd.md; reads nothing: never runs, as before). Cost: such a block is a guarded Level unit in native code instead of a Verilator-style combinational one (docs/spikes/v10-lrmd.md). The terms are whole variables: a change of another element of an array it reads wakes it too. `tools/bench/rtlmeter_carc.py` passes `--legacy-star-init` with `--legacy-change-init` for OpenPiton. `--legacy-change-init` alone also fires these blocks at time 0, as they are change terms |
| `rand join (w)` ratio (18.17.5) | the ratio weights the pick: 0.0 favours the shortest remaining sequence (`A B C D`, `C D A B` in the LRM example), 1.0 the longest | Verilator reads `w` as the probability of staying with the last picked production, so 1.0 runs one production to the end and 0.0 alternates | LRM 18.17.5; `--verilator-compat` restores the Verilator rule (`lrm_strict` off) |
| `<=` in `always_comb`, `always_latch`, `always @*` (4.5, 4.6) | NBA region | executes as a blocking assignment, one `%Warning-COMBDLY` per process | `--no-comb-nba-blocking` / `--comb-nba-blocking` (`CARC_COMB_NBA_BLOCKING=1` too) |
| Illegal code Verilator accepts: a `chandle` used as an integer (6.14), a variable with two continuous drivers or one continuous plus a procedural driver (6.5, 10.3.2), a part-select against the declared direction (7.4.6, 11.5.1) | compile error (slang's diagnostic) | accepted (`slang_accepts::verilator_only`, the `MultipleContAssigns`/`MixedVarAssigns`/`RangeSelectReversed` routing in `diag_router.rs`) | `--no-lrm-strict` (or `--verilator-compat`; `RoutePolicy::lrm_strict`; lane v8-lrm0607). The RTLMeter harness names it for Caliptra outside compat mode: its testbench drives `axi_if` variables both ways |
| Illegal code Verilator accepts (lane v10-lrmb): a keyed struct pattern that leaves a member uncovered (10.9.2; t_struct_unpacked_init_param relies on the default member value), a variable connected to an `inout` port (23.3.3), an unsized constant in a concatenation (11.4.12, `UnsizedInConcat`), `===`/`!==`/`==?`/`!=?` on a real operand (Table 11-1) | compile error | accepted (the unsized concatenation is Verilator's `WIDTHCONCAT` warning, fatal unless disabled) | `--no-lrm-strict` / `--verilator-compat` (`diag_router.rs`, `compile.rs` `UsedBeforeDeclared`, `expr.rs` `binary`) |
| An unknown `` `pragma `` name (22.11) | ignored: "no effect on interpretation" | `%Error-BADSTDPRAGMA` | `--verilator-compat` |
| Procedural `assign` (10.6.1) | overrides every procedural assignment to the variable until `deassign` (an engine force that `deassign` releases, unless a `force` is in effect) | a plain store: later procedural writes are not ignored (the race of t_assign_dff keeps Verilator's order) | `--no-lrm-strict` (or `--verilator-compat`) |
| `ref` argument of a static subroutine (13.5.2), a constant function that references a non-parameter identifier it did not declare (13.4.3) | compile error (slang's `RefArgAutomaticFunc`, `ConstEvalFunctionIdentifiersMustBeLocal`) | accepted (V3LinkParse.cpp:407-413 makes the subroutine automatic unless it has timing control; t_foreach_const) | `--no-lrm-strict` (or `--verilator-compat`) |
| `string::atoi`/`atohex`/`atooct`/`atobin` on text with a sign or leading white space (6.16.9) | the leading run of digits and underscores only: `"-45"` and `" 7"` give 0 | a leading `-` negates, leading white space is skipped (Verilator and the commercial simulators) | `--no-lrm-strict` (or `--verilator-compat`; `StrOp::Atoi` vs `StrOp::AtoLrm`; lane v9-lrm0689) |
| Drive strengths (6.3.2.2, 28.10-28.12): `highz0`/`highz1` on nets, `assign` and gates, `pullup`/`pulldown` strengths, `assign` with unequal strengths | accepted; a driver drives nothing (z) where its value has the `highz` strength (`Lower::mask_highz`, both engines), unequal-strength assigns resolve per bit | `Unsupported: highz strength` / `pullup strength` / `Unable to resolve unequal strength specifier` (`strength_unsup.rs`, `tricheck.rs`) | `--no-lrm-strength` (or `--verilator-compat`; lane v9-lrm2428) |
| Random number streams (18.14) | every process (static or `fork`ed) and every object has its own RNG seeded from its identity or its creator, so an extra draw in one process moves nothing in another | one global `vl_thread_rng` shared by every process, objects seeded at first use (the `t_x_rand_stability*`, `t_runflag_seed` goldens) | `--no-legacy-random-stream` / `--legacy-random-stream` (both engines, also a native model run by the generated `-cc --exe --main` driver, `Context::adopt_rng`) |
| `$dumpfile`, `$dumpvars`, `$dumpoff`, `$dumpon`, `$dumpall`, `$dumplimit`, `$dumpflush` without `--trace*` (21.7.1) | write a four-state VCD (section "Process, synchronisation ..." below, lane v8-fvcd) | ignored (`-Info: $dumpvar ignored, as Verilated without --trace`) | `--dump-lrm` / `--no-dump-lrm` |
| Clause 20/21 text and value rules where Verilator differs (lane v9-lrm2021): `$printtimescale` prints `Time scale of (<module>) is <unit> / <precision>` with the module's own precision, and `$printtimescale(instance)` works (20.4.2); `%v` prints three characters per bit, `St0`/`St1`/`StX`/`HiZ`, blank separated (21.2.1.4); `$random(seed)` is `rtl_dist_uniform(seed, INT_MIN, INT_MAX)` of Annex N.1 and updates the seed variable (20.14.1); `$readmemh/b` (21.4): data words past the end of the loadable range (array end or `finish`) are dropped with a warning and end the load, an `@address` outside the range is a non-fatal `%Error` that ends the load (lane v9-lrm2021b); `$assertoff`/`$asserton`/`$assertkill`/`$assertcontrol(levels, scopes...)` (20.11) affect only the instances (to `levels` deep, 0 = all below) and labelled assertions named in the list; `$finish(0)` (20.2) prints nothing; `%p` (21.2.1.6): a packed structure prints as `'{a:10, b:-3}` by member (nested too), the integral elements of any aggregate print in decimal (`'{1, 2}`), an unknown scalar prints as `x`/`z`/`X`/`Z` (`Design::lrm_pattern`, a `\x01` marker before each `%p` like `%v`) | the LRM text | `Time scale of <module> is <unit> / <precision>` with the design's finest precision; `%v` prints `St0 ` per bit with a trailing blank; `$random(seed)` reseeds Verilator's thread stream; a scope list is ignored (control is global); `$finish(0)` prints the finish line and the report; `$readmem` words or `@address` outside the array are fatal (`address beyond bounds of array`, `Aborting...`); `%p` prints a packed structure as one integer, aggregate elements as `'h<hex>`, an unknown scalar with its X/Z bits as 0 | `--no-lrm-sysio` / `--lrm-sysio` (`$random(seed)` has no native form under `--no-lrm-sysio`: the generator rejects its seed argument, as before) |
| Concurrent assertions (16.9, 16.14.1, 16.14.3) | every attempt evaluated and reported separately (a `cover property` counts every attempt that succeeds); assertions and their `$past` chains run in the Reactive region, so an action block reads the values after the NBA updates of its clock edge (`Cx::lrm_assertions()`, `ElabOptions::lrm_assertions`) | attempts that end at one tick are merged and the assertion evaluates in the Active region, one tick behind an NBA-updated counter (see "Assertion semantics" below) | `--no-legacy-assertions` / `--legacy-assertions` |
| `empty ##0 seq`, `seq ##0 empty` (16.9.2.1), e.g. `a[*0] ##0 b` | never match (lane v9-lrm16) | `empty ##0 s` is `s` (the engine's old reading) | follows `--verilator-compat` (`Mode::lrm_assertions`) |

Not under the switch, because they are not choices of the run but properties of the checked-in
design (they stay as the sections below describe): the interpreter's four-state comparison and
reduction results (rows below), `unique`/`priority` reports (LRM already: no `$stop`), the `$finish`
step, and the harness-wide rules of the front end (slang leniencies).


| Area | Verilator | Carcilator | Why |
|---|---|---|---|
| Unsized literal width (`V3Number` parse) | unbounded: `max(32, digits*4)` bits | clamped to `--max-num-width` (65536), excess digits warn `Too many digits` | untrusted source must not force unbounded allocation |
| `$display` field width (`V3Number::displayed`) | negative width throws, huge width allocates freely | negative pads 0, >1 MiB capped, both reported as errors | same |
| Template module when every instance overrides a parameter (`V3Param`) | keeps the unspecialized `PAR-TEMPL` module in the netlist | emits it only when the design needs one (the `hier` fixture matches) | slang elaborates only instantiated bodies; deferred (`T10`) |
| Module definition order in the netlist (`V3LinkCells`) | order of the cell-resolution walk | sorted by (level, package/plain/specialized, first-seen order) | approximates the reference on the fixtures; revisit with larger designs |
| `~&`, `~\|`, `~^` (Nand/Nor/Xnor nodes) | not separate nodes pre-`V3Const`; `widthcommit` keeps `NOT(AND)` form | built as `Not(And)`, `Not(Or)`, `Not(Xor)` | same shape; recorded so later passes do not look for dedicated nodes |
| Packed range of a data type | the declared range (`[7:0]`, `[8:1]`) | always `[w-1:0]` | slang canonical types keep only bounds on arrays; the tree diff ignores ranges |
| `@(*)` / implicit event lists | `SENITEM [COMBO]` per read variable | approximated or reported unsupported | slang does not expose the implicit sensitivity set |
| `UNPACKARRAYDTYPE` width | element width | element width (matches the dump `(w8)u[0:3]`) | recorded because the product `w*count` is the natural alternative |
| Remaining tree-diff differences on `counter`, `alu`, `hier`, `widths` | none (goldens) | none with `skip_typetable` | TYPETABLE order and uniquing are not compared |
| Relational operators with X/Z bits (`V3Number::opLt` family) | decided at the first differing known bit from the MSB, so `8'b0x100000 < 8'h81` is `1` | `carc-interp` returns X when either operand has an X/Z bit (LRM 11.4.4) | the interpreter is the four-state oracle; Verilator constant-folds with its own rule |
| `$countones`, `$onehot`, `$onehot0` with X/Z bits (`V3Number::opCountOnes` etc.) | result all-X when any bit is unknown | counts only bits that are 1 (LRM 20.9) | LRM wording; Verilator is two-state at run time so the case never arises there |
| `bufif1` enable (`V3Number::opBufIf1`) | per-bit enable vector | single-bit enable (`BitVec::buf_if1`) | LRM 28.4 gate enables are one bit |
| Initial value of four-state variables (`--x-initial`) | two-state: `unique`/0 per `+verilator+rand+reset+` | X by default (LRM 6.8); `RtOptions::x_initial = Zero` selects 0 | `carc-interp` is the four-state oracle |
| Statements after `$finish` in the same time step | still executed, other processes of the step still run, later steps never run (observed with 5.053) | identical (the step completes, `final` blocks then run) | recorded because the LRM says `$finish` ends simulation immediately |
| Procedural `assign`/`deassign` | not supported | `assign` acts as a blocking write, `deassign` is a no-op | LRM 10.6.1 deprecated; snapshot semantics only |
| User-defined nettypes | not supported | resolved as `wire` | strengths and resolution functions are out of the M0 interpreter |
| Two drivers of equal strength that disagree (`V3Tristate::removeNotStrongerAssignments`) | the weaker-or-equal assignments are removed and the remaining values OR together, so strong 0 against strong 1 reads 1 | X by default (LRM 28.12); 1 under `--verilator-compat`/`--two-state` (`resolve_graded` in carc-interp, rt `net.rs`, both backends) | see the table at the top; Verilator is two-state, and its testbenches expect 1 (lane v8-trifsm) |
| Inout port of packed-struct type (Verilator issue #4925) | the port connection is dropped and the inner side floats | connected by default (LRM 23.3.3); dropped under `--verilator-compat` / `--legacy-packed-inout` | `t_tri_struct_packed` expects the resulting `$stop`; wrong per the LRM, so only behind the switch (lane v8-trifsm, v8-lrmdef) |
| Associative array key order (`VlAssocArray`, `std::map<T_Key,...>` over the unsigned `T_Key`) | `int a[int]` with key `-3` iterates after `100` (0, 5, 100, -3); `prev` from there misbehaves (observed with 5.053) | numeric and signed for signed key types: -3, 0, 5, 100 | LRM 7.8 orders by the index data type; Verilator compares the two's-complement bits as unsigned |
| Number of `$urandom` draws before a given draw (RTLMeter Caliptra) | Verilator's dead-code elimination removes `$urandom()` calls whose results feed logic it deletes (Caliptra: `ss_ocp_lock_en = $urandom()`, whose SS_OCP_LOCK cone is dead), and it evaluates a `force v = <expr with no variable reads>` right-hand side once at time 0 | every `$urandom()` the design executes is drawn, in execution order; a `force` right-hand side is evaluated when the `force` runs. Caliptra's `BootFSM_BrkPoint = $urandom_range(1,0)` is draw 58 in Verilator and draw 59 here, so its `hello`/`hmac`/... print `Polling Flow Status...` instead of `Breakpoint not set; skipping BOOTFSM_GO step`: both are valid random outcomes of the same testbench | LRM 18.13-18.14: the value of `$urandom` depends on the thread's RNG and its prior calls; removing a call is an optimisation that changes the stream. Matching Verilator would need its exact dead-code rules. The time-0 force hoist is on `archive/lane/v8-cal5` (db87086, `CARC_NO_FORCE_RHS_HOIST`) and is not merged (lane v8-cal5) |
| `shuffle()` (`VlQueue::shuffle`, `std::shuffle(..., VlURNG{})`) | permutation from the C++ library's algorithm | Fisher-Yates driven by the design's `$urandom` stream | LRM 7.12.2 allows any permutation; matching `std::shuffle` is not portable |
| Net delay (`assign #d`, `wire #d w = e`) when a reader wakes in the same time step as the update | the delayed value is visible to a process resuming at that very time (race resolved in the active region) | delayed update is a non-blocking write: visible after the NBA region, so a process that wakes at the same time sees the old value; only the first (rise) delay of a 3-value delay is used | transport semantics via `NonBlocking{delay}`; the same-time order is a race in the LRM |
| Value-change event controls at time 0 (`always @(x) stmt`, `x` plain logic/int/wire) | Verilator 5.053 (the reference build in `/mnt/bulk/carc-ref`) runs every such body once at time 0 (`V3SenExprBuilder.h` `createTerm`: `ET_CHANGED`/`ET_HYBRID` return `firedAtInitialization = true`). Master since #8911 (2026-10-27) fires at initialisation only `ET_HYBRID` terms, and a process whose sensitivities are all plain changes still runs at time 0 when `V3Active` makes it combinational (`m_canBeComb`: no non-blocking write, `force`, event trigger, task, impure call such as `$display`, nothing that waits, and every variable read before it is written is in the sensitivity list or a parameter) | the same two rules, `carc_ir::runs_at_time0`: a combinational `always @(a) y = a + 1;` runs once at time 0 (after the other processes were queued, so it sees what `initial` blocks wrote), any other `always @(x)` arms before the `initial` blocks run and fires only on a change, so `logic clk = 0; initial clk = 1;` fires it and a variable that keeps its value does not; `--x-initial-edge` still fires every sensitivity once | LRM 9.4.2: the event control waits for a value change. Master and iverilog agree on `always @(foo) ch++` (reads `ch`, not combinational) and `@(bar)` of a vector; for the combinational case iverilog (4-state `X -> 3` is a change) and master agree only when the variable changes. **Goldens recorded from 5.053 encode the old behaviour**: `tests/interp/change_event_time0.out` (the `b or posedge clk2` line at time 0), `clocking_sched.out`, `event_partselect_bounds.out`, and the `.out` of Verilator tests with a non-combinational `always @(x)` that nothing changes at time 0 (#8911 itself changed `t_clocking_sched*`, `t_cover_fsm_two_proc_multi`, `t_cover_line`, `t_ast_dump_patterns`). `carc-sched` (the V3Sched port used by the tree diff) still emits the 5.053 trigger shape. **`--legacy-change-init`** (native only) restores the 5.053 rule: every `always @(a or b)` (and `@(posedge c or s)`) runs once at time 0 after the `initial` blocks (a static clocked group fires its change triggers in the evaluation after the deferred time-0 one, `Kernel::fire_initial_changes` wakes the persistent dynamic ones). RTLMeter's references are 5.053 and OpenPiton does not boot without it: the NoC routers compute `new_route_needed` in `always @(planned_f or ...) ... <=` blocks (lane v8-works). Regress tests of the 5.053 tree that now fail only for this: `t_scheduling_2` (interp), `t_timing_timescale` (interp and native); Verilator changed both `.v` files in #8911 (`reg [31:0] a = 1, b = 2, c;` and `output logic clk = 1'b1`) so the time-0 write is a change; and `t_interface_virtual_{controlflow,sched_act,sched_ico,sched_nba,timing}` (interp and native), whose `.out` #8911 changed and whose output now equals master's `.out` exactly (checked at integ/v21) |

| `unique`/`unique0`/`priority` `if` and `case` violation reports (LRM 12.4.2, 12.5.3, 12.4.2.1, 12.5.3.1, 12.4.2.2) | Verilator checks one-hot of the conditions/items (`V3Assert`): `'unique if' statement violated`, `unique case, but none matched`, `... multiple matches found`, each a `$error` that is reported at once (a zero-delay glitch is reported) and, with `--assert`, stops the run (`$stop`) | no-match (unique/priority, no `else`/`default`) and overlap (unique/unique0: more than one condition true, more than one case item matching; the first match runs) are reported as `%Warning: ... if statement has no true condition and no else`, `... has more than one true condition`, `case statement has no matching item and no default`, `case statement has more than one matching item`. The report is pending on the running process, flushed when it resumes (an `always_comb` re-triggered, an event control or wait resumed, a static unit re-evaluated) and matured at the end of the time step (Observed region), in source order; a function or task called by several processes queues per calling process. A `unique if` is lowered to a hidden `unique case (1'b1)` over its conditions (all conditions are evaluated first; a chain whose conditions call subroutines is not checked). `CARC_IMMEDIATE_UNIQUE=1` reports at once. Not done: `$stop` as the action | LRM over Verilator: the LRM names no action (a "tool-specific violation report mechanism"), the run continues; reports are immune to zero-delay glitches. Items that are distinct constants cannot overlap and cost nothing |

## Front end: warning policy and slang compatibility (lane fc-compat)

| Area | Verilator | Carcilator | Why |
|---|---|---|---|
| slang warnings with no Verilator code | n/a | silent; `-Wall` shows them as non-fatal `Info` | Verilator output and exit status must not depend on slang-only checks |
| Int to enum assignment (`--relax-enum-conversions` not passed) | ENUMVALUE error (golden `t_enum_enumvalue_struct_bad`) | slang error | stricter on purpose: loosening would accept what Verilator rejects |
| Self-determined stream concat (`--allow-self-determined-stream-concat` not passed) | rejects (golden `t_display_stream_bad`) | slang error | same |
| Use before declaration (V3LinkDot.cpp:3841-3870) | variables accepted, types/struct members rejected (`t_typedef_fwd_bad`, `t_struct_type_bad`) | strict pass first; on `UsedBeforeDeclared` re-run with `--allow-use-before-declare` and keep only type-like errors, found by text heuristic | slang has one switch for both; nested type cases may be missed or over-reported |
| Duplicate declarations (`t_gen_duplicated_blocks_bad`, `t_var_dup2_bad`, ...) | error `Duplicate declaration of KIND: 'name'` | error from slang's Redefinition (`slang_reword.rs`), KIND chosen from the source text; a function's own name redeclared in its body is accepted; duplicate *instance* names (`t_var_dotted_dup_bad`) are still accepted | slang reports Redefinition as a warning; the instance case has no slang diagnostic |
| VARHIDDEN, SYNCASYNCNET, WAITCONST | warnings | not produced | no slang diagnostic maps to them (IMPLICIT now comes from slang's ImplicitNet) |
| MULTIDRIVEN, LATCH, CMPCONST | Verilator's own analysis | mapped from slang's checks; goldens pass, but slang fires on some code Verilator accepts (about 8 MULTIDRIVEN, 6 LATCH, 5 CMPCONST false rejects remain) | the two analyses differ semantically; not narrowed yet |
| PROCASSWIRE, NORETURN | V3Undriven.cpp:575-583 (constant-LSB selects and `isDeclTyped` ports are exempt), V3Width return check | narrowed to those conditions (`procasswire.rs`, `slang_quirks.rs`); the ANSI-header `isDeclTyped` leniency (every port after a typed one is exempt) is copied on purpose; IncompleteReturn is unmapped | the reference grammar's flag leaks across ports; copying it keeps the acceptance run equal |
| slang mixed drivers (MultipleContAssigns, MixedVarAssigns) | no such warning | dropped; MULTIDRIVEN and CONTASSINIT (V3Undriven.cpp:252) need own checks (t_lint_contassinit_bad, t_lint_multidriven_coverage_bad now false-accept) | slang's rule is stricter than any Verilator one |
| TIMESCALEMOD, `--timescale` | V3LinkLevel.cpp:130-136: raised only without `--timescale`/`--timescale-override` | same | slang MissingTimeScale routed to TIMESCALEMOD and dropped under those options |
| INSIDETRUE | value-range check inside `inside` | routed from ValueRangeUnbounded; inside a covergroup bin it is still reported (3 false rejects) | covergroup region not yet exempted |
| Oversize literals | WIDTHDIGITS when a non-zero digit starts at or above the width, WIDTHTRUNC for decimals that exceed it (V3Number.cpp:259-263, 2587-2591); `4'sd8` and `21'h91040C` are silent | same (`slang_reword.rs`) | slang's VectorLiteralOverflow fires on both |
| `ref` argument of a static subroutine | error only when the body has timing control (V3LinkParse.cpp:407-413 makes the port static then, V3Begin.cpp:300 errors) | same | slang errors for every static subroutine |
| Per-extension keyword sets (`+1364-1995ext+v`, `+1800-2005ext+v`) | applied | ignored; t_langext_2_bad and t_langext_4_bad now false-accept | slang has one keyword set; would need a generated `begin_keywords` wrapper |
| Regions Verilator does not parse as Verilog (`systemc_*` up to `` `verilog ``, inline `verilator_config`, `begin_keywords "VAMS`, covergroup bodies) | skipped or loosely parsed | slang errors/warnings inside them are dropped (`slang_accepts.rs`) | slang is stricter inside these regions |
| Own text lints (`own_lints.rs`) | STMTDLY, ASSIGNDLY, MINTYPMAXDLY, ASCRANGE | produced by a text scan of the user files; the `... note: In instance` line is not printed, parameter- or macro-written delays/ranges are not seen | no slang equivalent; conservative on purpose |
| Not modelled, counted separately | option-conflict errors (`following cannot be used together`, `--timing and --savable`, hierarchical-block option checks), 83 `Error-UNSUPPORTED` capability limits, unroll-limit and internal-error tests | accepted by the front end | driver/capability behaviours with no slang counterpart; 16 of them pass only by accident (slang errored incidentally) |
| WIDTH family | compares widths only (V3Width) | slang sign-conversion, constant-conversion and implicit-convert diagnostics are unmapped | citing V3Width: signedness alone never warns |
| NONSTD standalone generate, NEVERMATCH (V3AssertNfa.cpp:1288 only) | not raised for these | unmapped | slang cases are not Verilator's |
| `ACCEPTED_ERRORS` (routing_table.rs) | accepts the construct | slang error dropped | reference accepts, found by --frontend-only false-reject triage; DPI return type, DPI signature and UDP port order are NOT dropped because Verilator rejects them |
| slang analysis crash | n/a | silent (Info under `-Wall`), not fatal | a slang defect must not fail a design Verilator accepts |
| `lint_off -file/-lines/-match` | scoped | ignored (warning stays on) | scope forms not modelled; `.vlt` files and the BADVLTPRAGMA / `lint_restore` errors are not done either |

## Elaboration and the `--interp` path (lane v2-elab)

| Area | Verilator | Carcilator | Why |
|---|---|---|---|
| Format flags across conversions (`$display("%-5d\|%05d", a, a)`) | the runtime keeps `left` set for later conversions (verilated.cpp:1110, `bool left` outside the loop), so a non-constant display prints `166  \|166  \|...`; the golden shows `00165` only because a display of never-modified variables is constant-folded (V3Number.cpp `displayed`) | each conversion is formatted on its own (LRM 21.2.1.1) | LRM-correct; `carcilator-rt` ports the leak and its module doc says to keep it, which only matters for a C++-harness replacement of the runtime |
| `%m` | instance path only (e.g. `tb.dut`) | same | recorded because the LRM prints the full hierarchical name including the scope kind |
| Process wake order in one time step; NBA race resolution (`x <= x+3` vs `x <= y` in two always blocks) | decided by V3Order's rank graph | LRM-arbitrary; `RtOptions.wake_verilator_order` (on for the driver) wakes resumed coroutine threads first, then static `always @(...)` blocks last-defined first | a heuristic fitted to `pipeline3` and `arrays_nba`, not a port of V3Order |
| Source locations of variables, instances, processes | real | line 0 (`SrcLoc::NONE`) | sv-lang has no Symbol location accessor yet; expression and statement locations are real |
| Value model | two-state by default: X/Z literal bits are 0 (V3Unknown `--x-assign fast`), uninitialised is 0, `$isunknown` is 0, X conditions are false, `===` against a literal with X/Z is constant false | four-state (LRM 6.3/6.8) by default, with `x-initial` X unless `--x-initial 0/fast`; `--x-assign` is ignored. `--two-state` / `--verilator-compat` select Verilator's model (`--x-assign 1` makes literal X/Z bits 1; `unique` is treated as 0) | the LRM is the default since lane v8-lrmdef; Verilator's observable model is `--verilator-compat` |
| Tri-state nets | a net with `tri`/`tri0`/`tri1`/`trireg` keyword, an inout port, or a `z` literal keeps four-state storage through resolution (V3Tristate); conflicting drivers resolve oddly (two enabled drivers `0011` and `1100` read `1111`: bitwise OR) | design re-elaborated with four-state nets and four-state driver expressions; resolution per LRM 28.12 (conflict is X, which reads 0 in two-state); `tri1`/`tri0` pull values and `z` on an undriven net match. `inout`/`ref` port connections are still unsupported | Verilator's conflict result is an implementation artifact of its tristate-to-mux pass |
| Parameter with X/Z | `parameter P = 4'bx01z` displays `x01z` when read directly, but a variable initialised from it reads 0 where X/Z were | parameters are stored two-state (X/Z bits 0) in the default mode | rare; value model above |
| All-constant `$display` arguments | constant-folded in four-state (`$display("%b", 4'bx01z+4'd1)` prints `xxxx`, `~4'bx01x` prints `x10x`), while the same expression on a variable prints the two-state value | two-state value always | a Verilator constant-folding artifact, not a model |
| Variable assigned a Z literal and read elsewhere | V3Tristate turns it into an enable/out pair whose out is never driven procedurally, so it reads 0 (`u = 4'bx01z; v = u` gives `u=0000`, but 0010 if u is only displayed) | the literal with Z bits becomes 0 (`0010`; X/Z-const to 0 or 1 matches V3Unknown.cpp:329-386) | tristate-conversion quirk (V3Tristate.cpp:1468): the value read depends on the read count and the time step (stale 0 in the same step, `en & out` after `#1`, plain constant when u has exactly one read), so it is not emulated |
| Out-of-range non-constant index (`m[5]` on 4 entries, `sel[i]`) | power-of-two sizes wrap the index (`m[5]` reads `m[1]`, a write hits `m[1]`) | LRM: read 0 (two-state), write ignored | out-of-range is undefined behaviour in the reference |
| Multiple Z drivers on one net | resolved | not yet resolved: the last writer wins (net resolution is unimplemented in elaboration) | not yet lowered |
| `--interp` with a hand-written C++ harness (`--exe` without `--binary`/`--main`) | builds and links | `%Error-UNSUPPORTED` | the interpreter has no generated C++ model class |
| fork/join, streaming operators, `iff` event guards, pattern-matching `if`, `inout`/`ref` port connections, `$displayb/h/o` | supported | `%Error-UNSUPPORTED` with location | not yet lowered |

| string `compare` result | libstdc++ `std::string::compare` raw difference (32 for "Hello World" vs "Hello") | -1/0/1 | LRM 6.16.8 only specifies the sign; the raw value is an implementation leak |
| `$writemem*` address lines | never writes `@addr` | same (the LRM makes them optional); addresses count from the lowest declared address upward (21.4) | matches Verilator for ascending memories |
| drive-strength resolution of continuous assignments | strengths ignored: two `strong` drivers `1'b1`/`1'b0` on a `wire` read 1 (Verilator 5.053, empirically) | `x` (LRM 28.12: equal strength, opposite values) | LRM wins. Strong-over-weak, pullup-over-Z and pulldown results agree with Verilator |

## Design analyses (carc-analyze)

| Area | Verilator | Carcilator | Why |
|---|---|---|---|
| Combinational loops (V3SchedAcyclic.cpp:100-330) | splits the offending variable into per-element pieces (`removeNonCyclic`, `gatherSCCCandidates`) and reports UNOPTFLAT for what remains | keeps the strongly connected component and reports it with one shortest cycle path and split candidates (narrowest signal first); the scheduler settles it by iteration | no variable splitting in CIR; the loop report and its candidates carry the same information |
| Granularity | whole variable (UNOPTFLAT on `v[3:0] = v[7:4]`) | constant bit ranges and elements; dynamic selects use the longest static prefix (LRM 11.5.3) and are marked inexact | fewer false loops and false multi-driver reports |
| Own writes (V3SchedAcyclic.cpp:130-150) | reads of a variable written by the same logic are ignored | ignored only for procedural comb logic (`always_comb`, `always_latch`, `@*`); a continuous assignment reading its own target is a loop | a continuous assignment has no ordering inside it |
| `@*` (LRM 9.4.2.2) | verified (V3Active.cpp:451-486): an `@*` list expands to change-only items, which sends the process to the Combo active exactly like `always_comb`; a change-only explicit list `@(a or b)` whose body qualifies (`m_canBeComb`) is also made combinational | `@*` classified Comb like Verilator; its `Unit.trigger` keeps the LRM 9.4.2.2 set (identifiers read in the statement, own writes included, no function internals) while `always_comb` uses the 9.2.2.2.1 set; a change-only explicit list stays `Level` (still comb-like in the graph, but not merged into Comb) | graph behaviour matches Verilator; the trigger sets keep the LRM difference for the scheduler to choose from |
| Multi-driver legality | MULTIDRIVEN heuristics per variable | per bit range: nets resolve (legal), several continuous drivers of a variable, continuous plus procedural, and `always_ff`/`always_comb`/`always_latch` sharing (LRM 6.5, 9.2.2) are illegal; `initial`-only extra writers are separate (`SingleWriterVsInitial`) | LRM; a conflict reports the hull of transitively overlapping drivers |
| Hierarchy | whole design flattened before ordering | analysed per Definition, then merged by `carc_analyze::global` (hierarchical places resolve per instance there; per Definition they are path-keyed slots); `Callee::Hier` and `Callee::Method` calls are not followed (flagged `incomplete`/opaque) | per-Definition compilation is the design goal; cross-instance ordering and conflicts are checked in the whole-design view |
| Clock/reset roles | by sensitivity list order and AstSenTree equality | an edge term that overlaps what the first branch tests after wake-up is an asynchronous reset; domain = set of the remaining terms | CIR has no AstSenItem order |

## Scheduling (carc-schedule)

| Area | Verilator | Carcilator | Why |
|---|---|---|---|
| Comb loops (V3SchedAcyclic.cpp:365-383, verilated.h:411-453) | loop broken by feedback variables; the settle iterates `--converge-limit` times then `DIDNOTCONVERGE` | a loop is a bounded settle step over its members; same limit and message class; the event-driven mode has no bound and fails on its activation limit | same observable fixed point; a latch or a loop that can keep state and reads combinational inputs is static when every member is stateless or an idempotent latch (the settle rule, `docs/spikes/v8-settle.md`): it is evaluated only on settled inputs, which is one of the executions IEEE 1800-2023 4.5/4.7 allows, so the transient value an event order could latch is never produced (the interpreter's order may; a design whose result depends on it is racy, 4.8); a member that reads what it writes stays event-driven; `CARC_NO_SETTLE=1` restores the old rule; an oscillating settled loop ends with `DIDNOTCONVERGE` |
| Anything not provably order-independent | statically ordered regardless | left to the event-driven partition (`DynReason`) instead of approximated | design goal: static scheduling only where provably equivalent |
| Hierarchy (V3Inline.cpp:16-26, 691-738) | modules inlined into parents (small or single-use ones), one flat netlist ordered | whole-design view: the IR stays hierarchical, units are per `(instance, unit)` with per-instance storage cells; no inlining decision | keeps one body per Definition for code generation; `program` instances under a parent, package/class/heap storage, and hierarchical references that do not resolve or are retyped per instance stay dynamic |
| Side effects in clocked code | ordered by schedule | static only if it is the only side-effecting body outside initial/final/timed code | order between printing bodies is subscription order in the interpreter |

## Rust code generation (carc-codegen-rust)

| Area | Verilator | Carcilator | Why |
|---|---|---|---|
| Model structure (V3EmitCModel.cpp, V3EmitCMain.cpp, V3EmitCFunc.cpp) | one flat C++ class per design with `eval`/`eval_step`; schedule emitted as C++ | generated Rust replaces only the execution of op sequences; the dynamic schedule (regions, threads, waiters, NBA and time queues) is `carc-interp`'s scheduler reached through `carc_interp::native` | equality with the interpreter holds by construction for every delegated op; the schedule stays in one place for `carc-schedule` to replace later |
| Embedded design | none (all code is generated) | the optimised CIR is embedded as a postcard blob; the binary links `carc-interp` through `carc-codegen-rt` | needed by the reused scheduler; a standalone generated runtime is not done |
| Native subset | every operation compiled | two-state vectors of at most 64 bits compile to `u64` Rust (semantics = `carc_interp::pure::eval` on known operands); four-state, wide, Div/Mod/Pow/WildEq, memories and calls delegate to the interpreter's implementation of the op | four-state and wide native code is future work; speedup today is small (see lane report) |
| `carc-ir` serde | n/a | all CIR types derive Serialize/Deserialize | the blob embedding |

## elab (lane v2-elab2)

- Recursive static subroutines that cannot suspend get per-call argument storage (Verilator
  behaviour; the LRM's static storage would share arguments between recursion levels).
- Two-state default: case items keep X/Z through `?:` arms and out-of-range selects
  (fixed, t_case_cond_item; fixture `case_item_unknown`). Still not emulated: Verilator turns
  a procedural variable assigned a Z literal into a lagging tristate (`u = en & out` one settle
  later); we assign the resolved constant at once.
- Classes: `super.f()` is recognised by heuristic (no explicit receiver, called from a class other
  than the method's owner that itself overrides a method of that name) because the slang binding
  does not flag it; such calls dispatch statically. Mailbox, semaphore and `process` (std package)
  are unsupported (slang gives them no bodies, and the interpreter cannot wake a thread on a heap
  field).
- Virtual interfaces (lane v2-elab4): a handle is a 32-bit index (0 null, i+1 the i-th instance of
  the definition), not Verilator's pointer. A member access resolves statically, either because the
  interface has one instance or because `Cx::vif_target` finds that the variable is only ever
  assigned one instance (its initializer and assignments in the declaring body; any other use such
  as passing it on makes the analysis give up). Handles that can name several instances, class
  fields of virtual interface type and formal arguments are reported unsupported.
- Time literals: a module with no `timescale` runs in 1ps (V3Options.h:110) whereas slang scales
  `5ns` to its own 1ns default; elab rescales every `TimeLiteral` into the definition's unit.
- Two-state `Z` literals: Verilator's one-settle lag of `u = en & out` (the tristate it keeps
  four-state) is not emulated.
- Deferred immediate assertions (`assert #0`, `assert final`) run in place, not in the Observed
  region; `cover` immediates are dropped.
- Verilator 5.053 fires every `always @(x)` (value-change, no edge) once at time 0; since #8911 it no
  longer does, and neither do the interpreter or the native code (see "Value-change event controls at
  time 0" in the first table).
- Preponed sampling: `$sampled`/`$past`/`$rose`/`$fell`/`$stable`/`$changed` use shadow variables
  and NBA past chains built at elaboration; the interpreter runs `ProcKind::Preponed` processes
  before each time step. `carc-codegen-native` reports Unsupported for them.
- Concurrent assertions run in Active with sampled values (no Observed region), as Verilator does.
  Supported subset: `assert property` with fixed-length sequences, `|->`, `|=>`, `##N` (literal),
  `disable iff`, action blocks. Everything else (ranges, repetition, and/or/intersect/until,
  first_match, nested property operators, procedural `assert property`, assume/expect/restrict,
  sequence/property declarations, `$assert*` controls) reports Unsupported. `cover property` is a
  no-op like immediate `cover`.
- Pass/fail action placement copies V3AssertNfa: a failing attempt suppresses every pass action
  in that tick (including the vacuous one); without an implication the fail action runs once per
  failing age.

### Clocking blocks (lane v2-regions)

- Structure follows `V3AssertPre.cpp` (event variable per block fired in the Observed region;
  `#1step` inputs from the Preponed shadows; `#0` inputs in Observed; drives as a blocking write
  of the clockvar plus a "driven" flag). `ProcKind::{Observed, Reactive, Postponed}` are new
  interpreter-only process kinds (native codegen reports Unsupported).
- A `#0` output is copied to its signal by a Reactive process, the flag being cleared when it
  runs. A positive output skew is a Postponed-region process doing `signal <= #skew clockvar`
  (Verilator forks an Active write instead); the visible order is the same on the fixtures.
- Not done: input skew greater than zero (sample queue), `output #1step`, cycle delays inside a
  drive (`cb.x <= ##1 v`), non-constant `##N`, the initial clockvar value (a clockvar is 0/X until
  the first clocking event), clockvars of virtual interfaces and `$assert*` controls.

### Built-in mailbox, semaphore and process (lane v2-regions)

- Verilator implements `std::mailbox`, `std::semaphore` and `std::process` in SV
  (`include/verilated_std.sv`) with `wait (cond)` loops and a native `VlProcess`. Carcilator
  synthesises per-specialization fields (`crates/carc-elab/src/stdclass.rs`) and lowers every
  method call inline as a loop that re-checks its condition and waits for a change of a version
  counter field that each mutating method bumps. The interpreter supports `@(change obj.field)`
  (and any frame local) through one pseudo cell that every local store notifies while a waiter is
  subscribed to it; spurious wake-ups are harmless because every wait is a re-checking loop.
- Semaphore `get` queues integer tickets, not `process` handles, so Verilator's dropping of
  killed waiters is absent (`t_semaphore_killed_proc` differs). The fast-path condition
  (`m_queue[0].reqKeys > keyCount`) is copied from Verilator.
- Process: `self`, `status` (FINISHED/RUNNING/WAITING/KILLED; a running thread reports RUNNING
  only for itself), `kill` (also kills the thread's children) and `await`. A process killing
  itself continues to the end of the current activation. Not done: `suspend`, `resume`,
  `srandom`, `get_randstate`, `set_randstate`, `killQueue`, `%p` of a process, untyped
  (`mailbox m;`) mailboxes.
- Virtual interface handles that can designate several instances (`vif.member` where
  `vif_target` cannot narrow it): a read is a mux over the handle across the member of every
  instance of the interface's definition, a write is a chain of `if (h == k + 1)` writes, and an
  event on the member waits on every candidate (a change of a non-designated instance wakes the
  waiter spuriously; Verilator watches the one the pointer designates). Assigning a whole interface
  array to an array of virtual interfaces (`w = asc;`, `t_interface_array_virtual`) is not done.

## Standalone native code generation (carc-codegen-native, lane v2-native)

| Area | Verilator | Carcilator | Why |
|---|---|---|---|
| Model structure (V3EmitCModel.cpp 200-475, V3EmitCFunc.h `AstNodeAssign`/`AstCReturn`/`AstDisplay`) | `eval()` drives `m_evalLoop` over statically ordered, triggered C++ functions; values are C words or `VlWide` arrays | generated Rust owns the whole run: one function per process and a runtime kernel (`carcilator_rt::native::kernel`) that ports the interpreter's scheduler (regions, waiters, NBA and time queues); values are heap-free `BitVec` limbs (inline up to 128 bits) | milestone 1 reproduces the interpreter's dynamic semantics exactly (equality with it is the gate); the static schedule from `carc-schedule` replaces the kernel later |
| Initial value of four-state variables | two-state: 0 or randomised by `+verilator+rand+reset+` | zero (the `carc-codegen-rt` runtime's `x_initial = Zero`); the interpreter default is X | matches what `--binary` already does for the hybrid, so both backends print the same |
| One crate per design | n/a (one C++ unit per module) | milestone 1: one generated crate for the single Definition; group crates and per-Definition incremental builds are not done | see the lane report |
| Static-lifetime functions | per-function static storage | locals of a static function live in the world and are moved out for the call | a recursive static function would see fresh locals (not detected; automatic functions are exact) |
| Place arguments to calls (`ref`/`output`/`inout`) | by reference | copy-in and copy-out like the interpreter, but an unresolvable (out-of-range) place argument reads as unknown instead of leaving the parameter at its default | out-of-range place arguments only |

## Static partition (carc-codegen-native `stat.rs`/`fast.rs`/`model.rs`, lane v2-fast)

- Within-timestep input pulses are not seen by the static part (inputs are sampled when the
  dynamic part drains), as in Verilator.
- Shadow fields for NBAs are copied from the live field only for partial NBA writes; whole-variable
  NBAs just overwrite (results equal; fewer copies than Verilator's `__Vdly__`).
- The settle/iteration limit is the schedule's `converge_limit` (10000); Verilator defaults to 100.
- Combinational entry steps run only when an input they read changed (incremental, Verilator
  recomputes the `ico` region on any input change).
- The scheduler's input-combo (`ico`) list can precede a comb output it reads (a unit reading a top
  input and a clocked/comb-derived value is classed `ico`); the generator merges `ico` and `comb`
  steps again by write-to-read dependency so they run as one topological order.
- Copy-only port connections of equal width are aliased: triggers sample the source, identical
  triggers share one flag, clocked groups with equal trigger sets are merged, and a copy nothing
  reads is dropped (Verilator achieves the same by inlining modules).
- `V<top>` exists only for tops whose ports are all two-state and at most 128 bits.

### Static path, lane v2-fast4

- Calls (V3Task.cpp inlines every callee at its call site; read `TaskVisitor` link/inline). Here
  each callee becomes one Rust function per plan (`f{def}_{func}`). A static-lifetime function is
  accepted only when every non-input local is assigned before being read in the entry block (so no
  value survives between calls); otherwise the unit falls back. Callees with default or `ref`
  arguments, recursion, NBAs, system tasks, or suspension are refused.
- A non-suspending `initial` placed `Initial` by carc-schedule counts as stimulus, not as a second
  writer, so `initial q = 5;` plus a clocked writer of `q` stays static (Verilator warns MULTIDRIVEN
  but orders the same).
- `always @*` that reads nothing never runs (LRM 9.4.2.2; V3Sched gives it an empty trigger). The
  static planner refuses such a unit rather than running it once at time 0.
- carc-opt dead-store elimination treats variables in explicit event terms of a process as used
  (V3Dead keeps them as sensitivity references); t_math_cv_concat printed 0 instead of 3 before.
- The native binary given a driver-generated `--exe` main runs that main on `V<top>` (the C++ is
  not compiled) and names the top instance `top.<name>` so `%m` matches the reference.

## Diagnostics text lints and rerouting (lane v2-diag)

- Several Verilator lints are text scans of the masked source rather than AST checks
  (`lint_text.rs`, `notiming.rs`, `multitop.rs`, parts of `slang_reroute.rs`): EOFNEWLINE, DEFPARAM,
  INCABSPATH, DEPRECATED, BADVLTPRAGMA, CASEX, DECLFILENAME, the NOTIMING family, MULTITOP. They
  have no "In instance" note and can miss constructs hidden behind macros or generate scopes.
- NOTIMING does not report NEEDTIMINGOPT (no `--timing`/`--no-timing` given) and does not hoist
  `always begin @...` the way V3Timing does (V3Width.cpp:940-977, 2567-2590, 8460-8470;
  V3LinkJump.cpp:240-247). Disable-by-name is not reported under `--lint-only`, because the reference
  accepts it there.
- MULTITOP takes the set of tops from slang and the order from a text scan of module headers in
  command-line order (V3LinkLevel.cpp:55-85); a module instantiated textually (`m #PAR i();`, which
  slang cannot parse) is not a top.
- slang `ConstantConversion` becomes WIDTHTRUNC/WIDTHEXPAND only on plain assignment lines: not in
  assignment patterns, parameter overrides, bin ranges, all-ones negatives or macro locations.
- `slang_reroute.rs` maps slang codes to Verilator codes by local source context (ENUMVALUE for enum
  targets, PORTSHORT for constant output pins, NONSTD/PINNOTFOUND for generic class references,
  ASSIGNIN/CONSTWRITTEN vs plain errors, FUNCTIMECTL vs "not legal in functions", the missing
  interface error of V3LinkDot.cpp:645,4772 vs MODMISSING). These are heuristics; the corpus decides.
- `.vlt` `lint_off`/`lint_on` line ranges and `-match` waivers are applied in `carc_util::Diag`.

## Elaboration semantics (lane v2-elab5)
- `$c` / `$cN` with an integer-literal body evaluate to that literal and an empty body is a no-op;
  other C bodies are Unsupported (no C compiler in the interpreter path). Verilator emits the text
  verbatim into C++ and treats it as an optimisation barrier (V3Const.cpp, `$c` handling).
- `--no-timing` ignores `#` delays, intra-assignment/NBA delays and net delays, as V3Width.cpp:915-925
  and :7055-7067 do.
- Pure continuous logic is settled before time-0 `initial` blocks run, matching V3Sched `createSettle`.
- `unconnected_drive pull0/pull1` drives unconnected inputs (IEEE 1800-2023 22.8; slang supplies the setting per
  definition). An omitted input uses its port default; an explicit empty `.i()` does not (23.2.2.4, lane v8-xchain), and an
  unconnected input of net kind (`input logic a`, `input wire w`) is `'z` (23.3.3.3), a variable port keeps its initial value.
- `==?`/`!=?`/`inside` compare "as for the logical equality" (11.4.6): a known mismatch anywhere is 0/1, X only when
  none exists; Verilator's V3Number (and `docs` golden rows) stop at the first X bit. `repeat (x)` runs zero times (12.7.2).

## Gate and UDP primitives (lane v2-elab6, `crates/carc-elab/src/prim.rs`)
- Gates lower to continuous drivers of their output connections; Verilator's V3Tristate/V3Gate
  rewrite them to `assign`s the same way. `rnmos`/`rpmos`/`rcmos` only reduce the drive strength by
  one level, and a gate delay uses the first (rise) value only. The `tran` family (28.8): an always
  conducting `tran` or a `tranif` with a constant control joins its nets (`defs::net_alias_groups`);
  any other (run-time control, `rtran*`) is solved at run time, see "Bidirectional switch networks".
- Combinational UDP: one priority mux over the table, the last matching row winning, unmatched
  inputs giving `x` (resolved by `--x-assign` in two-state mode); `V3Udp.cpp:1-265` emits one `if`
  per row in file order and drops rows containing `x` inputs, which the four-state `===` match
  here keeps.
- Sequential UDP: a hidden state variable plus the previous value of each input, one implicitly
  sensitive process (NBA when the table has an edge cell, blocking otherwise, as V3Udp.cpp picks
  `always @(edge)` vs `always @*`) and a continuous driver of the output from the state. A `-`
  output keeps the state; an unmatched row also keeps it (the LRM would give `x`).
- `inout` ports connected to a whole variable, a hierarchical name or a constant bit/part select
  (`HierPlace::sel`) name that storage (`t_strength_buf_not`, `t_tri_array_*`,
  `t_interface_inout_tristate`); a concatenation of selects or a non-constant select stays
  Unsupported (`t_tri_various` Test6, `t_tri_select`). An `output wire` connected to a whole
  four-state `wire` of the parent is merged with it too (net collapsing, 23.3.3.1) so a pull in
  the child stays a pull next to the parent's drivers.
- Procedural Z (lane v6-tri2, V3Tristate): a plain variable or output port that a procedural
  assignment drives with a Z literal (directly, through `?:` arms, concatenations or a
  conversion) becomes a resolved net, `VarAttrs::proc_tri`; every `initial`/`always` that writes it
  is a driver (`sched.rs` `PROC_DRIVER`), a partial write leaves the other bits of that
  process's driver at Z, and a timed write samples its value before the delay. Z reaching the
  variable through another variable (`t = 'z; v = t`) is not tracked.

## RTLMeter front-end work (lanes fe-rtlm, fe-rtlm-b/c/d)

- `$readmem`/`$writemem` of a multi-dimensional unpacked memory walk Verilator's flattened storage
  (every dimension from its lowest index, rightmost fastest; addresses from the outer
  dimension's low index), as `VL_READMEM_N` does over `arrayUnpackedElements`.
- Assertion control is global to the run, as in Verilator: the levels and scope list of
  `$asserton`/`$assertoff`/`$assertcontrol` are parsed and ignored. Unique/priority types in the
  assertion-type mask are reported unsupported (Verilator does the same).
- `$stop`, and the stop after `$error` or a failed assertion, count against
  `+verilator+error+limit+` (`VL_STOP_MT(.., maybe = true)`); `$fatal` always stops.
- A class declared in a module reaches the module's variables and subroutines only when the
  module has one instance (a class object does not know which instance made it); otherwise it
  is reported unsupported.
- `%m` in a method of a class declared in a module prints the declaration path without the
  model's top name (`t.m.C.f`; Verilator: `top.t.m.C.f`, t_assert_ctl_immediate).
- `%m` does not name unnamed blocks that declare variables (Verilator V3LinkDot gives them
  `unnamedblk<N>`, numbered per module in source order: t_genfor_signed).
- A virtual interface handle is the position of the interface instance among the instances of its
  definition, plus one. Member access and subroutine calls through a handle that can hold
  several instances dispatch on it at run time; a path through sub-interfaces (`vif.a.f()`,
  which slang folds into the member with receiver `vif`) is read from the call's source text.
- Interface ports are connections, not shared storage: a write through an interface's output port
  reaches the outer net one delta later, while Verilator (which inlines interfaces) sees it at
  once (t_interface_virtual_sub_iface reads it back in the same statement sequence).

## Time-0 settle ordering (interpreter)

Combinational processes (continuous assignments, port connections, `always_comb`) run before the
rest of the active region (`Regions::comb`), and in scheduled mode statically scheduled comb units
run before time-0 `initial` blocks. This models `V3Sched.cpp` `createSettle`: nets are settled
before initials and before clocked logic samples them (`noalias_ports`, `concat_casts_settle`).

## DPI in the native generator (lane v2-dpi, `docs/dpi.md`)

| Area | Verilator | Carcilator | Why |
|---|---|---|---|
| Language of DPI imports | C or C++ only (`V<prefix>__Dpi.h`) | a Rust module (`.rs` without `fn main(`) is the primary way; C/C++ is linked through a generated `build.rs` | Rust-first design; the C path exists for existing DPI code |
| Context access from Rust | `svGetScope`, `svGetNameFromScope` and the `sv*` functions | first parameter `cx: &mut crate::DpiCx<'_>` with `scope()` and one method per export | typed access without the C ABI; the `sv*` functions remain for C |
| Export scopes | exports of any module, `svSetScope` selects the instance | exports of the top definition only; designs with several instances stay on the hybrid generator | native dynamic code is single-definition |
| Export and `chandle`/`string` types | supported | unsupported in native code (hybrid fallback) | not mapped in the native storage yet |
| Net driven by one dynamic process (`wire y = f(x)` in an all-dynamic design) | resolved net, starts at Z | stored as a variable, starts as the variable default | one writer needs no resolution; the first evaluation at time 0 writes it |
| Standard output with C `printf` | libc only, both streams go through it | stdout is made line buffered when a design uses DPI | the simulator prints through Rust's stdout; line buffering keeps the call order |
| `shortreal` import arguments | `float` | `float`, selected by the declared class; the CIR type of `shortreal` is `real` (the elaborator does not keep the kind), so `carc-interp` was fixed to pass `float` too | oracle bug found while porting; fixed in `carc-interp/src/dpi.rs` `to_dpi_c` |
| DPI scope name | `TOP.<inst>` style names from `V3EmitCSyms` | `top.<inst>`, the interpreter's naming | the interpreter is the oracle |
| Test designs that need a harness clock | `input clk` driven by the generated C++ main | the `driver` cases keep this; `t_dpi_if_cond`, `t_dpi_imp_gen` and `t_order_dpi_export_8` use the original design with `driver_clk_main.cpp` | same designs, no adaptation |

## Hierarchies, classes and dynamic values in the native generator (lane v2-native, `hier.rs`, `carcilator-rt/src/native/dynv.rs`)

| Area | Verilator | Carcilator | Why |
|---|---|---|---|
| Hierarchy (V3Inline, V3Scope, V3Inst) | flattens instances into one scope with renamed variables, then orders statically | every instance keeps its own `World` fields (`i<inst>s<var>`) and processes on the event kernel; port aliases and the spawn order (`spawn_all` passes 0-2) mirror `carc-interp`; the static partition (`stat.rs`) still takes single-instance designs it can schedule | the interpreter is the oracle; equality with it is the gate |
| Combinational region | NBA region then `act` loop | the kernel drains the combinational-thread queue before the active region (`Kernel::drain`/`settle`) | ports the interpreter's time-0 settle ordering |
| Classes (V3Class, V3EmitCFunc `AstNew`, `AstCMethodHard`) | C++ classes with `VlClassRef` smart pointers, a vtable per class | an object is `Value::Handle(Rc<Object{class, fields}>)`; a virtual call matches `dynv::class_of` against every subclass of the static class and calls the vtable entry (`vtable[slot]`) | mirrors the interpreter's dynamic dispatch; typed C++-style classes would need a per-class struct emitter |
| Queues, dynamic and associative arrays (V3Number/`VlQueue`, `VlAssocArray`) | typed `VlQueue<T>`, `VlAssocArray<K,V>`, `VlUnpacked` | one dynamic `dynv::Value` (Bits/Real/Str/Array/Map/Handle/Event) with the interpreter's `agg.rs` algorithms ported verbatim | every container op equals the oracle bit for bit; typed containers are a later speed step |
| Packages and class statics | `__Vpkg`/static members | World fields `pk<p>v<v>` and `cs<c>_<i>`, initialised in the interpreter's order (packages, instance variables, class statics) | same order as `init_vars`/`init_class_statics` |
| Null handle dereference | undefined (segfault or `%Error`) | `k.fail("null object dereference")` then the calling function returns, like the interpreter's `Err` | the interpreter is the oracle |
| `%p` and other composite format arguments | prints the aggregate | `<complex>` (the interpreter's text) | oracle behaviour |
| `wait (cond)` in a hierarchy process (V3Timing `AstWait`) | `while (!cond) @(deps)` over the cond's read set | a Value-mode function `wc<tag><n>` plus `Change` subscriptions on the cond's read terms; the process parks in a `WAIT_TERM` pseudo-state that re-runs only the terminator, as `sched.rs` "stay on this terminator" does | without it the ops before the wait (e.g. a `$display`) ran again on every wake |
| Non-bit nets and ports in a hierarchy | typed members | plain cells; change notification compares the whole `Value` | same as the interpreter's notify for non-bit values |
| Aggregate parameters, unpacked-array initialisers | constants folded | `hier.rs` `param_init()` builds them with `dynv::SetVal::set_val` | one setter shared with the dynamic containers |
| More than one top | `--top-module` or several `$root` instances | every top is a hierarchy root, spawned in declaration order; zero tops is still rejected | mirrors the interpreter |
| File I/O (`$fopen` family, `$fdisplay`, `$sformatf`, `$timeformat`) | `VlFileIO` over C stdio | `native/fileio.rs` (`Kernel::files`); fd 1 and 2 print, other fds write to files, `$fopen` default mode is `w` | same routing as `carc-interp` `emit()` |
| String methods and `Op::Str` | `VlString` | ported from the interpreter (`native/strops.rs`) | oracle equality |
| Concatenation assignment targets | split by V3Width | stored most-significant first with the interpreter's truncation | oracle equality |
| `$finish` inside an initialiser | halts at once | the function returns the placeholder after the kernel's finish request, never observed | the interpreter ends the initialiser with no value |
| Package-variable event waits | n/a | not notified (same as the interpreter) | oracle behaviour |
| `with`-clause array methods | supported | Unsupported (hybrid fallback) | not ported yet |
| Remaining unsupported shapes | n/a | listed and ranked in `docs/native-gaps.tsv`; those designs fall back to the hybrid generator in `rust_run.rs` | see the lane report |
| Compile time | n/a | `t_clang_constructor_limit` makes rustc run for more than 26 minutes at 13.7 GB (one huge generated function); killed by hand in the baseline regress | generated functions are not split |
| `$readmem` into an associative array | `VL_READMEM_N` for `VlAssocArray` | `memio::readmem(.., assoc = true)`: lsb 0, no bounds check, elements stored through `dynv::key_step` | oracle equality |
| `$readmem` x/z digits | four-state cells keep them | stored as scanned into two-state elements | same as the interpreter |
| `$test$plusargs` / `$value$plusargs` | `VL_VALUEPLUSARGS_IN*` | read `ctx.command_args` (`native/scanio.rs`) | oracle equality |
| `always @(change)` blocks in a single-definition design | fire once at time 0 (5.053), only on a change (master, #8911) | armed at spawn like the interpreter; a static level unit records its terms on its first call and runs on a later change | LRM 9.4.2 (the `Kernel.time0` wake was removed) |
| Processes with index values in their explicit event list (carc-opt) | n/a | `sens_pinned` leaves the body unoptimised: the `EventExpr` index `ValueId`s live outside the body and DCE renumbered them | avoids `cannot find value vN` in the arming function (XuanTie-E902) |
| Computed constant event-list indices | n/a | the arming function evaluates only constant arithmetic (as `prefill_consts`); non-constant indices fail like the interpreter ("expected a bit vector, found Void") | oracle equality |

## DPI on the static schedule (lane v2-dpifast, `docs/dpi.md`)

* A non-`context` import is treated as a side-effecting call (ordered like `$display`), so a
  combinational unit that calls one stays dynamic (`SideEffectsInComb`) rather than being
  inlined as Verilator does; `pure` imports are expressions and are not affected.
* `context` imports are static only when every export is a plain two-state function of the top
  definition (<= 128 bit, no `ref`, no system call); otherwise the units that call them stay
  dynamic (`DynReason::Dpi`).
* An export that blocks-writes a variable another unit reads makes both units dynamic
  (`BlockingRace`), as an inline blocking write in a clocked process does.

## Front-end lint parity (lane v2-lint)
- **Slang-only errors accepted** (`ACCEPTED_ERRORS`, `crates/carc-front/src/routing_table.rs`): 26
  slang errors that the reference accepts are dropped globally (e.g. `TimeScaleFirstInScope`,
  `EnumValueSizeMismatch`, `ObjectTooLarge`, `BadIntegerCast`, `Delay3NotAllowed`). Carcilator is
  therefore more lenient than the LRM here, on purpose, to accept the same inputs as Verilator.
- **LATCH** (`crates/carc-lint/src/latch.rs`): Verilator's "never latches" exemption
  (V3Case.cpp:1198-1220, V3Active.cpp:359-366) is approximated per block, not per variable (the `unique if` rule alone is per variable, `chain_assigns`);
  `unique` case exhaustive over an enum and table/decoder lowerings are not modelled.
- **MULTIDRIVEN** (`slang_quirks.rs`): slang's "multiple always" error is filtered with textual
  heuristics for hierarchical-reference writes, `lint_off MULTIDRIVEN` at the declaration, and
  `initial` writes of a select. Verilator's DFG-based "Bit [n] ... multiple combinational
  drivers" is not implemented (slang text is passed through).
- **COVERIGN** (`covergroup_lints.rs`): text based; only option / transition-bin / `iff` /
  `distribute_first` forms; non-constant `auto_bin_max`, cover-sequence `or` and FSM coverage are not covered.

## Native generator build details (lane v2-native)

* Concatenation assignment targets may be array, queue or associative-array elements: the native
  generator stores each part through the same place machinery as a plain assignment (no Verilator
  equivalent needed; semantics follow the oracle, LRM 10.10).
* The generated top binary has a per-workspace unique name (hash of the output directory) instead of
  `n_top`/`g_top`; Verilator has no analogue (its binary is `V<top>` in `--Mdir`).
* Port names that are Rust keywords (`in`, `type`, `ref`, ...) get a trailing `_` in the `V<top>`
  model struct field names.
* A static `always @(list)` that writes one of its own sensitivity variables re-triggers itself
  (`carc-interp` `sched.rs` `arm_explicit`): the re-arm compares against the term values taken at
  the start of the activation (`Kernel::rearm`). The static fast path (`fast.rs`) has no such
  snapshot, so those processes use the general emitter (design.rs `self_retrigger`).
* `$finish`/`$stop` inside a loop of a process body ends that process at once (Verilator's loops
  test `gotFinish`; `sched.rs` `on_cycle`, t_while_finish). Only the process's own block cycle is
  checked, not callee frames. After `$finish` an `always` process ends instead of restarting
  (`sched.rs`, `ProcKindX::Always if self.finish.is_some()`; t_timing_finish2).
* Combinational processes run in the kernel's comb region ahead of `initial` blocks, and the first
  `run`/`eval_timed` evaluates the static units before them (`V3Sched.cpp` `createSettle`).
* Known gaps in the native generator (tests the interpreter passes but native does not):
  - `always_comb` whose implicit read set shrinks when the optimizer folds a dead branch
    (t_unopt_array, _csplit, _typedef): the interpreter takes the read set from the unoptimised
    body, so the other generate-loop blocks wake on `in`; native takes it after folding.
  - `supply0`/`supply1` nets of a module that has instances in the static partition read as 0
    (t_inst_sv) and `assign #d` through a function in the static partition (t_timing_intra_assign_func):
    both in `stat.rs`/`fast.rs`, owned by lane v2-static-hier.
  - Estimated size limits: generated functions are not split, so XuanTie-E902 and VeeR-EL2 compile
    only with more than 150 GB of rustc memory.

## Static hierarchy by inlining (lane v2-static-hier)

* Verilator inlines a module when it is small or used once (`V3Inline.cpp` `INLINE_MODS_SMALLER = 100`,
  `InlineMarkVisitor`); Carcilator inlines every instance, but only when the per-Definition static
  plan refuses the hierarchy, and falls back to the kernel hierarchy emitter if the inlined design
  cannot be emitted. Behaviour is the interpreter's (`flatten` is tested equal to it on random
  hierarchies), so no LRM difference.
* `%m` of an inlined instance prints `<top>.<instance path>` exactly as the interpreter does.
* A clocked process that writes a register with a blocking assignment while a process of another
  instance reads it at the same edge is a race (LRM 4.7). Inlined onto the static schedule, the
  order is Verilator's (the writer's instance first in this case), not the interpreter's; with
  inlining off (`GenOptions::inline_hier = false`, `hier.rs`) it is the interpreter's. The random
  hierarchy test therefore writes such registers only through a nonblocking assignment.
* Flattening is skipped when the flat design is neither static nor small; those hierarchies use the
  grouped per-Definition kernel emitter. A level-sensitive process runs once at the first
  evaluation and then on a change of its event terms, as Verilator does (5.032 checked).
* `$fdisplay(32'h8000_0001, ...)` (the file-descriptor spelling of stdout) writes to stdout in the
  native static path (`Context::fwrite`, a port of `VL_FWRITEF`/`fdWrite`); the interpreter's `emit`
  does not treat that value as stdout. The native behaviour is Verilator's; the test avoids the case.
* Unpacked arrays of two-state elements up to 128 bits are `Vec` fields of the static world
  (non-blocking element writes are queued and applied at the commit, an index outside the range
  drops the write and reads 0). `$readmemh/b` fills such an array through `Context::readmem`
  (a port of `VL_READMEM_N`) in Verilator's row order for multi-dimensional arrays.
* VeeR-EH1:default does not reach a native static schedule in this lane. `CARC_DYN_LOG=1` lists
  every process the flat plan keeps dynamic with its schedule reason: of 12865 dynamic processes
  ~7400 `ReadsDynamic`, ~3900 `FeedsDynamic` (the closure over the others), 1449
  `GeneratedClockReadsComb` (flops on gated clocks that read combinational values), 133
  `LatchGlitch`, plus a stimulus `initial`. The two roots that matter are the gated-clock and
  latch rules of `carc-schedule/src/build.rs`; relaxing them needs an equivalence argument against
  the interpreter's delta order (a gated clock derived from `clk & en_latched` samples values that
  other flops of the same instant update by NBA), which this lane did not attempt. The design runs
  through the hybrid; the "combinational process reading a package or class member" refusal of the
  kernel emitter is a second, independent gap.
* Example:kind / Example:loud (a `string` variable written by `$value$plusargs` and a DPI string
  function, printed with `%s` from a clocked block) are native but not on the static schedule:
  they run on the event kernel (about 190 k cycles/s). Making them static needs, in order:
  `dpi_static_ok` (carc-analyze) accepting string arguments and results, a `Vec<u8>` world field
  for string variables with `design.rs` initialisers writing it, string values in `fast.rs`
  (`Read`/`Const::Str`/`Write`, `%s` operands, `$value$plusargs` into a string through
  `Context::value_plusargs_str`) and the C marshalling of `const char*` in the static DPI calls.
  Not done in this lane; `CARC_DYN_LOG=1` shows the chain (`Dpi` on the initial, `ReadsDynamic` on
  the clocked block).

## VPI (native `--vpi`)

See `docs/vpi.md`. Departures: tests with `--exe` and their own C++ `main()` are rejected
(`only --binary and --lint-only`); variables are registered for single-instance kernel-path designs only; no
force/release, struct members, native VCD tracing or `--protect-ids` name hashing.

## Concurrent assertions (SVA, `carc-elab` `sva*.rs`, `assertion.rs`)

Design: a sequence is an NFA whose live threads are kept as one bit vector per node, indexed by
the age of the attempt that owns the thread (`crates/carc-elab/src/sva.rs` module doc). Bounded
sequences (length `L`) use `L + 1` bit vectors and are exact per attempt; unbounded ones
(`[*]`, `##[1:$]`, `[->n]`, `until`, unranged `always`) merge attempts and can only report a failure
when a required step fails. Fixed delays (`##N`) and runs of a boolean entered at a fixed age
are a ring of `N` bits and one loop node, so `##1024` and `a[*1025]` cost O(1) vector operations.

* **Ranges and repetition counts are read from syntax.** slang's `AssertionExpr` folds `##[m:n]`
  and `[*m:n]`/`[->n]`/`[=n]` into data the Rust bindings do not expose; `sva_ast.rs` re-reads them
  from the syntax tree and evaluates integer literals, parameters of the instance, actual
  arguments of the enclosing named sequence/property, and `+ - * / %` over them. A bound outside
  that set is reported as unsupported. Requested binding: `SequenceRange` for delays and
  repetitions.
* **An attempt over a range is rejected when its last endpoint has passed** (not when its last
  thread dies), as Verilator's delay ring does (`t_property_range_ring`).
* **`disable iff` reads current values** (IEEE 1800-2023 16.12), not the preponed samples; the
  clock-gating `iff` of an event (`@(posedge clk iff en)`) reads the sample.
* **`cover sequence` counts every match of every attempt**; other directives run one pass
  action per passing attempt and, for an implication, one fail action per tick (Verilator).
* Composite operators (`and`, `intersect`, `within`, `throughout`, `first_match`) run their
  operands as sub-matchers seeded by the age vector reaching the operator. This is exact for a
  prefix of fixed length and merges attempts of one age behind a variable-length prefix.
* **Code size does not depend on delay length.** A delay of two ticks or more is a ring (one bit
  per tick) when every thread has the same age at its start, else a level matrix (`hi` levels of
  `w` age bits in one vector); a run of a boolean `b[*lo:hi]` is a count register (unbounded
  sequences) or a level matrix (unknown entry age). Large matrices are constants of `hi * w`
  bits (`t_assert_seq_event_overflow`: 1.6 MB of generated source, 35 s to run 600 ticks).
  A matrix box does not honour `first_match`'s kill of the attempt's later matches (lane v9-lrm16:
  `first_match` of a sequence that waits without a bound is rewritten to its first occurrence,
  `sva_ast.rs first_norm`: `b[->n:m]`, `b[=n:m]`, `b[*n:m]`, `x ##[k:$] b`; other unbounded
  shapes are an explicit `%Error-UNSUPPORTED`, not a wrong count).
* **An attempt that never reached a range fails at once; one inside a range waits for its last
  endpoint** (V3AssertNfa keeps the thread in a ring). A `throughout` guard that fails kills the
  threads in flight and the attempt fails then (`t_property_sexpr_range_delay`,
  `t_sequence_sexpr_throughout` tests 1-4).
* **Strong `s_always [m:n]` and `s_until(_with)` report once at the end of the simulation**
  (a `final` process; V3AssertNfa.cpp:2865-2898) when attempts are still open: for `s_always`
  the ages `m..n-1` (age 0 too when `m == 1`). `--no-stop-fail` is honoured by assertion
  failures; a `$stop` inside a `final` block aborts the remaining `final` blocks.
* **Sequence events**: `@seq` waits on a hidden event triggered by a process that matches the
  sequence at its clock (every match of every attempt, one trigger per tick).
* **Constructs Verilator rejects as unsupported are accepted**: a sequence antecedent of
  followed-by (`(a ##1 b) #-# c`), followed-by under `iff`/`implies`, and `intersect` of
  variable-length operands with internal structure (IEEE 1800-2023 16.12.9, 16.9.6). The
  regress tests that expect Verilator's UNSUPPORTED text (`t_prop_followed_by_bad`,
  `t_sequence_intersect_range_unsup`) therefore fail.
* **Local variables** (lane v4-sva3): a match item `(s, x = e)` or a declaration initializer binds `x`
  at one fixed age of the attempt; a read `K` ticks later is the right-hand side as sampled `K` ticks
  ago, a chain of state variables in the assertion (Verilator substitutes `$past(rhs, K)`,
  V3AssertNfa `substituteMatchItemRef`). The right-hand side is evaluated once per tick, so
  `x = $urandom()` is read consistently. A read at an age that differs between threads (behind a range
  delay, repetition range or composite operator) is reported as unsupported, as Verilator does.
  Declaration initializers follow the LRM (set at the start of every attempt); Verilator's behaves as
  a one-time static initialization in `t_property_local_var*`-style cases.
* **Global clocking**: `@($global_clock)`, `$past_gclk`, `$rose_gclk`, `$fell_gclk`, `$stable_gclk`,
  `$changed_gclk` look one global tick back (a `$past` chain on the global clock); `$future_gclk`,
  `$rising_gclk`, `$falling_gclk`, `$steady_gclk`, `$changing_gclk` read the next tick, so the
  expression is evaluated one tick late and its other variables read the previous tick, from a chain
  that starts at zero (V3Assert `AssertDeFutureVisitor`). slang types `$past_gclk`/`$future_gclk` as
  one bit: correct on one-bit operands only. `$rose(x, $global_clock)` is rejected by slang itself.
* **Cover actions**: a `cover property/sequence` (and immediate `cover`) pass action runs by default (LRM
  16.14.3); under `--verilator-compat` only with `--coverage-user` or `--coverage` (`--cover-actions`
  selects it alone), because without them Verilator deletes the directive. `cover property`
  runs its action once per tick, `cover sequence` once per match.
* **Pass/fail actions**: the pass action runs once per tick that has a match (not once per matching
  attempt); a tick with several failing attempts runs `{pass if matched; fail}` once per failing
  attempt (V3AssertNfa `attachActionHandlers`); `not` of an operand with n failing attempts replays
  its fail handler n times.
* **`s_eventually p`** (unranged) reports attempts still waiting at the end of the simulation with
  the `else` action; the emitted main stops advancing time after `$finish`, so the report carries the
  finish time. `s_always`/`s_until` print the standard message there (golden of
  `t_prop_s_always_eos_count`).
* Not done: `.triggered`/`.matched` on a sequence (Verilator rejects `s.triggered`), asynchronous
  `disable iff` between ticks (`t_assert_disable_iff_async`), the ordering of an assertion's tick
  against other processes of the same time step (`t_property_if_else`, `t_property_pexpr`,
  `t_property_nfa_stop_error_limit*`: Verilator runs a reader before the writer of the variable, the
  interpreter and static schedule do not), `default disable iff` (not exposed by the bindings),
  property-level `and`/`or` between attempts of different ages (merged), multi-clocked
  properties (`expect` is implemented, lane v9-lrm16: `assertion.rs expect_stmt`). See `docs/sva-triage.md` for every failing SVA test by cause. Tests that encode
  Verilator's own counts for ambiguous multi-match cases (`t_assert_nonconsec_rep`,
  `t_sequence_within`, `t_property_abort_implication`, ...) differ from the LRM counts computed
  by the in-tree behavioural models.

## Static/dynamic boundary (lane v3-perf2, `docs/perf-dynamic.md`)

The native schedule runs static units around the event kernel (`SchedOptions::boundary`, off with
`CARC_NO_BOUNDARY=1`; the interpreter keeps the exact order). Divergences, none of which a
race-free design can observe, are listed in `docs/perf-dynamic.md` section 7: a static clocked unit
prints after a dynamic process woken by the same event, a dynamic waiter does not see a glitch of
a static combinational output, and a thread that writes a static input sees the old combinational
output until it suspends.

## Functional coverage (lane v4-cover2, `docs/cover-triage.md`)

* **NBA seen by `sample()`**: Verilator elides the nonblocking assignment of a variable that is
  read only by a covergroup, so `sample()` in the writing block sees the new value
  (`t_covergroup_negative_ranges`, `param_bins`); Carcilator samples the old value, as the LRM
  and `t_covergroup_sample_order` say.
* **Clocked covergroups** sample from one process per covergroup type of the module that built
  the instances (`OWNER`/`NEXT` in `cov.rs`), not from a thread per instance. Covergroups of
  classes with a clocking event are not sampled (a class constructor cannot suspend in native
  code).
* **`with (item ...)`** bin filters are not implemented; bins using them are built without the
  filter.
* **Type names** follow `V3AstNodes.cpp` (`dtypeName*`) for modules, classes, packages and
  generate blocks; `$typename` of a class gives Verilator's spelling (`class $unit::Foo#(..)
  extends class ...`), not slang's. Aggregate/real/null parameter values of classes are only
  partly spelled as Verilator does (`t_typename_class`).
* **Wildcard patterns** keep their own width and signing (extension by the pattern's signing).

## Random reset and same-tick order (lane v6-xorder)

* **`--x-assign unique`** (the regression driver always passes it) turns every literal with X bits
  of a module into a variable `__Vxrand___N` (counted per module in lowering order, not exactly
  Verilator's visiting order) that starts at `rng(seed ^ H(scope) ^ H(name))`, `H` =
  `VL_MURMUR64_HASH`. Class code and `wild` operands (case items, `===`, `inside` items) keep the
  plain replacement, as `V3Unknown` does. Package code keeps the plain replacement too (its value
  is 0, not random).
* **`--x-initial unique`** randomises ordinary variables only when it is given on the command
  line. Verilator's default is `unique`, but doing so for every design would give every static
  variable a reset body and keep the static partition from taking it; with the option explicit
  (all `t_x_rand_*` tests) every two-state static variable that has no initialiser starts at 0,
  all ones or a random value as `+verilator+rand+reset+N` says. Not randomised: ports, nets,
  enums, unpacked arrays and structs, four-state variables, `__V*` helpers.
* **Scopes**: Verilator flattens every module into its parent unless it is marked
  `/*verilator no_inline_module*/` (or is large, public, ...). Only the pragma is honoured, so
  the scope of a variable (`H(scope)`) can differ from Verilator's for a big module that Verilator
  refuses to inline.
* **`initial` order across instances** (`Design::vl_order`, found by running the reference and
  reading `V3Inline.cpp`/`V3GraphAlg.cpp`): V3Inline appends each inlined child's logic after the
  parent's own, bottom up over the module graph sorted by `(rank, fanout)`; a parent's own
  `initial` blocks therefore run first, then its inlined children from the largest sub-hierarchy
  (fanout: module instance counts below it) to the smallest and, among equals, last-declared first,
  each expanded the same way; `no_inline` scopes (pragma, a module holding a class, interfaces)
  follow in cell order. Only `initial` blocks follow this order. Triggered `always` blocks of
  different instances still use the interpreter's older "last defined first" rule, which differs
  from the reference (`always @(posedge clk)` in two inlined children, `o3` in the lane notes).
* **Combinational processes report a net change (not a divergence from Verilator)**
  (native kernel, `Kernel::defer_notes`): an event-driven `always_comb` / `always @*` / continuous
  assignment tells its readers about a cell once, when the process ends, with the final value; a
  store that is overwritten back to the starting value in the same run (`y = 0; if (c) y = 1;`,
  `y` already 1) wakes nobody. Verilator behaves the same way: it never wakes a reader on a
  write, it compares the trigger expression's current value with the value saved at the previous
  evaluation (`V3SenExprBuilder.h`: the `m_prev` / `m_curr` "previous value" temporaries
  `__Vtrigprevexpr*`, change = `curr != prev`), so a transient the process overwrites before it
  ends is invisible. Reading one event per store out of the LRM instead lets two such blocks that
  feed each other wake each other forever (BlackParrot `bp_cce_fsm` and `bsg_cache`). The flush
  runs with the process still marked as running, so its own stores update the terms it waits on
  without waking it (the persistent-waiter rule of `Kernel::subscribe_persistent`). The CIR
  interpreter's event mode still wakes per store (the scheduled interpreter keeps the glitching
  units dynamic too, and BlackParrot does not loop there): that is the interpreter's divergence
  from Verilator, not the native kernel's.
* **Edges the time-0 settle makes (native only, matches Verilator's variables, not its inlining)**:
  Verilator initialises each trigger term's `__Vtrigprevexpr` temporary in the static
  initialisation, before the settle region (`V3SenExprBuilder.h` `m_inits`; the posedge of a net
  that continuous logic drives from 0 to 1 therefore fires in the first act iteration, after the
  `initial` blocks of time 0). Native does the same for a net whose `posedge`/`negedge`/change
  terms are two or more (`bsg_nonsynth_reset_gen`'s `async_reset_o`: BlackParrot prints the "0->1"
  banner), samples the settled value for a net with a lone term (Verilator inlines it into the
  trigger: measured with 5.053, `@(posedge w)` alone prints no time-0 edge, with `@(negedge w)`
  next to it it does), and (before lane v9-t0e) treated a net only constants drive as its initial value (no edge; see the next bullet for the
  four-state default). The
  heuristic counts terms, not Verilator's gate-inlining decisions, so a net it keeps as a
  variable for another reason (several readers) can still differ. The CIR interpreter fires none
  of these edges.

* **Time-0 edge of a net that settles to a constant (lane v9-t0e, four-state default)**: IEEE 1800-2023 6.6 gives a net the
  value z, 4.9.1 evaluates every continuous assignment once at time 0 to propagate constant values, and 9.4.2 Table 9-2 makes
  z -> 0 and x -> 0 a negedge, z -> 1 and x -> 1 a posedge; 4.7 does not order that update against the start of the `always`
  blocks waiting on the net, so both outcomes are legal. Carcilator picks "the block was armed first": in the four-state default
  (not `--two-state`, not `--x-initial 0`; `--verilator-compat` selects the two-state model) every `posedge`/`negedge` term of an
  `always @(...)` armed at time 0 that watches a whole net which is *proven* to settle to a known constant (continuous
  assignments, gate primitives, gate-cell and port connections, evaluated with the operator evaluator through nets that are
  themselves proven; `carc_interp::t0const`) sees that edge once, after the `initial` blocks of time 0 (the `dfr` second
  evaluation in native static units, one wake after the first settle in the interpreter and the event kernel): `negedge` of a
  net that settles to 0, `posedge` of one that settles to 1. NVDLA's RAM wrappers tie an async clear to 0 through
  `NV_BLKBOX_SRC0_X` + `AN2D4PO4` and need exactly this (`docs/spikes/v9-nvp.md`, `docs/spikes/v9-t0e.md`). Not changed: change
  terms (`@(x)`), variables with an initialiser (6.8: initialised before any process starts), nets with a non-constant driver, a
  net seen through a part select, `iff`-guarded terms in the event kernel, `inout`/`ref`/interface aliases, `wand`/`supply`/
  `trireg`/user nettypes, `public` storage. Verilator is two-state (the net starts at its value, no edge); iverilog delivers
  the edge for the gate-instance shape but not for a plain `assign`; VCS-style flows rely on it. **`CARC_NO_T0_CONST_EDGE=1`**
  (interpreter and generator) turns it off; `--x-initial-edge` (every sensitivity fires once) still exists and subsumes it.
  Tests: `xspec` `time0_edge_*`, `no_time0_edge_*`.

## Random stability, array ordering and coverage routines (lane v8-svt)

* **`sort`/`rsort ... with (key)` compares signed keys by value** (IEEE 1800-2023 7.12.2). Verilator 5.053
  orders a `byte` queue `'{3, -2, 1, -5}` by `sort with (item)` as `1,3,-5,-2` (an unsigned compare);
  `tests/sem/sort_with.sv` pins the LRM order `-5,-2,1,3`. Equal keys keep their relative order (a stable sort,
  as Verilator's `std::stable_sort`).
* **The per-object RNG is seeded at its first use** (IEEE 1800-2023 18.14.3 says at construction). A class
  object carries a hidden `__Vm_rng` string property (its `get_randstate` text, empty = unseeded) in every
  base-most class; `srandom`, `get_randstate` and `set_randstate` act on it, and an unseeded state takes two
  draws of the thread RNG when it is first read. Verilator draws at construction (`VlRNG()`); the values of
  `$urandom` seen after creating objects therefore differ by where those two draws fall, only in designs that
  call these methods. `CARC_NO_CLASS_RNG=1` leaves the property out. `get_randstate` text and the
  `set_randstate` warning for a foreign string are Verilator's (`VlRNG::get_randstate`).
* **All processes share the thread RNG** (`process::srandom/get_randstate/set_randstate`, IEEE 1800-2023
  18.13.3-18.13.5, 18.14.2). They read, restore and reseed the one RNG that `$urandom` draws from. Verilator
  keeps one `VlRNG` per `VlProcess` and seeds a forked child from its parent's; a design whose processes
  interleave `$urandom` draws sees a different split of the stream. Save/restore of the state around a draw
  (the UVM pattern) replays exactly.
* **The `$coverage_*` routines report that nothing can be queried** (IEEE 1800-2023 20.14, 40.3): the
  queries and `$coverage_save` return `SV_COV_NOCOV` (0), `$coverage_merge` of a database that does not exist
  `SV_COV_ERROR` (-1), `$get_coverage` 0.0, and `$set_coverage_db_name`/`$load_coverage_db` do nothing.
  Verilator rejects the calls.

## Constrained randomization and dynamic streaming (lane v8-rand)

* **The solver is embedded, Verilator's is z3.** Verilator hands every `randomize()` to an SMT solver over a
  pipe and does not run it at all without `z3`/`cvc5` (`ok = 0`, nothing assigned, the tests skip). Carcilator
  solves in `carcilator-rt/src/solve.rs` (finite-domain propagation + randomized search, see
  `docs/spikes/v8-rand.md`), so a seed gives different values than Verilator-with-z3 and the distribution over
  the solutions is not the SMT solver's: a variable is drawn uniformly from its propagated domain (weighted by
  `dist`), in `solve ... before` order, randc first, then the smallest domain. The result always satisfies
  every hard constraint (the leaf check evaluates each exactly); the probabilities do not claim to be uniform
  over the solution set (IEEE 1800-2023 18.5.9 asks for that only when no `solve before` is given).
* **`t_randomize_bbox` flips.** The test lints `t_randomize.v` with `--bbox-unsup` and expects the lint to
  fail because Verilator cannot randomize; Carcilator can, so the lint passes.
* **Unsatisfiable system**: `randomize()` returns 0 and leaves every variable (and the randc history)
  unchanged. The `%Warning-UNSATCONSTR` lines name a *minimal* set of constraint blocks (deletion based, the
  later blocks are tried for removal first so earlier blocks stay in the core); z3 names the core it happens to
  find. The text is Verilator's: `file:line: Unsatisfied constraint: '<block text>'`, for an inline `with` the
  source line of the call. `+verilator+wno+unsatconstr+1` silences it. The line of a multi-line block is the
  line of its first constraint expression.
* **Dynamic arrays and queues**: the size is random only when a constraint mentions `size()` (an unconstrained
  array keeps its length, only its elements are drawn), at most 4096 elements; the size is chosen first from
  the constraints that name no element (as if `solve size before elements`), and drawn again (8 times) when the
  elements then have no solution. Only arrays of integral elements up to 120 bits; unpacked struct, associative
  array and class-handle-array members are not randomized (a run-time `%Warning: randomize(): rand member(s) ...
  are not randomized` says so) and a constraint over them is dropped with a warning when it belongs to a class
  (an inline `with` that needs one is a build error). Dynamic arrays inside fixed arrays, and `randc` arrays are
  not supported. A rand variable wider than 120 bits is drawn bit by bit and cannot appear in a constraint.
* **`rand` class-handle members** are randomized after their owner, each by its own constraints (a call of
  its virtual `randomize`); constraints of the owner that mention the member's variables see the values from
  before the call (no global constraint solving across objects).
* **Constraints with function calls over random variables** (the function runs after its arguments are
  solved, 18.5.12) are not translated; a call whose arguments hold no random variable is evaluated before the
  solve and passed in as a constant.
* **`randc`**: one history per object and variable (a hidden `__Vm_rc` string), capped at 65536 values; a cycle
  restarts when the constraints leave no unused value (then the first value of the new cycle is drawn from the
  constrained domain).
* **Streaming**: a stream with a dynamically sized operand, or assigned to a queue/dynamic array, is a run-time
  bit string (`carcilator-rt/src/stream.rs`); an unpack into a queue or dynamic array takes `ceil(bits / w)`
  elements and pads the last one with zeros on the right. Verilator right-aligns the partial last element of a
  queue of wide elements (`t_stream_queue` line 299: `{>>{1'b0, ...}}`); the LRM (11.4.14.3) does not say.
  `with` array slices in a stream are not supported.
* **Hidden class members**: a design in which any class declares `rand`/`randc`, a constraint or
  `pre_/post_randomize` gets three hidden string properties in every base-most class (`__Vm_rc`, `__Vm_rm`,
  `__Vm_cm`: randc history, `rand_mode` and `constraint_mode` bits) and a virtual method `__Vm_randomize` in
  every class that randomizes something (and in every base-most class). `CARC_NO_RANDOMIZE=1` removes all of it
  and restores the "Unsupported" error; `CARC_NO_DYN_STREAM=1` does the same for dynamic streaming.

## Non-blocking assignment in a combinational process (lane v8-bp2)

* **`always_latch` / `always_comb` with `<=` is committed in the NBA region.** BlackParrot's half-cycle
  latches (`bsg_dlatch`: `always_latch if (clk_i) data_r <= data_i;`, enable `~clk`) feed flops clocked on
  the very edge that opens the latch. IEEE 1800-2023 4.5/4.6: the flop and the latch run in the Active
  region of the edge and the latch's `<=` takes effect in the NBA region, so the flop samples the value from
  before the edge. Verilator runs the `<=` of a combinational process as a blocking assignment
  (`%Warning-COMBDLY: ... This will be executed as a blocking assignment '='`) and the flop sees the new
  value, one cycle early. Carcilator (native and `--interp`) follows the LRM. Reduced test:
  `crates/carc-codegen-native/tests/sv/latch_nba_flop.sv` (Carcilator `q=0,1,2`, Verilator `q=1,2,3`).
  Consequence on BlackParrot 1x1 (`bsg_dlatch` in `bp_core_lite`): the data-cache command path arrives one
  cycle later than in Verilator, so the run is 59 cycles longer on `hello` (5481 vs 5422) and `cmark`
  prints `Total ticks` 2604809 against Verilator's 2604802 (cycle count 2725898 vs 2725467); with
  `bsg_dlatch` rewritten as `always @(clk_i or data_i)` (which Verilator simulates with the LRM's NBA) the
  Verilator `hello` run is 5481 cycles with an identical probe trace and the Verilator `cmark` run is
  2725898 cycles with `Total ticks : 2604809`, both equal to Carcilator.
* **`--comb-nba-blocking` (lane v8-compat, opt-in).** `--comb-nba-blocking` or `CARC_COMB_NBA_BLOCKING=1` makes
  every `<=` without intra-assignment delay in an `always_comb`, `always_latch` or `always @*` execute as a
  blocking assignment, as Verilator does, and prints one `%Warning-COMBDLY` per affected process (module and
  process index). It rewrites the elaborated design (`crates/carcilator/src/comb_nba.rs`), so the interpreter, the
  hybrid and the native generator agree. Not rewritten: `always @(a or b)` with an explicit list (clocked for
  Verilator as well), `final` blocks, delayed writes, and `<=` inside functions a combinational process calls.
  The default stays the LRM. With the flag BlackParrot 1x1 `hello`/`cmark`/`dhry` print the same stdout as
  Verilator (the `Total ticks` lines and the cycle counts agree); the RTLMeter harness enables it with
  `COMB_NBA_BLOCKING=blackparrot|all|none` (default none). Test: `crates/carcilator/tests/comb_nba_blocking.rs`
  (BlackParrot's posedge flop -> `~clk` NBA latch -> flop, output equal to the reference Verilator's).

## Verilator deviates from the LRM, Carcilator follows the LRM (lane v8-vtri triage)

Each row below is a Verilator `test_regress` test whose expected output contradicts a sentence of IEEE 1800-2023, checked
against the LRM text (see `docs/lrm/verilator-regress-triage.md`). Carcilator fails these tests on purpose.

* **Partially out-of-range part-select write** (`t_select_plus`, 11.5.1): "Part-selects that are partially out of range shall, when written, only affect the bits that are in range". The test expects Verilator's value.
* **String literal into a byte array** (`t_string_byte`, 5.9): "If the size differs, it is left justified"; Verilator right-justifies.
* **NBA before `sample()` in one block** (`t_covergroup_negative_ranges`, `t_covergroup_param_bins`, 4.4.2.4): a nonblocking update happens in the NBA region, after the Active-region `sample()`; the tests expect the new value.
* **Non-edge event at time 0** (`t_interface_virtual_controlflow`, `_sched_act`, `_sched_ico`, `_sched_nba`, `_timing`, 9.4.2): "A non-edge implicit event shall be detected on any change in the value of the expression"; an uninitialised four-state variable does not change at time 0, Verilator fires an initial trigger.
* **Program subroutine called from a module** (`t_timescale_nobackwards`, 24.3): "Calling program subroutines from within design modules is illegal and shall result in an error".
* **UDP output not first** (`t_trace_primitive_cc_vcd`/`_fst`/`_saif`, 29.3): "The output port shall be the first port in the port list".
* **`fork ... join` / `join_any` in a function** (`t_lint_functimectl_bad`, 13.4.4): only statements that do not block are allowed in a function; Verilator accepts the blocking forms.
* **Release of a variable driven by `always_comb`** (`t_clocked_release_combo`, 10.6.2): the variable "shall maintain its current value until the next procedural assignment"; Verilator reverts it.
* **Event triggered state** (`t_event_class_fire`, 15.5.3): `triggered` "persists throughout the time step"; the test expects Verilator's bug #8303 behaviour.
* **Unresolved forward typedef** (`t_randomize_srandom_class_dep`, `t_uvm_dpi_v2020_3_1`, `_3_2`, 6.18): "shall be resolved within the same local scope"; Verilator accepts a `typedef class` that is never defined.
* **Aggregate in an event expression** (`t_timing_intra_assign`, `_nolocalize`, 9.4.2): "Event expressions shall return singular values"; `@val` on an unpacked array is rejected by slang and accepted by Verilator.

## Where Carcilator departs from the LRM on purpose (lane v8-fhier)

* **Procedural `assign` is a plain store** (10.6.1): the LRM says an active procedural continuous assignment overrides later procedural writes to the variable. Carcilator makes `assign v = e;` follow `e` (and yield to a `force`, which restores it on `release`), but a later `v = x;` is not ignored. Reason: in `t_assign_dff` the same clock edge that changes `clear`/`preset` also runs the clocked `q = d`; the test passes only if that write runs after the `always @(clear or preset)` process has executed `deassign`, an order the LRM leaves open (both are active events of one time step) and this scheduler does not produce (the clocked write runs first and, with a true override, is ignored, so `q` is still 0 at the next edge's check). With a plain store the write lands and the test passes. A scheduler that ran a process woken by a blocking write before the other already-ready processes would allow the LRM-exact override. `force` does override writes. See `crates/carc-elab/src/force.rs`.
* **Partial `release`** (10.6.2): a variable forced in several constant parts with different right-hand sides ends only the part a `release` names; a whole-variable force/release ends all of them.
* **Immediate update after an operand write** (`t_force_assign`): `assign r = a; a = 1; if (r != 1)` in the same time step with no delay fails here (and in any simulator that runs the continuous update as a separate process); the LRM does not require the update to happen before the process continues.

## Random stability (lane v8-frand4, IEEE 1800-2023 18.14)

| Where | Verilator | Carcilator default | Why |
|---|---|---|---|
| Random number streams | One global `vl_thread_rng` shared by every process: an extra `$urandom` in one `initial` block changes every later draw of every other block. A class object's RNG is seeded at its first use. | Every process owns an RNG (18.14.1): a static process, and a class object made by a variable initializer, takes the next value of the initialization RNG of its instance (18.14.1): a key from the instance's hierarchical path and the ordinal of the process or initializer object in declaration order, mixed with the default seed (the default seed is implementation-defined, and a per-path stream keeps instances of one module from drawing identical numbers), so blank lines, comments and processes, objects or instances added at the end move no earlier draw, a `fork` branch from its parent's RNG when it is created (18.14.2), an object's RNG from the creating process's RNG at `new` (18.14.3). `process::srandom/get_randstate/set_randstate` act on the running process. | 18.14: "Each thread shall have its own independent RNG"; adding a draw in one process must not change what another sees. **`--legacy-random-stream`** (both engines) restores the single global stream and the first-use object seeding; RTLMeter's Caliptra expectations and `crates/carc-elab/tests/randinit.rs` (Verilator's `x_rand_stability` goldens) need it. |

Static units of the native schedule that draw numbers run as their process (a guard selects the process's RNG); a unit of a
Definition with several instances is run by the event kernel instead. Test: `crates/carcilator/tests/random_stability.rs`,
`tests/lrm/rand/stability_18_14`, `tests/lrm/rand/seed_order_18_14_1` (with `.alt.sv`).

## Process, synchronisation and program semantics (lane v8-fproc)

* **Programs (24.3, 24.7).** Program `initial` procedures and their forked descendants run in the Reactive region.
  When every `initial` procedure of a program has reached its end (checked at the end of the time step) the program
  terminates the descendant threads of those procedures (24.3: a `fork ... join_none` monitor does not keep the run
  alive; lane v9-lrm2428), and the run ends (an implicit `$finish`, silent: no `- file:line: Verilog $finish` line)
  once every program thread has ended; `$exit` ends the initial procedures and descendants of its own program. Verilator treats a program as a module. In native
  code a program thread's `<=` and `#0` use the ordinary NBA and Inactive regions (the interpreter has Re-NBA and
  Re-Inactive); the order can differ from the interpreter when a reactive thread writes with `<=`.
* **Typeless `mailbox` (15.4.9).** One mailbox keeps tag, bit vector (at most 512 bits), real, string and class-handle
  queues; a message is retrieved only into a variable of an equivalent type (width, signedness, four-state, class), else
  `try_get`/`try_peek` return -1 and `get`/`peek` print `%Error` and return -1 without removing it. A string literal
  is a `string` message. Messages of other types (unpacked aggregates, events) are rejected at elaboration.
* **`ref` arguments (13.5.2).** A `ref` (and an `event`) actual that is a variable, class property or package variable,
  or a member / fixed-array element of one, is passed by reference: the call goes to a clone of the subroutine whose
  formal is the caller's place (indices and handles evaluated at the call). Package functions and tasks called from a
  module are cloned into the calling definition the same way (v8-fproc2). An `automatic` local of a module-level
  subroutine or process that is passed to a `ref` formal lives in a one-field box object created each time its
  declaration is reached (`ClassTable::boxed`, `Lower::alloc_box`), so the callee's place is `ClassField(box, 0)`
  and the call is a clone like any other; `CARC_NO_REF_BOXES=1` turns the boxes off. Still copy-in/copy-out:
  elements of dynamic arrays / queues / associative arrays (LRM 13.5.2 outdated references: a live binding by
  index would read the wrong element after a `push_front` and lose the value an outdated reference must keep,
  `t_queue_persistence_*`), class methods (a virtual call cannot be cloned), `static` locals of processes, and
  actuals of subroutines declared in a class. `CARC_NO_REF_CLONES=1` turns the clones off.
* **`iff` guards and event expressions (9.4.2).** `@(a iff g or b iff h)`, an `iff` guard outside an `always`
  leading event, and `@(a & b)` / `@(posedge expr)` wait in a loop that compares values at wake-up. (The guard of
  the plain-signal forms is now evaluated at the event, see "Event guards and references to elements" below.)
* **`wait_order` (15.5.4)** is supported; Verilator rejects it (`t_wait_order` expects that error).
* **Delays of 2^64 - 1 ticks** (`#d` with `d = -1`, LRM 9.4.1) never expire; before they wrapped the time.

## Assertion semantics: attempts, regions, deferred reports (lane v8-fsva)

IEEE 1800-2023 is the default; the Verilator behaviour it replaces is selected by one hook,
`Cx::lrm_assertions()` (`crates/carc-elab/src/expr.rs`), which `--verilator-compat` (or `--legacy-assertions`) turns to `false`
(wired at integration v67; `ElabOptions::lrm_assertions`, default true in the library).
It gates items 1 and 2 below; the others (3, 4, 5, 6) are plain fixes with no Verilator-compatible mode.

1. **Every attempt is evaluated and reported separately (16.9, 16.14.1, 16.14.3).** Three attempts of
   `a |-> always [1:3] b` that fail at one tick run the `else` action three times, `cover property (a ##[1:4] b)`
   counts every attempt that succeeds, `a |-> (p until q)` reports each live attempt, and an unbounded
   `cover sequence` (`a ##[1:$] b`, `b[->2]`, `b[=2]`) counts every attempt's match (a multiplicity counter per
   graph node instead of one merged bit; `sva.rs` `count_req`). Verilator reports such attempts once per tick
   (`t_property_nfa_counts`, `t_property_nfa_throughout_count`, `t_property_until_implication`,
   `t_assert_consec_rep_large`: the counts differ). `first_match` over an unbounded operand and composite boxes
   still merge attempts (`c16_gen_andor::first_match-goto`).
2. **Concurrent assertions, and the `$past` chains they read, run in the Reactive region (16.14.1).** The action
   block therefore sees the values after the NBA updates of its clock edge (`$sampled()` gives the assertion's
   view), so a testbench counter read in an action block is one tick ahead of Verilator's (`t_prop_always`,
   `t_assert_always_unbounded`, `t_prop_always_wide`, `t_assert_cover`: `disable iff` and actions read the
   post-NBA value). The native kernel drains the whole Reactive queue before it commits NBAs, as the
   interpreter does.
3. **Sampled value functions take a gating expression and a clocking event (16.9.3):** `$past(e, n, gate, @clk)`
   advances its chain only at the ticks where `gate` holds; `$rose(x, @(posedge clk))`; `$past` of a four-state
   variable with no initializer starts as `x` (`--four-state` only).
4. **`disable iff` is asynchronous (16.12.14)**: a condition that pulses between two clock ticks drops the live
   attempts (a process sensitive to the condition clears the assertion's state). `default disable iff name;`
   applies to the assertions of its module when the condition is a plain, possibly negated, variable name (the
   bindings do not expose the default-disable expression; a general expression is ignored as before).
5. **Deferred assertions (16.4)** queue their report: the condition and the by-value actuals of the action call
   are evaluated when the assertion executes, and the call runs in the Reactive region (`assert final`:
   Postponed), reading `ref` actuals then. A process that resumes (re-enters its body, or returns from a wait)
   flushes its pending reports; `disable <block>` flushes those of the assertions it holds. An assertion in a
   subroutine (no process epoch) counts its reports instead of flushing them.
6. **Clocking blocks (14):** an input skew greater than zero samples a delay line that follows the signal `skew`
   time units behind (4.4.2.2: the value at the end of the time step `skew` before the clocking event);
   `output negedge x` drives at that edge; `cb.v[3:0] <= x` drives only the selected bits;
   `cb.v <= ##N x` matures N clocking events later (later issue wins at one event); `##(expr)`;
   `##0` after the clocking event continues without waiting (the wait is on the block's event variable, which
   fires in the Observed region); `default clocking name;` as a separate item.

* **`$dumpvars` without `--trace*` (lane v8-fvcd, default on).** IEEE 1800-2023 21.7.1 says `$dumpfile`, `$dumpvars`,
  `$dumpoff`, `$dumpon`, `$dumpall`, `$dumplimit` and `$dumpflush` write a four-state VCD; Verilator prints
  `-Info: ... $dumpvar ignored, as Verilated without --trace` and ignores the other tasks. Without any `--trace*`
  option Carcilator follows the LRM in both engines (`carcilator_trace::lrm`, the shared writer; levels and scope or
  variable arguments, `$dumpoff` as an x checkpoint, `x`/`z` bits with `--four-state`, vectors in shortest form,
  file default `dump.vcd`); a design that calls `$dumpvars` is built with every variable laid out (like `--trace`),
  one that does not is unchanged. The cost is compile-time and layout: a design that *contains* `$dumpvars`, even behind `if ($test$plusargs("dump"))` and never executed, is built with the `--trace` layout (every variable kept, no dead-logic pruning, no static-partition shortcuts), where Verilator pays nothing; a testbench that guards it with `ifndef VERILATOR` (RTLMeter Caliptra) is not affected. `--no-dump-lrm` (implied by `--verilator-compat`, which the regress shim passes) restores Verilator's behaviour. With
  `--trace`, `--trace-vcd`, `--trace-fst` or `--trace-saif` the Verilator-format writer is kept (two-state values,
  `$dumpvars` arguments and `$dumpoff`/`$dumpon` ignored, dump at the end of every eval, `$rootio`/model wrapper
  scopes, `--trace-*` filters). Not done: the interpreter has no writer for the `--trace*` format (tests with a C++
  main cannot run there anyway); `$scope task/function/fork`; extended VCD (`$dumpports*`, 21.7.3-21.7.4).
  Rule counts (45 rows, 41 applicable simulation rules): before, no rule passed in either engine (the tasks were ignored; native `--trace-vcd` wrote a two-state Verilator-format file); after, 35 pass, 2 partial, 4 fail, 2 untested, 2 n/a in each engine. Rows: `docs/lrm/ch21-7-vcd.tsv`; tests: `crates/carcilator/tests/lrm_vcd.rs`, `tests/lrm/21.7`.

## Integration v66 fixes (lane v8-v66fix)

* **Verilator test goldens that encode Verilator's behaviour where the LRM differs** (they fail by design, see the
  sections above): `t_prop_always`, `t_prop_always_wide`, `t_assert_always_unbounded`, `t_assert_cover`
  (action blocks run in the Reactive region, one tick ahead of Verilator's counter), `t_property_nfa_counts`,
  `t_property_nfa_throughout_count`, `t_property_until_implication`, `t_assert_consec_rep_large`,
  `t_property_nfa_error_limit` (every attempt is reported: one extra error line), `t_wait_order` (`wait_order` is
  supported, Verilator rejects it).
* **Static variables with an initializer run it once, before time 0** (6.21, lane v8-fhier). A `bit x = e;` in an
  unnamed block of an `initial`/`always` is not re-evaluated per iteration; tests that relied on the per-iteration
  evaluation declare the variable `automatic` (`tests/sva/long_model.sv`, `enum_cast_model.sv`) or assign it.
* **`rand` unpacked struct** (18.4): only the members declared `rand`/`randc` (or a nested structure type that
  declares one) are random; a `rand` struct none of whose members is declared random is left untouched
  (`t_randomize_unpacked_struct_no_rand_members`).
* **`$random(seed)`** (interpreter): the `seed` variable is inout as in `VL_RANDOM_SEEDED_II` (seed the thread
  stream with it, store the next seed back). The native generators still reject a place argument of `$random`.
* **Regress shim** passes `--verilator-compat` (which implies `--legacy-random-stream` and `--no-dump-lrm`): Verilator's seed goldens
  (`t_x_rand_stability*`, `t_runflag_seed`) are drawn from its single global stream. The interpreter model path
  (`-cc --exe` driver) used to ignore the flag (the model's steps run on the shared context).

## Event-driven concurrent assertions (lane v8-calperf)

Performance, not semantics; one ordering detail is recorded here. Since lane v8-fsva every concurrent assertion is
a Reactive-region process (IEEE 1800-2023 16.14.1), which the static schedule does not take, so Caliptra's 540
assertions were event-driven threads (42 % of the hello run: each copied a 12 818-bit struct three times per clock).

* Event-driven bodies read a wide native field in place through output tasks, assertion-control queries and chains of
  selects (`kv.e[slot].data[dw]`): `body.rs` `lazy_reads`, `lazy_win`. `CARC_NO_LAZY_CHAIN=1` / `CARC_NO_LAZY_READ=1`.
* A run-to-completion `always @(list)` keeps one persistent waiter in the general emitter too
  (`CARC_NO_PERSIST_GENERAL=1`).
* **Assertions of one clock share one waiter** (`Kernel::batch_join`, `CARC_NO_BATCH=1` = old): concurrent assertion
  processes with identical event terms run one directly after the other in the activation of the newest one, in
  descending creation order, which is the order the kernel woke them in before. A Reactive process of the same clock that is not
  an assertion and was created between two members (a `$past` chain, a clocking drive) now runs after the later
  member instead of between them; assertions only write their own state and report through action blocks, so only
  the order of output lines of two reports in one tick could differ.
## Events as objects, index-sensitive event controls (lane v8-fproc2)

* **Named events (15.5.5).** An event variable of a module that the module also assigns (`e1 = e2`, `e = null`),
  compares (`==`, `!=`, `===`, `!==`, with `null` or another event), tests as a boolean or aliases in a declaration
  (`event e2 = e1`) is an object reference (`crates/carc-elab/src/events.rs`): the definition gets a pool
  `__Vevpool` of event objects (object 0 is `null`, never triggered), the variable is a 32-bit handle (`0` = its own
  object, otherwise object `w - 1`), `e1 = e2` stores `obj(e2) + 1`, `->`, `@`, `.triggered` and `wait_order` act on
  `pool[obj(e)]` (sampled when evaluated; a trigger of `null` is a no-op, a wait on `null` never ends). Waiters of the
  old object stay on it after a reassignment (15.5.5.1). Events never assigned or compared keep the plain
  `Type::Event` path, so designs without such events generate identical code. Not covered, the event keeps the old
  static behaviour: events that are class properties, package variables, automatic locals or reached through a
  hierarchical name (`u.e1 = e2`), and `event e2 = e1` where `e1` is only used in a later definition. An `event`
  argument of a task is an alias bound at the call (clone), so it follows the handle the actual holds at that time.
* **`@(a[i])`, `@(v[i])`, `@(posedge v[i +: 2])`, `@(h.f)` (9.4.2).** The event expression changes when its index
  or its handle changes, so such controls (non-constant select, or a class handle in a member access) wait in the
  comparing loop of `wait_event` that `@(a & b)` already used: the signals the expression reads (the array or vector,
  the index variables, the handle) are collected again on every round, so a change of `i` retriggers and the wait is
  re-armed on the element `a[i]` now selects. An `always @(a[i])` therefore has no static sensitivity list and is
  lowered as a process with that loop (it leaves the static partition). Selects with constant or genvar indices are
  unchanged. Named-event arrays keep sampling their index when the wait starts (`@(ev_arr[i])`, 15.5.1).
* **Hierarchical references into a block (9.3.4).** `outer.mid.w` naming a variable of an enclosing or nested named
  block is the block's static variable, promoted to its definition (6.21, `promote_block_statics`) and reached by its
  scope path from any process, the declaring one included; an automatic variable cannot be named hierarchically (slang
  rejects it). The separate rule of v8-fproc2 (a block local of the running process) is gone at integration v67: the
  promotion covers it (`tests/lrm/ch09/proc.sv::9.3.4-block-names`).
* **`%p` of a process handle (21.2.1.7).** The LRM leaves the format of a class handle implementation-dependent
  (only `null` is fixed), so `t_process` (`'{m_process:process}`, Verilator's internal member name) is not matched.

## Event guards and references to elements (lane v8-fkern)

* **`iff` evaluated at the event (9.4.2.3).** The LRM says the guard "is evaluated when `a` changes and not when
  `enable` changes". A control of plain signals with guards (`@(a iff en or b iff !en)`, `@(posedge clk iff en)`
  inside a process, a guard on a named event, a guard over module or package variables, and since v8-fkern2 the
  leading event of an `always` block) is one wait whose terms carry the guard as a body (`EventTerm::iff`): the
  interpreter runs it in `check_waiter` at the update; a native model registers a generated
  `fn(&mut W, &mut Kernel<W>)` with the term (`Term::guard`). The notification only queues the due guard
  (`Kernel::gq`); the generated code runs it right after the store (`if k.gpend() { k.flush_guards(w); }`, emitted only
  in a design that has a guard, `Cx::has_guards`) with the `&mut World` of the function that made the store, so the
  guard sees the value at the instant of the update (statement granularity: `en = 1; a = 1; en = 0;` fires, one store
  per statement), and the kernel flushes after every piece of generated code it runs (process, static unit, NBA
  write, tick), which covers stores that the emitter did not follow with a flush (stores inside a static unit or a
  wide-put fast path are guarded when that unit ends). `CARC_NO_IFF_AT_EVENT=1` restores the wake-up check.
  Soundness: no raw pointer to the model is kept (the old `wptr` is gone) and the guard's `&mut W` is a reborrow of
  the caller's own `w` after the store call has returned, so no two live `&mut` alias; `guard_tests` in
  `crates/carcilator-rt/src/native/kernel.rs` runs the store, flush, guard shape under Miri (stacked and tree borrows;
  the same test with the guard reached through a stale pointer while a field borrow is live is reported as UB).
  Still checked when the process resumes (the old behaviour): an `iff` on an event *expression*
  (`@(a & b iff en)`, `@(a[i] iff en)`), where the loop wakes on the operands and a guard evaluated at an operand's
  update would leave the loop's remembered value stale; and a guard that names a local of the waiting process or a
  class property through `this`, which a separate guard body cannot see. A guard on the leading event of an `always`
  block (`always @(posedge clk iff en)`, `always @(a iff en)`) is LRM-exact in both engines; the native generator
  runs such a block as a kernel waiter (a persistent one) instead of a unit of the static partition, because the
  static partition samples its triggers after the writing process has finished and cannot see the guard's value at
  the event. A combinational process (`always_comb`, `always @*`) writing the event signal reports its stores when it
  ends (deferred notification), so a guard on such a signal is evaluated then.
* **`ref` to elements of queues, dynamic and associative arrays (13.5.2).** A `ref` actual that is one element
  (`q[i]`, `d[i]`, `a["k"]`, also an element that is itself a queue) is passed with `AggOp::BoxElem`: the element
  becomes a one-field box object (`Object::boxed`) that stays in the container and holds the value, and the callee's
  place is `ClassField(box, 0)`. The box moves with the element through `push_front`, `insert`, `delete`, `pop_*`,
  `reverse`, and outlives it: after a `delete`, a `pop_front` or `d = new[n]` the callee keeps working on the box, which
  the container no longer holds (an *outdated reference*; the LRM leaves it implementation-defined whether a tool
  warns, none does). Reads and writes of an element that holds a box go through it (`get_steps`/`set_steps`/`peek_steps`
  in both engines), the array methods that look at values (`find`, `sum`, `min`, `max`, `unique`, `sort`, slices, `pop_*`
  results) see the values, and when the last reference ends (`AggOp::UnboxElem`, after the call) the box in the
  container is replaced by its value, so the container is a plain one again. `CARC_NO_ELEM_BOXES=1` restores the copy-in /
  copy-out. Not covered, they keep copy-in / copy-out: a member or sub-element of an element (`q[i].f`, `q[i][j]` of a
  fixed array), an element of a container reached through a class property or a native-held array, and
  `sort`/`rsort`/`shuffle`/`unique` while a reference is held (they work on the values, so the box becomes outdated).
  While a box is in a container, a copy of the whole container made in that window (`q2 = q`) shares the box.
  Cost for a design that never passes an element by reference: none in generated code (no op emitted); the runtime
  checks one global counter (`LIVE_BOXES`) in the array methods and in `pop`.
* **`ref` through class methods (13.5.2).** A call of a class method with a `ref` actual (module variable, class
  property, automatic local, element of an array, package variable) is lowered like the call of a package function:
  the method is cloned into the calling definition with the receiver as its leading argument and the formals bound to
  the caller's places (`CloneReq`; the clone is the method lowered with the class as its method context). A virtual
  call is a chain of `instanceof` tests on the receiver, most derived overrider first, each to the clone of the
  override that class runs (`Lower::virtual_chain`); a class with only a prototype in the chain is left to copy-in /
  copy-out. `CARC_NO_REF_METHOD_CLONES=1` restores the copy. Not covered: a call from inside a class method (the class
  bodies do not clone), `static` locals of processes (as for module subroutines), and an `extern` method whose
  prototype is in the dispatch chain.

## Checkers and the remaining SVA gaps (lane v8-fchk)

IEEE 1800-2023 clause 17. slang elaborates a checker instance as a scope whose formals are already rewritten to the actual
arguments (17.3, F.4.2); `defs::flatten` therefore folds each instance (static, in a generate block, in a begin-end block,
in an array, nested) into the enclosing definition, one copy of every member per instantiation (`crates/carc-elab/src/checker.rs`).

* **Outputs and defaults.** An output formal is a variable of the instance, initialised with its declared initial value
  (17.2); the instantiation is a continuous assignment of it to the actual (`Item::CheckerOut`, 17.3).
* **Procedural instances (17.3).** An instance in procedural code (`if (en) c u(..);`, or at the start of a begin-end block)
  keeps its variables and procedures alive in every time step but its *static assertions* start attempts only in time steps
  that reach the instantiation: a hidden variable holds `$time + 1` of the last visit and the assertion's attempt start is
  gated by it (`checker_reach`). A static *deferred* assertion (`assert #0`) of a procedural instance is not gated (gap 3).
* **Context (17.2, 17.4).** `default clocking` and `default disable iff` of the declaring scope are inherited; a checker may
  redefine them (the default clocking is chosen per innermost enclosing checker, `Lower::pick_clocking_from`).
  `$inferred_clock` is the clocking event of the always procedure that instantiates the checker (its `@(...)`, recorded per
  instance by `proc_clocks`), else the default clocking in force at the instantiation point; `$inferred_disable` is the
  default disable of the instantiation scope, else 1'b0. slang leaves both as unresolved calls.
* **Sampling (17.5).** In a checker `always_ff` every expression but those of the event control reads the Preponed value
  (`Lower::sampled`); assignment targets are exempt. `always_comb`/`always_latch` read current values.
* **Free variables (17.7, 17.7.2).** `rand` checker variables without an initialiser start random; non-`const` ones that no
  checker procedure assigns ("active") get a new random value before the events of every time step (a Preponed process before
  the shadow refresh, so assertions see the new value as their sampled value, 17.7.2); the first time step keeps a declared
  initial value; `rand const` keeps its value.
* **Declaration rules** slang does not check for an uninstantiated checker (or at all) are errors from `carc-lint`
  (`chk17.rs`, syntax level): blocking assignment in a checker `always_ff`, assignment to an input formal, continuous or
  blocking assignment to a free variable, assignment through the hierarchical name of a checker variable (17.2, 17.7.1).
* **`default disable iff` (16.15)** was read as the first declaration of the source *file*; it is now the one of the nearest
  enclosing scope (module, interface, program, checker, generate block; a checker instance falls back to the scope it is
  instantiated in). The condition is read from the declaration text (slang does not expose it) and may use `!`, `~`, `&&`,
  `||`, comparisons of a variable or checker formal with a constant, parentheses; any other form is an error, not ignored.
* **Unbounded sequences fail.** A sequence with an unbounded repetition used as a property, or as a consequent, fails at the
  tick where no thread is left (`s |=> b[+]` with `b` low); before, only bounded sequences could fail. Attempts of one
  tick are still merged there, so such a failure is reported once per tick, not once per attempt. `not` of an unbounded
  sequence keeps its old rule (passes wherever the sequence does not match, `t_property_nfa_edge_shapes`).
* **`$global_clock` per instance (14.14).** An instance without a global clocking of its own uses the one of the nearest
  enclosing instance that declares one, through a hierarchical path to that instance's clocking event
  (`Lower::global_clock_event`); a definition that uses `$global_clock` or a `*_gclk` function is not shared between
  instances (`hier_sig`), since the binding differs per parent (`ch14/c14_misc.sv::global_hier`,
  `crates/carcilator/tests/sva/gclk_hier_model.sv`).
* **Hierarchical names in assertions are sampled (16.5.1).** With the assertions in the Reactive region (lane v8-fsva) a
  variable of another instance read through a hierarchical name (`top.u.c`, Caliptra's SVA module) was read after the
  nonblocking update of the tick, one tick late; it now goes through a Preponed shadow kept by the reading definition
  (`Cx::hier_shadow_of`; `rtlmeter_frontend::sampled_functions_under_a_hierarchical_clock`).
* **`seq.triggered`** reads the hidden event the sequence's matcher triggers (`@seq` machinery).

Remaining gaps, with the smallest failing probe:

1. Covergroup declared in a checker: `ch17/c17_checker2.sv::covergroup_in_checker` (the covergroup variable's type is
   `<error>` inside the instance body); `sample()` as a sequence match item: `::covergroup_sample_from_sequence`.
2. Assume-based randomization of free variables (17.7.2): `::assume_free` (assumptions are checked but do not constrain `rand`
   variables).
3. 17.3: a static deferred assertion of a procedural instance runs at the instantiation's definition scope, not "at the
   instantiation point" (`checker c(logic a); assert #0 ($onehot(a)); endchecker` under `if (en)` reports while `en` is 0);
   17.7.3: checker procedures run in the Active region, the LRM puts them in the Reactive region (Re-NBA for nonblocking
   assignments), observable only through sequence methods read in Active code; `%m` inside a checker is the module path plus
   the member name, without the instance name; a checker variable read through its hierarchical name (`wire w = u.q;`) is
   `<error>`; the clock inference examples of 17.5 (`clocking_example`) and 17.9 example 2 are not probed.
4. `ch16/c16_gen_andor.sv::first_match-goto`: per-attempt state of `first_match` over an unbounded operand (attempts are
   merged). `c16_gen_prop_impl.sv::impl-consequent-goto` expects no failure of `a |-> (1 ##1 b[->2])` over the finite trace
   (an attempt still waiting for its b's when the run ends is pending, not failed): LRM 16.12.2 evaluates a bare sequence
   under `assert property` as `weak(...)` ("there is no finite prefix that witnesses inability to match"), so the strong
   reading (one failure, `n9 == 1`) that the v8-fchk re-import of the lrmB probes carried is not the LRM's; restored to
   `n9 == 0` at integration v67 (with `svagen.py`'s `PPending`), both engines pass. `c16_gen_repeat.sv::nonconsec-extends-after-last`
   (a match of `b[=n]` may end on any quiet tick after its last b, 16.9.2: expected 177) passes as well.
5. `until` with sequence operands (`c16_gen_prop_ops.sv::prop_ops_18`), recursive properties (`c16_conc.sv::recursive`),
   `$global_clock` in a sub-hierarchy bound per instance (`ch14/c14_misc.sv::global_hier`).

## Integration v67 (lane v8-v67asm)

* **Verilator goldens that encode non-LRM behaviour, failing by design under the LRM default of the port rules
  (v8-xchain).** `t_module_input_default_value` and `t_module_input_default_value_noinl` expect an explicitly open input
  (`.p()`) to take the port's default value. IEEE 1800-2023 23.3.2.2: "If an input port with a specified default value
  has an explicit empty named port connection [i.e., .port_name()], then the port shall be left unconnected and the
  default value shall not be used." (an omitted port still takes it, 23.2.2.4). Both engines follow the LRM.
* `--comb-nba-blocking` (implied by `--verilator-compat`) does not rewrite the state process of a sequential UDP (an
  elaborator-made `always_comb` without a source location): the UDP is an edge-triggered flop for Verilator too
  (`t_udp_sequential`).
* Where two lanes implemented one rule two ways, the choice was made by the probes: hierarchical references to the
  variables of a block (above): main's promoted statics, not v8-fkern2's running-process rule; expression events
  (`@(a & b)`, `@(a[i])`, `@(h.f)`): v8-fkern2's comparing loop (`in_loop`, `dynamic_select`), with main's hidden
  `__Vexprev` variable kept for the other value expressions (calls, constant-free selects of a call) and its rule that a
  constant event expression adds nothing (9.4.2); `$global_clock`: v8-fchk's per-instance binding.
* **`--legacy-change-init` (the compat rule of 9.4.2 at time 0), three corrections.** A process that a real change already
  woke at time 0 is not fired a second time (Verilator evaluates both in its first act iteration; `t_unroll_delay`); a
  named event kept as a value (`@(e)`, also the clock of `assert property (@(e) ...)`) is a trigger, not a change
  (`Term::ev`, `t_assert_pre`); an `always @(list)` whose body has a timing control for Verilator (a `#` delay or the
  intra-assignment delay of a non-blocking write: V3Timing makes it a coroutine whose event control is a plain wait)
  is not fired (`t_timing_osc`, `Kernel::no_init_fire`). Not done: the last exemption is applied to the event-driven
  processes only; a run-to-completion `always @(a) q <= #3 1;` that the static partition took still fires at time 0
  under the switch.
* `t_case_write1` and `t_case_write1_noexpand` compile a 1.17 MB generated function: `rustc` needs about 1800 s of CPU
  time, which is the regress driver's per-process limit (`CARC_TEST_CPU_LIMIT`, default 1800), so under load they end with
  `signal: 24` (SIGXCPU) whatever the source; the generated source of v66, v67 base and this integration differs by 26 bytes.
* **Part-select writes partly outside the vector (11.5.1; lane v8-psel).** `w[i +: 16] = v` with some of the bits outside
  the declared range writes the bits inside and ignores the others, in the interpreter and in the native two-state and
  four-state bodies alike (a select of a select, `pa[2][42 +: 16]` of a packed array, is clipped to the element, not to
  the vector). The native fast bodies used to drop the whole write, and the interpreter folded a constant select of a
  select into one window that spilled into the neighbouring element. Verilator 5.032 differs both ways: it writes the
  in-range bits when the window is partly above the top (like the LRM) but drops the whole write when it starts below the
  lowest bit (`w[-6 +: 16] = 16'hbeef` leaves a 200-bit `w` unchanged), and it dies with an internal error on a constant
  partly-outside indexed select of a wide variable (`V3EmitCFunc.cpp:105`). The old drop-all behaviour matched Verilator
  in neither case, so there is no compat switch. Probes: `crates/carc-codegen-native/tests/sv/psel_*.sv`
  (`tests/gen/psel_gen.py`), tests `psel_*` in `tests/xspec.rs`.
* **Transition bin repetition (19.5.2; lane v9-lrm19).** `[*n:m]`, `[->n:m]` and `[=n:m]` in a transition bin follow the
  LRM: `3 [*3]` needs three consecutive `3`s, a goto repetition allows any values other than the item before each
  occurrence and a `[=]` repetition also after the last one. Verilator 5.053 ignores the repeat suffix (`0 => 1 [-> 2]`
  matches as `0 => 1`; its test `t_covergroup_trans` expects that), so that test now fails here by design. No compat switch.

## Constrained randomization, chapter 18 (lane v9-lrm18)

Checked against IEEE 1800-2023 with the probes `tests/lrm/ch18/c18_*.sv` (interpreter and native generated code run the same solver and give the same values for one seed).

* **`randcase` weights (18.16)** are summed with the precision of the widest weight, each summand unsigned, as the LRM says: a weight above 32 bits counts in full (the draw takes the remainder of a 64-bit random number), a narrow weight wraps with the sum (`bit [3:0]` weights 9 and 9 give a sum of 2). Before, every weight was truncated to 32 bits. This is the literal reading of 18.16 ("maximum precision of all weights"): two 1-bit weights that are both 1 sum to 0 and run no branch (the all-zero error), and `bit [3:0]` weights 9 and 9 always pick the first item; write the weights as `int` (or widen them) where the sum must not wrap.
* **Soft constraints of contained objects (18.5.13.1)** rank below every constraint of the container, and of two contained objects the later handle ranks higher (`soft` in a `rand` sub-object loses against the owner's `soft`). `t_randomize_soft_cross_object` passes.
* **`foreach` over arrays that are not random (18.5.8)** (a queue, dynamic or fixed array of integral elements that only constraints read) iterates the current contents: the array joins the solver as an inactive array, so it is never changed; `foreach (m[i][j])` over a selected sub-array of a multi-dimensional fixed array works.
* **Verilator behaviour we do not copy (the LRM is the oracle)**:
  * `t_randomize_method`: a member of enum type inside a `rand` packed struct is *not* restricted to the enum values (18.4: "the rules in 18.3 restricting the random values of an enum variable shall not apply to that member").
  * `t_constraint_real_struct_field`: in `rand pair_t s;` only members declared `rand` in the struct type are random (18.4: "A member of an unpacked structure can be made random by having a rand or randc modifier in the declaration of its type"), so `s.a == 5` on a plain member is a constraint on a state variable and fails.
  * `t_randomize_real`: a `rand real` is drawn from a fixed-point range, not from random bit patterns of the IEEE format (the LRM gives no distribution).
* **Known gaps (fail, with the reason)**: `with ()` (an empty restricted list, 18.7) is parsed by slang as unrestricted, so `with () { obj.x > lo; }` binds `lo` into the object when the class has a member `lo`; `local::name` where caller and randomized object inherit `name` from one base class resolves to the object's (both bind the same symbol); `x dist { y := 90, 9 := 10 }` with a random variable in a value item does not weight; a recursive `randsequence` production is Unsupported; `foreach` over an associative array of objects, a dynamic array of structs holding arrays, and queues of queues in constraints are Unsupported (`t_constraint_dyn_queue_basic`, `t_constraint_struct_complex`, `t_constraint_assoc_class_member`); `$isunbounded` over a random argument; `std::randomize` of an associative array; an inline `with` that names the randomized object through a module variable path (`od_arr[i].randomize() with { od_arr[i].items[0].val > 1; }`); slang rejects `rand_mode` without parentheses, `x -> (y -> a dist {...})`, and `randomize(v)` of a static member.

## VPI object model and routines, chapters 37-38 (lane v9-lrm3738)

Plain runs follow clauses 37-38; `--verilator-compat` (or `--no-lrm-vpi`) restores Verilator's behaviour. Switch: `--lrm-vpi`
(default on; `GenOptions::vpi_lrm`, `Table::lrm`). What it selects (`docs/vpi.md`, "LRM object model and values"):

* **Variable classes**: `vpiIntVar`, `vpiIntegerVar`, `vpiByteVar`, `vpiShortIntVar`, `vpiLongIntVar`, `vpiTimeVar`, `vpiEnumVar`,
  `vpiNet`, `vpiNetArray` (37.16-37.17); Verilator reports `vpiReg` for every integral variable and net except a `bit`
  (`V3EmitCSyms.cpp:327`).
* **Iteration**: `vpi_iterate(<class>, scope)` lists only that class and never a parameter; `vpiVariables`, `vpiNet`, `vpiPort`,
  `vpiGenScopeArray`, `vpiGenScope` exist, and `vpiInternalScope` lists generate scope arrays. Verilator's `vpiReg` iteration
  lists every variable and parameter, and it has no generate scope array.
* **Routines Verilator leaves unimplemented** and the LRM defines: `vpi_get64`, `vpi_compare_objects`, `vpi_get_cb_info`,
  `vpi_mcd_name`, and the `vpiObjTypeVal`/`vpiTimeVal` value formats (`t_vpi_unimpl` expects the "Unsupported VPI function" errors).
* **Generate scope arrays, departure from the LRM for cocotb**: `vpiInternalScope` of a module lists the generate scope arrays
  (37.85) and, after them, each element as a `gen[i]` scope. The LRM diagram lists the array only; cocotb's `VpiImpl` finds the
  elements of `for g in dut.gen` by scanning the parent's internal scopes for such names (its pseudo-region logic) and drops the
  array object, so without the extra scopes the iteration is empty (`tests/lrm/cocotb/t3.py`). A client that recurses through
  `vpiInternalScope` sees each generate element twice (once through the array). Under `--verilator-compat` only the flat scopes
  exist, as in Verilator.
* **User system tasks and functions (`vpi_register_systf`, clause 38.37)**: the width of a user system function is fixed at 32
  bits (`integer`) when the design is compiled; the PLI library registers at start-up, so `sizetf` runs but cannot widen the
  result. Under `--verilator-compat` (Verilator: `vpi_register_systf` unimplemented) the routines report "Unsupported VPI function".
* Not switched (these are correctness fixes, not departures): four-state values in `vpi_get_value`/`vpi_put_value`, the extra
  evaluation after a read-write-synch put (38.36), removed `cbAfterDelay` callbacks leaving the deadline queue, force of ports
  and nets from `vpi_put_value`, generate-block variables registered in their own scopes, string variables, MCD bit masks.

## Constant `inside` with an absolute tolerance range and a real offset (11.4.13)

For `x inside {[A +/- B]}` with an integral `A` and a real `B`, the LRM says the real-to-integral conversion of the tolerance truncates ("truncation occurs instead of rounding"). carcilator lowers a run-time range that way (`[7 +/- 2.5]` is `[5:9]`), but slang's constant evaluator (`ValueRangeExpression::checkInside`) truncates only the relative form `+%-` and rounds the offset of `+/-` (`[4:10]`), so the same expression gives different answers as a constant expression and as a run-time one. The probe (`tests/lrm/ch11/ops2.sv`, `11.4.13-inside-extra`) uses non-constant operands. The fix belongs to slang.

## Covergroup constructor arguments that are handles or wider than 64 bits (19.4)

A value argument of a covergroup constructor is captured when `new` runs (LRM 19.4); an integral of at most 64 bits is, but a class handle, a virtual interface or a wider vector is read through the actual expression of the constructor call each time the group samples. They agree unless the actual variable is assigned after `new` (`t_covergroup_args` does that with `global_state`, `param_input_state` and the interface arguments, and its coverage report differs from the reference in those bins). Capturing the handle needs per-instance storage the covergroup runtime does not have.

## Specify blocks, timing checks and SDF (clauses 30-32)

These are choices where the LRM leaves the behaviour to the simulator, or where this implementation is narrower than the LRM; none of them follows Verilator (which ignores specify blocks).

* **Module path delays** (30.4-30.7): the destination output keeps its port variable (what the parent, hierarchical names and the C++/Rust API see); the module's own logic drives and reads a hidden variable `<port>.__Vpd`, so an internal reader of the output sees the undelayed value. Only an output port variable of plain bit type without a declaration initializer takes a delay; a path to an inout port, or to a non-constant select of a port, is ignored with `%Warning-SPECPATH` on standard error. A constant bit-, part- or indexed part-select of an output port is a destination of its own (overlapping selects of one port are not resolved: the later lander wins); the bits of the port that no select names follow the module's value without delay.
* **Pulse handling** (30.7): one pending update per destination is tracked. The reject/x/pass decision is exact for the default limits (reject = error = the delay) and for `PATHPULSE$` / SDF limits as long as at most one earlier edge is pending. The 30.7.2/30.7.4 invocation options are `--pulse-reject-percent N`, `--pulse-error-percent N`, `--pulse-on-detect`, `--pulse-on-event`, `--showcancelled`, `--noshowcancelled` (the LRM names no spelling); the style options override the declarations, `PATHPULSE$` and SDF values override the percentages. Percent limits are kept per transition as a fraction of that transition's delay at the time the pulse is evaluated. `PATHPULSE$` limits take the declared pair (reject, error); a `min:typ:max` value takes the typical one.
* **Timing checks** (31): events at time 0 (declaration initializers, the first port transfers) are the initial state, not events, so no timing check fires at time 0. The violation report is `Warning: timing violation in <instance> at <time>: <check>(<events>)` on standard output; the text is simulator-defined (31.6). A `$setuphold`/`$recrem` timestamp or timecheck condition is evaluated when the check runs, not at the timestamp event.
* **Negative limits** (31.9): the invocation option is `--neg-tchk` (31.9.4; the LRM does not name it), off by default; off, the delayed reference/data signals are copies of the originals. On, every signal that is the reference or data of a `$setuphold`/`$recrem` gets one delayed signal (explicit if any check names one), transport-delayed by the least non-negative delays that keep every adjusted limit non-negative (difference constraints solved at run time, so SDF-annotated limits count); the setup/hold/removal/recovery/recrem/width/period/nochange checks run on the delayed signals with adjusted limits. A change at time 0 is the initial state and arrives undelayed. Mutually inconsistent limits warn once (`Warning: inconsistent negative timing check limits`), the smallest-magnitude negative limits become 0 and the system is solved again, at most three rounds, then all negative limits become 0. Delays are only created for a module with a negative constant limit or when the design calls `$sdf_annotate`. A signal that is not a plain name (a select) gets no delayed version.
* **`$sdf_annotate`** (32.9): the SDF file is read while the task call is elaborated (it must exist at compile time; the working directory and then the directory of the source file are tried) and the file name must be a string literal. The annotation happens when the task is reached. Data that cannot be annotated gives `%Warning-SDFANNOT` on standard error; `LABEL` annotates specparams (a design that calls `$sdf_annotate` evaluates specparam references at run time; a specparam initialised from another specparam keeps its value, and the new values of `LABEL` are scaled by the SDF TIMESCALE like delays); config and log files are not supported. INTERCONNECT/PORT/NETDELAY become a delay on the load port of a cell that has a specify block (source ports are not distinguished: a second `INTERCONNECT` from a different source to one load warns with `%Warning-SDFANNOT` and replaces the first for every source); such input port delays are created only when some source file calls `$sdf_annotate`. SDF conditions are matched as text (`name`, `!name`, `name==const`).
* `--no-timing` ignores specify blocks and `$sdf_annotate`, like every other delay.
* **`%v` (21.2.1.4, 28.12)**: a net with exactly one driver in its module (a continuous assignment, a gate or `pullup`/`pulldown`, a declaration assignment) prints that driver's strength for the value it drives at elaboration time (`Pu1`, `We0`, `36X`, `StH`, `HiZ`); a `supply` net prints `Su0`/`Su1`. Any other whole net (several drivers, ports, an undriven or driven `tri0`/`tri1`) is computed at run time from its driver table (`SysFn::NetStrength`, `carcilator_rt::native::strength`): every bit is a range on the strength scale of Figure 28-2, drivers combine per 28.12.1-28.12.3 (stronger wins, equal strength and opposite value is an unknown with both strengths, ambiguous ranges keep the extremes and fill the gap between opposite values), wired nets per 28.12.4, an undriven `tri0`/`tri1` bit is `Pu0`/`Pu1`. Limits: a driver's strength is its static `(strength0, strength1)` pair, so a port connection or a child net drives strong whatever strength the child net has, and `%v` of a select (not a whole net) keeps the Verilator format.

## Bidirectional switch networks, strength resolution, charge (lane v9-strength; 28.8, 28.12-28.14, 6.6.4, 30.4)
* **Signal model** (`carcilator_rt::native::strength`): a net bit is an interval on the scale of Figure 28-2 (`[-7, 7]`,
  0 is `HiZ`). Drivers combine as every level of one meets every level of the other as two unambiguous signals do
  (28.12.1: stronger wins, like values keep the greater strength, equal strength and opposite value is an unknown spanning both
  strengths) and the result spans the outcomes, which fills the gap two opposite values leave (28.12.3 rule c);
  `wand`/`wor` resolve an equal-strength conflict to 0/1 (28.12.4). Unit tests quote Figures 28-4, 28-9, 28-11, 28-16 and Table 28-8.
* **Where it is used**: only where a design asks for it. `%v` of a net the elaborator cannot give a static strength
  (`SysFn::NetStrength`, from the driver table), and the nets of a `tran`-family switch network that has a run-time control or
  is resistive (`SysFn::SwitchSolve`). Every other net keeps the previous resolution, so designs without those constructs generate
  the same code (EL2 gen-only identity is checked).
* **Switch networks** (`defs/switch.rs`): the member nets of one module that `tranif0/1`, `rtran*` or a `tran` next to them join. Each
  member's own drivers (continuous assignments, gate outputs, declaration assignments) write a hidden variable `<net>.__Vext`; one
  process per member drives the visible net from the strength of every member's own signal and the controls, by relaxation over the
  conducting switches (each hop reduces the strength, supply to strong, Table 28-8 for a resistive device; an unknown control
  passes the signal or `z`). `%v` of a member prints the exact (possibly ambiguous) strength. Limits, each a precise Unsupported
  error: a terminal that is a port, is driven by a procedural block or by an instance connection, terminals of different widths,
  a select as a terminal. The process is woken by value changes of the members' own signals and the controls, so a change of only the
  strength of a member's own drive (same value) is not seen until something else changes.
* **Drive strength of a driver is static** (`(strength0, strength1)` of its assignment or gate): the strength of a signal that
  passes a port connection, `nmos`/`pmos`/`cmos` (28.13: data input strength passes through) or `rnmos` on non-net terminals (28.14) is the gate's drive
  strength, not the reduced strength of its input. A `bufif`/`notif` with an unknown control drives `x`, not the `H`/`L` of 28.12.2.
* **trireg** (6.6.4, 28.15.2): the stored value has the declared charge strength (small 1, medium 2 default, large 4) in `%v`, and
  trireg members of a switch network share charge: the larger strength wins (6.6.4.1). The third delay (charge decay, 6.6.4.2,
  28.16.2) is not modelled: a trireg holds its charge indefinitely (decay needs a timer on the net's driver table).
* **Inout path destinations** (30.4): the module's own drivers of the inout port write a hidden net that the path processes copy to
  the port with the path delay; a value driven onto the port from outside is not delayed. An inout port that an instance output
  inside the module drives keeps `%Warning-SPECPATH` and no delay.
