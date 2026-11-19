# v10-lrmc: LRM round 3 (clauses 6, 7, 9, 11, 18, 19, 33, 35)

## Step 0: the true state

All probes of clauses 6, 7, 9, 11 (`tests/lrm/ch*/*.sv` through `run.py`, both engines) were re-run on a3091204.
The "20 open" rows of clause 7 and most of clause 6/9/11 are `*-corpus` rows (Verilator-parity verdicts, not LRM
probes). The real failures were:

| Clause | Row | State at step 0 |
|---|---|---|
| 7.8.6 | `assoc-default-literal` | fail (Unsupported) |
| 7.8.7 | `assoc-method-arg-narrow` | fail (slang `RefTypeMismatch`) |
| 6.6.4.2 | charge decay | fail |
| 9.2.2.2.2 | `always @*` at time 0 | fail (deliberate Verilator parity, see below) |
| 6.19 / 9.2.2.2 | enum literal width, `always_comb` multi-driver | partial: rejected by a fatal-by-default lint warning (Verilator's own classification), accepted with `-Wno-fatal` |
| 6.20.6 | `const int C;` without initialiser | the probe is not an LRM rule (6.20.6 has no such sentence); left as is |
| 33.x | 7 rows untested | library maps, liblist, use clauses |
| 35.x | 8 rows untested | |
| 18.x, 19.x | untested rows | |

## Fixed (interp and native)

| Row | Change |
|---|---|
| `7.8.6` default of an associative literal (+3 new rows) | `Value::Map` holds an `AMap` (entries + `default: Option<Box<Value>>`, derefs to the entry vector) in `carc-interp` and `carcilator-rt::dynv`; `AggOp::SetDefault` (elab emits it for `'{..., default: v}`); a read of a missing key goes through `AMap::read`; `assoc_get` (static path) honours it. Generated code changes only for designs with associative arrays (`Value::Map(Default::default())` instead of `Vec::new()`). Test `sem_regress::associative_array_literal_default_is_read_for_missing_keys` |
| `33.3`-`33.6` libraries and configurations (7 rows) | `-libmap <file>` was parsed and dropped; it is passed to slang as `--libmap`. `--top-module lib.cell` reaches slang unencoded. The full LRM 33.6 example (default order, `cfg1`..`cfg4`) and liblist / cell / instance / `use` with parameters now pass (`tests/lrm/c33`, `crates/carcilator/tests/lrm_libmap.rs`). `run.sh` / `judge.py` learned `@SRC@` in `.flags` and the `lib`/`ex` support directories |
| `18.17.5` `rand join (r)` ratio | The ratio was Verilator's "probability of staying with the last production" (1.0 = run one production to the end), the opposite of the LRM (0.0 prefers the shorter remaining sequence, 1.0 the longer). The LRM rule is a weighted pick per step, `r*len + (1-r)*(longest+1-len)`; default 0.5 stays uniform. `--verilator-compat` keeps the Verilator rule (row added to docs/divergences.md). Probe `c18_rjoin.sv`, test `sem_regress::rand_join_ratio_prioritises_short_or_long_sequences`; Verilator's `t_randsequence_randjoin` does not depend on the algorithm |
| `19.7.1` `option.cross_retain_auto_bins` | was ignored (always retained). Key `OPT_CROSS_RETAIN`; with 0 any explicit normal cross bin removes the automatic bins. Probe `c19_cross.sv` (binsof, `&&`, `||`, `!`, `intersect`, `with`, ignore_bins, retention), test `sem_regress::cross_retain_auto_bins_option_removes_automatic_bins` |

## Probed and already passing (rows moved from untested)

`18.5` constraint item forms (inside, `->`, if/else, foreach, unique, soft, `disable soft`, soft overridden by `with`),
extern and implicit constraint prototypes, static constraints, dist inside an implication, randc permutation cycle and
`rand_mode` on a randc (`c18_lrmc.sv`); `35.5` packed struct / `logic` vector arguments, `import task`, pure imports,
`svGetBitselBit` (`c35/dpi_pk.sv`); `35.4` duplicate export name is an error (`c35/diag/dup_export.sv`).

## Still open (smallest forms)

| Row | State |
|---|---|
| `35.5` unpacked struct and fixed-size array DPI arguments (`c35/dpi_comp.sv`) | both engines reject them: `DPI: cannot pass Struct` (interp), `DPI argument of a composite type` (native). Needs a C-layout marshaller: `DpiArg` in `carc-interp/src/dpi.rs` + `carcilator/src/dpi_lib.rs`, the native wrapper in `carc-codegen-native` (`emit_dpi`, the `Rt::Dyn` case) and `carcilator_dpi`. Not started |
| `35.5` open arrays in the interpreter | `DpiArg` has no open array (native passes) |
| `35.5.context-scope-name`, `35.9`, `35.5` other svdpi array calls | unchanged / not probed |
| `7.8.7-assoc-method-arg-narrow` | slang rejects `a.first(k)` with a narrower `k`; needs a slang change |
| `6.6.4.2` charge decay | needs a timer on the net, not started |
| `9.2.2.2.2` `always @*` at time 0 | deliberate Verilator parity (OpenPiton needs it, docs/divergences.md rows 20/65); changing the default needs a decision |
| `33.8` map-file wildcard, `-incdir` and include forms | not probed |
| `18.x` `pure constraint`, random stability across threads, `global-constraint-randc` | not probed |

## Checks

`cargo fmt`, clippy `-D warnings`, `cargo test --release` of the touched crates (carc-interp, carcilator-rt,
carc-elab, carc-front, carcilator) and the xspec check are in the hand-back. Generated code is unchanged for designs
without associative arrays and without `randsequence rand join`.
