# IEEE 1800-2023 compliance map

Lane v8-lrmA: clauses 3-13 (`ch03.tsv` .. `ch13.tsv`, format in the programme rules). The LRM is the oracle, not Verilator.

## How the map is made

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
| 3 Design and units | 46 / 0 / 4 / 0 / 2 | 46 / 0 / 4 / 0 / 2 |
| 4 Scheduling semantics | 39 / 0 / 6 / 3 / 17 | 39 / 0 / 6 / 3 / 17 |
| 5 Lexical conventions | 66 / 0 / 2 / 0 / 5 | 66 / 0 / 2 / 0 / 5 |
| 6 Data types | 186 / 1 / 21 / 7 / 7 | 185 / 1 / 22 / 7 / 7 |
| 7 Aggregate data types | 174 / 0 / 23 / 0 / 0 | 174 / 0 / 23 / 0 / 0 |
| 8 Classes | 65 / 0 / 13 / 3 / 4 | 65 / 0 / 13 / 3 / 4 |
| 9 Processes | 64 / 1 / 10 / 2 / 6 | 64 / 1 / 10 / 2 / 6 |
| 10 Assignments | 56 / 0 / 10 / 0 / 5 | 56 / 0 / 10 / 0 / 5 |
| 11 Operators and expressions | 142 / 2 / 18 / 0 / 7 | 142 / 2 / 18 / 0 / 7 |
| 12 Procedural statements | 67 / 0 / 7 / 0 / 3 | 67 / 0 / 7 / 0 / 3 |
| 13 Tasks and functions | 57 / 1 / 5 / 0 / 1 | 58 / 1 / 4 / 0 / 1 |
| **total** | **962 / 5 / 119 / 15 / 57** | **962 / 5 / 119 / 15 / 57** |

Interpreter and native agree on every rule except two: `13.6-import-dpi-pure-context` (interpreter has no DPI host, native
passes) and `6.3.1-logic-values` (native only: an undriven `wire c` reads `x` instead of `z` when the design also contains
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
