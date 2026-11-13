# v9-xfree: per-unit X-free proof and plane-direct trigger sampling (bench tricks #3 and #5): both closed by measurement

Base 19caf7f3 (lane/v9-xsched2 tip + v9-bench probes). Counts are `instructions:u` (exact); no cycle claim is made. Scratch: `/mnt/ssd/carc-lanes/v9-xfree` (deleted at hand-back).

## 1. Trick 3: the census says the proof has nothing to prove

`carc_schedule::xfree` (new, `CARC_XFREE_CENSUS=1` prints the tiers at plan time) is the structural proof the brief describes, as a greatest fixed point over cells like `zfree`:
a four-state variable of the one instance is X-free when it has a **known declaration initialiser** (LRM 6.8 Table 6-7: anything else starts as X, and a reset that dominates the reads
is dynamic knowledge, not a structural fact) and every store to the **whole** variable is of an X-free value (a constant or parameter without X/Z bits, a value of two-state type, a read of
an X-free cell, `===`/`!==`, an operator over X-free operands with no division, modulo, `**` or select that can leave its operand, a conditional of X-free operands). Nets are never candidates
(a net starts as Z, LRM 6.6); a top port, `public`/`forceable`, DPI export, an incomplete or non-plain unit drops the cell. The upper bound ("sound" set minus the initialiser requirement)
is printed beside it so that the cost of the first-value rule is visible.

| design (LRM default, plan after flatten) | four-state bit-vector cells | with a declaration initialiser | proven X-free | upper bound without the first-value rule | units | clocked units | clocked units whose reads and writes are all X-free (sound / upper) |
|---|---:|---:|---:|---:|---:|---:|---:|
| XuanTie-E902 default | 7 744 | 5 | **4** | 368 | 14 810 | 868 | 0 / 0 |
| XuanTie-C906 default | 30 723 | 5 | **4** | 2 365 | 47 714 | 3 572 | 0 / 0 |
| VeeR-EH1 default (stock testbench; the census does not run the model) | 10 739 | 0 | **0** | 797 / 6 095 (two plans) | 13 478 / 7 880 | 1 496 | 0 / 1 |
| VeeR-EL2 default | 15 422 | 1 | **0** | 1 510 | 18 799 | 2 298 | 0 / 1 |
| BlackParrot 1x1 | 28 508 | 137 | **137** (all clock/testbench scaffolding) | 1 240 / 4 971 (two plans) | 55 956 / 63 310 | 2 317 | 0 / 0 |

The four cells of E902/C906 are the testbench clock and its counters. No clocked unit of any of the five designs reads and writes only proven cells, so the two-state wrapper, one-plane
storage and two-state body are applicable to nothing. Even the upper bound (the cells whose stores never produce X, ignoring that the register starts as X) leaves 0 or 1 clocked unit
with all reads proven: every flop in these cores reads at least one register that is X until reset. The brief's rule "stop if the count is tiny because the sources are four-state `logic`
everywhere" applies, and the item stops here; no rule was added to the generator. (Note on the BlackParrot row: the generator plans a design several times, the log has one census block per plan, and a plan that still holds more than one instance prints "not a single-instance design" instead
(BlackParrot: two blocks and one such line); the table gives the block(s) that printed.)

The probe `v9b_crun_x.sv` (9.76 G against 3.85 G) is a design whose flops have declaration initialisers (`reg r = 0`), which is exactly the shape the proof accepts and none of the real
benches has. What would make the real designs' flops X-free is not structure but the reset sequence (a flop's first value is dead after reset), which is a dynamic fact: the lanes that
tried to use it (v9-xsched, v9-xsched2, v8-xlive, v9-xram) are the do-not-repeat list.

Reducer: `tests/xspec.rs::structural_x_freedom_needs_a_known_first_value_and_x_free_stores` (`tests/sv/xfree_cells.sv`: counters, `===`, a mux, a flop without initialiser, a flop storing an X cell,
a division by a variable, a select that can leave its operand, a reader of an unproven cell, a part store; the proven set is exact) is green, and red with `CARC_XFREE_UNSAFE=1`
(every cell declared free). It also found a defect in my own first version of the test: the optimiser removes stores to variables nothing observes, so the design must `$display` them.

## 2. Trick 5: static_eval is no longer where the cost is

The v9-bench shares (static_eval 24 % of C906, 38 % of EH1 asic) were taken before v9-xsched's `trigfast` (a one-plane sample when the unknown bit is clear, `CARC_NO_TRIGFAST=1`) and
the four-state bit-copy aliasing of triggers. The fresh profiles on this base (`perf record -e instructions:u -c 1000003`, class by symbol):

| model (LRM default, free build of the generated crate) | instructions:u | `static_eval` | `static_eval` in two-state (same design, v9-xsched / v9-bench) |
|---|---:|---:|---:|
| EH1 asic dhry `+iterations=300` (TRST testbench) | 13.031 G, 13.6 M branch misses | **11.7 %** = 1.52 G | 1.09 G (= 5.44 G / 1 500 iterations of v9-xsched) |
| C906 memcpy `+iterations=700` | 43.171 G, 625 M branch misses | **2.84 %** = 1.2 G (v9-bench: 24 %, 118 G of 490 G at 7 000) | 4 G / 7 000 iterations |
| probe `v9b_trig_pack.sv` | 9.116 G (v9-bench: 13.40 G) | 41.6 % = 3.79 G | 3.31 G of 6.61 G |

* The probe gap of 2.5 G to the two-state build is `crun0` (3.66 G against 2.03 G: item 8's territory), not trigger sampling (+0.5 G).
* In EH1 asic, 80 % of `static_eval` is the dense sample block of 908 triggers, 11 instructions each in the fast branch (`movzbl` value plane, `movzbl` tp, `and`, `testb` unknown plane + cold `jne`,
  `cmp`, `setne`, `and`, spill of the flag, store of tp); the two-state sample is 8. What a plane-direct sample could remove is the unknown-plane test (2 of the 11; v9-xsched measured the bitmap form
  of it negative) and at most one more instruction by encoding X and Z as one state. That bounds the whole item at about 0.4 G of EH1's 13.0 G (3 %) and about 1 G of C906's 43 G (2 %), against
  gaps to Verilator of 5.2 G (13.03 against 7.8 G) and 15 G (43.2 against 28 G). A chunked X test, sampling on marks (`CARC_TG`, sparse) and per-sample bitmap tests are all on the do-not-repeat list.
* The remaining trigger-side cost is the `fw[w] |= (t as u64).wrapping_neg() & mask` statements (407 in EH1) and the 880/449 trigger-count ratio, which belongs to the planner (v9-xsched).

No code was written for item 5: its pre-xsched estimate (250 G) was real on the old base and is gone on this one.

## 3. Where the cost is instead (EH1 asic default, same profile)

`dw0`..`dw8` dispatch words 30 %, `u0_6118_f` 4.9 %, `crun*` about 13 % (the ten largest), `static_eval` 11.7 %, `dc*_x`/`_s` slow paths about 3 %. The probe's gap and EH1's `dw*` + `crun*` (item 8's wrapper,
the dirty-walk) are the two classes that still sit well above the two-state build.

## 4. Changes

* `crates/carc-schedule/src/xfree.rs` (new): the proof and the census; `CARC_XFREE_CENSUS=1` (plan time), `CARC_XFREE_UNSAFE=1` (reducer), `CARC_XFREE_DEBUG=1`. Not consumed by the generator.
* `crates/carc-codegen-native/src/stat.rs`: one call to the census after the analysis (returns at once without the switch). Generated code of every configuration is byte-identical to the base.
* `tests/xspec.rs`, `tests/sv/xfree_cells.sv`: the reducer above.
