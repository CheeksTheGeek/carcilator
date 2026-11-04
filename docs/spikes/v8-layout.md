# v8-layout: generated static code and state layout

Lane v8-layout on lane/v8-layout (from integ/v32, merged with integ/v34 = ddd30ce).

## What Verilator does (read first)
`V3VariableOrder.cpp` `orderModuleVars` (lines 190-250): without multi-threading it only
stable-sorts the members of `Vsim___024root` by "stratum" (the alignment of the variable, arrays
and wide values last) and keeps the source order inside a stratum. It does NOT cluster by use
(that exists only per MTask writer set). So Verilator's L1d advantage is not a clever order: it is
a flat struct, sorted by size, and less state touched per pass.

## State layout (`fieldorder.rs`, A/B `CARC_LAYOUT=old`)
Before: the top state struct `D0` listed the scalars `v<i>` in variable (source) order. Rust reorders a
default-repr struct by alignment, but the `tidy::split_state` groups of 1 500 fields of a big design are
`#[repr(C)]` in declared order (padding up to 34 % in an EL2 group) and neighbours were whatever the source
declared next to each other.
Now (default): the scalar lines are sorted by size class (widest first, arrays last), inside a class by the
cluster of the evaluation order that writes the variable (else the first that reads it, else the first
static clocked unit that touches it, else cold, last); `n<i>` shadows follow their variable.
Unit test: `fieldorder::tests` (3).

## Code quality (A/B switches, all at generation time, output identical)
| rule | switch | what |
|---|---|---|
| limb-moving wide shifts | `CARC_OLD_WSHIFT=1` | `w_shl`/`w_shr` gathered one `w_sel` window per limb (a compare ladder per limb on a run-time amount); now a q/b limb loop. Neutral on OpenTitan, smaller code. |
| wide array rows read in place | `CARC_NO_ARR_ALIAS=1` | `let v: [u64; K] = s.arr[i];` (a `memcpy` call per row, 8 % of OpenTitan cycles in the Keccak cluster `dc1288`) now names the element in place when the unit does not write the array. Costs +0.4 G instructions (re-indexing at each use), saves the memcpy calls. |
| wide locals/arguments read in place | `CARC_NO_LOCAL_ALIAS=1` | `v = l0;` of a wide argument nothing writes copied 200 bytes per loop iteration in `keccak_round`'s bit loops. |
| chain of selects fused | `CARC_NO_SEL_FUSE=1` | `in[x][y][z]` was three selects (`w_sel` of 320 bits, `w_get` 64, `selb` 1) per bit; now one `w_get` of the base at the summed position, guarded (`l2 >= 0 && l2 + w2 <= w1`, else the chain as written). |

## Tests (`crates/carc-codegen-native/tests/layout.rs`, 4)
Each is native == interpreter, static, nothing forced dynamic; the three source-shape tests assert on
`last_source()` and were seen red with the A/B switch set (copies 12 and 1; the chain test asserts the fused
guard text): wide shifts by run-time amounts (green before and after: documents the semantics),
`constant_rows_of_a_wide_array_are_read_in_place`, `a_chain_of_selects_of_a_wide_value_is_one_select`,
`a_wide_argument_that_is_only_read_is_not_copied_per_use`.
(The fieldorder and wide-prelude unit tests were written together with the code, not red first.)

## Measurements (CPU 27, perf stat; machine shared, only quiet windows quoted)
OpenTitan hello, stdout identical to Verilator (0 differing lines) in every row.

| build | task-clock | instructions | L1d misses |
|---|---|---|---|
| integ/v32 base | 18.8 s | 145.4 G | 1.109 G |
| v32 + layout + wshift | 16.7 s (noisy) | 144.8 G | 1.028 G |
| integ/v34 (all switches off) | 5.50 / 5.57 s | 45.7 G | 0.499 G |
| + layout + wshift + array alias (m1) | 5.40 / 5.57 s | 46.1 G | 0.355 G (-29 %) |
| + chain-select fusion (m2) | 5.19 / 5.38 s | 43.8 G | 0.356 G |
| + local alias (m3, all defaults) | 4.39 / 4.41 s (-18 %) | 38.2 G (-16 %) | 0.300 G (-40 %) |
| Verilator (integrator) | 11.4-11.7 s | 78.3 G | 0.48 G |

Small designs, base vs layout (L1d misses): EL2 dhry 19.2 M -> 14.7 M, C906 memcpy 288 M -> 246 M, E906 cmark
800 M -> 550 M, E902 cmark 7.6 M -> 7.2 M; cycles within noise; outputs identical to Verilator ignoring `- ` lines.

Small designs, integ/v32-era base vs final (instructions, L1d misses): EL2 dhry 4.53 G -> 4.48 G, 18.3 M -> 12.8-14.7 M
(cycles 1.47 G both, Verilator 1.59 G); E902 cmark 13.12 G -> 13.10 G, misses equal (cycles 4.62 -> 4.57 G, Verilator
5.85 G); C906 memcpy 11.29 G -> 11.28 G, 262-273 M -> 227 M (Verilator 161 M); E906 cmark 37.8 G -> 37.76 G, 725 M ->
513 M (cycles 15.2 -> 14.9 G, Verilator 17.0 G). Outputs identical to Verilator (ignoring `- ` lines) for all four.

Regress (scheduling filter + case|inside|param|array|wide|struct|unpack|shift|concat|select, 852 tests, no
`t_fork_finish` pass->fail): interp 590 pass, native-only 606 pass, both equal to the baseline TSVs over the same tests
(0 pass->nonpass). Crate tests of carc-codegen-native, `--test-threads 1`: 349 passed, 0 failed, 2 ignored.

## Not done
* `f0_67`/`f0_66` (keccak `function`s over 1 600-bit values) still run 1 600-iteration bit loops, as the
  source says; Verilator unrolls/constant-folds them (`--unroll-count 512` > 320 but the loops are 1 600).
* Array element access still goes through `Vec` (pointer load + bounds check); fixed inline arrays untried.
* Per-cluster field sets by writer-set (Verilator's MTask grouping) not tried; the order is by first writer cluster.
