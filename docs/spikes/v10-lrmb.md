# v10-lrmb: LRM native failures, round 2 (clauses 3, 5, 7, 11, 12, 13.6, 17, 20-28, 35, 38, 10.11)

## Step 0: the true fail list

The map rows were stale again. All probes of clauses 3, 5, 7, 10-13 were re-run through `tests/lrm/run.py`
(`ch*/*.sv`, both engines) and the `c22`-`c35` probes and `diag` directories through `judge.sh` / `diag.sh`.
`gen_map.py` was NOT run (it overwrites hand-edited rows, as v10-lrma found): the rows below were edited by hand
(`docs/lrm/chNN.tsv`), and the counts in `docs/lrm/README.md` were recomputed from the TSVs with a 20-line script
(non-`-corpus` rows, interp and native columns). The README table had been stale since before v10-lrma.

Rows that were already passing (no change needed besides the map): `3.6-checker`, `3.11-block-names`.
Rows whose probe, not the simulator, was wrong (fixed in `tests/lrm`):

| Row | Probe error |
|---|---|
| `3.4-program` / `3.4-program-ends-sim` | a program that ends ends the whole run (24.7), so the 5-time-unit program cut every other probe in the file; `3.4-program-ends-sim` has its own file `ch03/prog_end.sv`, the other keeps a program alive |
| `26.4.pkg-in-module-header` | `$finish` at time 0 ended the run before the `#1` print |
| `27.4.nested-same-genvar` | `for (genvar i ..)` inside `for (genvar i ..)` declares a new genvar (legal); the illegal form shares one `genvar i;`, which was already an error |
| `13.4-function-output-with-void-no-block` | 13.4 says a non-void call as a statement is legal with a warning; replaced by a positive row |
| `25.6.iface-specify` | A.1.6 has no specify block in an interface; 25.6 is a module whose interface-port terminals appear in its specify block (LRM example now) |
| `c28/delay.sv` | used `en` in a gate before declaring it |

## Fixed (interp and native)

| Row | Fix |
|---|---|
| `3.14.2.2-timeunit-query` | `$timeunit` / `$timeprecision`, with or without an instance argument (`sys.rs`; `DefInfo::time_prec` added) |
| `5.8-time-round`, `22.7.b-10ns-rounds-to-precision` | a real delay was rounded to the finest precision of the design, not of the module it is written in. `delay_value` now rounds `floor(v * 10^(unit - precision) + 0.5) / 10^(unit - precision)` first (only real delays change in the generated code) |
| `5.10-struct-missing-member` | slang `AssignmentPatternNoMember` was in the accepted-errors table; an error by default (10.9.2: "every member shall be covered") |
| `11.3.1-real-case-equality` | `===`, `!==`, `==?`, `!=?` on a real: `Lower::lrm_error` (elaboration error with its own code). `--lint-only` does not elaborate, so `run.py` neg probes now fall back to an `--interp --binary` compile |
| `11.3.1-shortreal-arith-real-lhs` | `real z = sx * sy` with two shortreals: slang converts the operands to the target's real; `binary` looks through implicit (kind 0/1) conversions to find the operand types and rounds to single |
| `11.4.12-concatenation-unsized` | `UnsizedInConcat` is an error by default |
| `11.4.14.4-streaming-with-oob-default` | `stream_with_slice` tops the clamped slice up to `hi - lo + 1` elements with nonexistent-entry values |
| `11.4.14.4-streaming-with-unpack` (+ new `-offset` row) | unpack into `q with [lo +: n]`: two new `SysFn`s, `StreamArrN { off, w }(stream, count)` and `StreamSkip { off }(stream, bits)` (interp, native, `carcilator_rt::stream::{array_n, skip}`); the queue grows to `lo + n`, other elements are kept, later operands continue at the cut stream. `[a:b]`, `[a +: n]`, `[a -: n]`, `[i]`. Queues and dynamic arrays only |
| `12.5.4-case-inside-array-and-queue` | was a CIR verification failure. `case ... inside` with an array, queue or associative array item is an if-chain of `inside` tests (`inside_set`, shared with the `inside` expression); `unique`/`priority` checks are not made on that path |
| `13.6-import-dpi-pure-context` (interp) | `CHost::open_self` (`dlopen(NULL)`): imports no library defines (`sin`, `abs`) resolve in the running program |
| `22.11.pragma-unknown-ignored` | `UnknownPragma` dropped by default (22.11) |
| `23.2.inout-connected-to-variable` | slang `InOutVarPortConn` is an error by default (23.3.3.2). One existing test, `lrm_def_packed_inout.sv`, connected variables to an inout port; it uses nets now (the floating value under `--legacy-packed-inout` is `z`, not `x`) |
| `35.5.open-array-dyn` (native) | `open_spec` takes the size of a dynamic array or queue at the call. The interpreter still cannot pass open arrays (`DpiArg` has none): interp fail, native pass |

The front-end rules above (struct pattern, inout variable, unsized concatenation, real `===`, unknown pragma) are
"Verilator accepts, LRM rejects (or ignores)": `docs/divergences.md` has the row, `--verilator-compat` /
`--no-lrm-strict` restore the old behaviour. Existing fixtures that relied on the leniency were changed:
`lrm_def_packed_inout.sv` and `carc-codegen-native/tests/parity.rs` (variables on inout ports: nets, or
`--verilator-compat`), `carc-elab/tests/fixtures/unsupported.sv` (its "unsupported" construct, unpack with a `with`
range into a queue, is implemented now; it uses a fixed-size array target).

**Tried and backed out:** making every slang `UsedBeforeDeclared` an error by default (the `26.5.import-after-use`
row). 25 of Verilator's `t_*.v` (t_param_fwdref, t_func_const, t_class_static_member, ...) and several fixtures in this
repo (carc-front `use_before_declare_of_variable_is_accepted`, carc-elab `golden_hier_call`, the xspec `xarr_wide_ram.sv`
and `xspec_index_proof.sv`) use values before their declaration, e.g. a function body naming a later module variable.
`26.5` stays a fail; a narrow fix (only a local declaration that hides an earlier wildcard-imported name) is possible.

Tests: `crates/carcilator/tests/lrm_defaults.rs::lrm_round2_front_errors_by_default` (struct pattern, inout variable,
unsized concatenation, unknown pragma, real `===`, each default vs compat), the probes (`tests/lrm/ch03/prog_end.sv`,
`ch11/ops2.sv` incl. the new `-unpack-offset` rule, `c25/diag/iface_specify.sv`), and `lrm_def_packed_inout.sv`.

## Still failing (smallest forms)

| Row | State |
|---|---|
| `7.8.6-assoc-default-literal` | `int a[string] = '{"x":1, default:7}; a["zz"]` needs a default slot on `Value::Map` (38 match sites in interp, rt `dynv`, codegen); `expr.rs` pattern lowering reports it as Unsupported. Not started |
| `7.8.7-assoc-method-arg-narrow` | `a.first(k)` with `byte k` on an `int` index: slang rejects it (`RefTypeMismatch`); needs a slang change, not ours |
| `10.11-net-alias-partial` | `alias v = {hi, lo};` needs bit-slice views of a shared variable (`net_alias_groups` shares whole variables). Design change, not started |
| `17.6.covergroup-sample-from-sequence`, `17.7.2.assume-based-randomization` | SVA match-item subroutine call `(v, cg.sample())`; a constraint solver over assumptions. Not started |
| `20.16.pla-tasks` | `$async$and$array` and the other 15 PLA tasks: lowering to a process sensitive to the memory and inputs (x and `?` handling of the plane forms). Not started |
| `26.5.import-after-use` | see "Tried and backed out" above |
| `22.12.line-file` | **slang bug**: `__FILE__` after a `` `line `` directive is a `string_view` into `SourceManager::lineDirectives` (a `vector<LineDirectiveInfo>` of `std::string`); a second `` `line `` in the file reallocates the vector and the token value dangles (prints `22`). Smallest form: two `` `line `` directives in one file with `__FILE__` between. Passes with one directive |
| `24.3.anon-program-no-hier-ref` | no check that an anonymous program holds no hierarchical references to other programs; no diagnostic exists in slang or here |
| `25.6.iface-specify` (partial) | compiles; module path delays on interface-port terminals are ignored with `%Warning-SPECPATH` |
| `25.7.export-task` | `modport m(export task t())` implemented as `task x.t()` in the connected module, called as `ii.t()`: `MethodPrototype` and the hierarchical subroutine call are Unsupported |
| `28.16.charge-decay` | trireg decay (third delay): needs a timer on the net |
| `35.5.open-array-*` (interp) | interpreter has no open-array marshalling (native passes) |
| `35.5.context-scope-name` | DPI scope names carry the model name `top.` (what Verilator's goldens expect); LRM names the instance `t`. Needs a compat switch before it can change |
| `38.22.vpi_handle_multi` | not defined (inter-module paths); native only |

## Checks

`cargo fmt`, `clippy -D warnings`, the touched crates' tests and the xspec check are listed in the hand-back.
Generated code is unchanged for designs without real-valued delays, `with` stream targets, `case inside` over arrays,
DPI open dynamic arrays and `$timeunit`; a real-valued delay now carries four extra real operations (`delay_value`).
