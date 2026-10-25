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

## Front end: warning policy and slang compatibility (lane fc-compat)

| Area | Verilator | Carcilator | Why |
|---|---|---|---|
| slang warnings with no Verilator code | n/a | silent; `-Wall` shows them as non-fatal `Info` | Verilator output and exit status must not depend on slang-only checks |
| Int to enum assignment (`--relax-enum-conversions` not passed) | ENUMVALUE error (golden `t_enum_enumvalue_struct_bad`) | slang error | stricter on purpose: loosening would accept what Verilator rejects |
| Self-determined stream concat (`--allow-self-determined-stream-concat` not passed) | rejects (golden `t_display_stream_bad`) | slang error | same |
| Use before declaration (V3LinkDot.cpp:3841-3870) | variables accepted, types/struct members rejected (`t_typedef_fwd_bad`, `t_struct_type_bad`) | strict pass first; on `UsedBeforeDeclared` re-run with `--allow-use-before-declare` and keep only type-like errors, found by text heuristic | slang has one switch for both; nested type cases may be missed or over-reported |
| Duplicate generate blocks, duplicate instance names (`t_gen_duplicated_blocks_bad`, `t_var_dotted_dup_bad`) | error | accepted | slang accepts these; no check yet |
| VARHIDDEN, SYNCASYNCNET, IMPLICIT, WAITCONST | warnings | not produced | no slang diagnostic maps to them |
| MULTIDRIVEN, PROCASSWIRE, LATCH, NORETURN, CMPCONST | Verilator's own analysis | mapped from slang's checks; goldens pass, but slang fires on some code Verilator accepts (15 PROCASSWIRE, 8 MULTIDRIVEN, 6 LATCH false rejects remain) | the two analyses differ semantically; not narrowed yet |
| WIDTH family | compares widths only (V3Width) | slang sign-conversion, constant-conversion and implicit-convert diagnostics are unmapped | citing V3Width: signedness alone never warns |
| NONSTD standalone generate, NEVERMATCH (V3AssertNfa.cpp:1288 only) | not raised for these | unmapped | slang cases are not Verilator's |
| `ACCEPTED_ERRORS` (routing_table.rs) | accepts the construct | slang error dropped | reference accepts, found by --frontend-only false-reject triage; DPI return type, DPI signature and UDP port order are NOT dropped because Verilator rejects them |
| slang analysis crash | n/a | silent (Info under `-Wall`), not fatal | a slang defect must not fail a design Verilator accepts |
| `lint_off -file/-lines/-match` | scoped | ignored (warning stays on) | scope forms not modelled |
