# Deliberate divergences from Verilator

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
