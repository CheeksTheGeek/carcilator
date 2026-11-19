# v10-arm2s: cold clocked arms emitted by the generator in the two-state unit shape (one merged mark block, no self-wake of a hold, `select_unpredictable`, inlined into `crun`): EH2 dhry_mt -2.3 % instructions, -5.7 % cycles (min of 5), outputs identical to Verilator

Lane v10-arm2s (2026-11-18/19), branch `lane/v10-arm2s` from 75a37efa. Default under `CARC_TIERS=1` (tier S itself stays opt-in). Code: `crates/carc-codegen-native/src/tiers_cold.rs` (new), the cold-arm record in `stat.rs`
(`mk_wrap` returns the outputs structurally, `arm_cold`, emission of `cra<w>_<b>_c`), the use in `tiers.rs` (`rewire`), test `tests/tiers.rs::cold_arms_in_the_merged_two_state_form_stay_exact` (+ `tests/sv/tiers_arm2s.sv`).
Switches: `CARC_TIER_ARM2S=0` (all of it), `CARC_TIER_NOSELF2=0` (keep the self-wake), `CARC_TIER_SELU=0` (keep the `if` of the hold select), `CARC_TIER_ARMINL=<bytes>` (default now 8192, `0` = off).
Scratch `/mnt/ssd/carc-lanes/v10-arm2s` (`bld.sh`, `cmp.sh`, `b/<tag>/` builds, `res/`). Twin = `CARC_TIERS=1 CARC_TIER_HOT=twin`, self-profile trained on `hello`; regions EH2 `v10-eh2t/eh2d.xres` (the dhry recording, tier S 95-99 % of the
evaluations) and `eh2.xres` (hello), Vortex `/mnt/ssd/carc-ia/an2/xres.vortex.txt`, BlackParrot `v10-tiers2/bp.xres`.

## 1. What the 85-instruction arm was (disassembly of `cra12_0_t`, EH2, four enable flops `q <= rst ? 0 : (en ? d : q)`)

The source of a cold arm twin was already the X-free branch of the four-state arm (the generator's `xarm` text: snapshot of the value plane, the unit's fast body, a compare, the marks of a change),
the same shape as the two-state arm. What it still paid, per unit: **its own marks** (`s.dm[20] |= ch & 2; s.cm[12] |= ch & 1`: a `setne`, a neg, two read-modify-writes of the dirty/clocked words, four times per arm),
the **self-wake** (`s.cm[12] |= ch & 1`: the arm marks itself when a flop it holds changes, so the next edge runs the arm again with unchanged inputs), the hold select compiled to a
branch around a load, and 525 bytes of code per arm (936 outlined arms = 490 KB of code, `ic_fill_miss` 1.9 G).

## 2. What was built (generator, not a text pass)

1. **Cold form `cra<w>_<b>_c`** (`stat.rs`, `tiers_cold.rs`). When every unit of an outlined arm has an X-free branch, the generator emits next to `cra<w>_<b>` a second function holding the units' text WITHOUT their per-unit marks
   (copy-in, snapshot, fast body) and ONE mark block at the end: `if (a != ba) | (b != bb) | .. { s.dm[20] |= 0x2; s.cm[12] |= 0x1; }` (outputs with equal marks share one test; different marks: one `uf`/`uc` flag per group and one
   OR per (array, word)). `mk_wrap` now returns the unit's outputs structurally (changed test, marks) for the X-free wrapper. The tier pass takes the text of a COLD twin (guards folded to the X-free branch, `!can_x`)
   from it, and cuts every `_c` function out of the source (`tiers_cold::split`, also when there is no plan). EH2: 914 of 936 generated forms used (the other 22 are hot arms); BlackParrot 50 of 92; Vortex few.
2. **No self-wake of a hold.** The arm's own `cm` bit is left out of the marks of an output it only re-reads as a hold (`tiers_cold::hold_only`): every read of `s.qv<v>` by the arm's units is the single load of a unit that is
   only the "then"/"else" value of one `vR = if vC != 0 { vA } else { vB };` whose result is only stored back into `s.qv<v>` (the snapshot is outside the unit). EH2: 1817 self-wakes left out.
3. **`select_unpredictable`** for that select between locals (`std::hint`, a conditional move instead of a branch around a load).
4. **Inlining of the cold twins into `crun<w>_t`** (v10-arms2's `CARC_TIER_ARMINL`) is now default (8192 bytes per arm): with 306 instead of 525 bytes per arm it pays (section 4); it was neutral before.

## 3. Exactness (each difference from the per-unit four-state form)

* **Merged marks.** The marks are ORs of constants into dirty/clocked/output words and nothing between the units of an arm reads them (`hoist_wide_snaps` relies on the same fact), so setting them once at the end sets exactly the bits
  that setting them after each unit would. Each output is compared with the snapshot its own unit took, at the end instead of right after the unit: if the unit changed it and no later unit of the arm restored the old value
  the compare fires as before; if a later unit restored it the variable ends the arm unchanged and no reader needs waking (the readers run after the arm); a later change is seen by that unit's own compare. So a variable whose
  value at the end of the arm differs from its value when its first writer started fires its marks. Wide and array outputs, `CARC_PROF_UNITS`, units with inline array commits, a unit with a `let c = &mut k.ctx` prefix and any unit
  without an X-free branch make the whole arm keep the old text (`arm_cold` is false for the bit).
* **Self-wake.** The arm bit means "an input changed since the last run". If `q` is read only by its own hold select, `f(inputs, f(inputs, q)) = f(inputs, q)` (the select returns `vA`, `q`, or a constant of the reset path, and `vC`/`vA` do
  not depend on `q`: it is read once and the read goes only into the select), so a re-run with unchanged inputs stores the same value; every OTHER reader of `q` (another unit of the arm, another arm) keeps its mark, and a unit
  that reads `q` any other way (a counter `q + 1`, a second read, a hold whose value feeds something else) fails `hold_only` and keeps the self-wake (`tiers_cold::tests`, `tiers_arm2s.sv` has one). Tier G's text is untouched, so
  after a deopt the arm self-wakes there as before. The bit is dropped only from the arm's own wrapper in tier S.
* **`select_unpredictable`**: same value as the `if` (both operands are locals, no side effects).
* **Inline**: an attribute.

## 4. Measurements (build = twin, trained on `hello`; CPU 7 with 23 idle, builds on 6,22; `perf stat`, interleaved, min of 5 (EH2) / 3-4; machine load 16-20 from other lanes: cycles carry +-2 % of layout noise per build, instructions are exact)

stdout md5 (without the `$finish` line) is identical for Verilator, base and the new build on EH2 dhry_mt and dhry. `base` = 75a37efa.

| EH2 dhry_mt +iterations=1500, dhry region (tier S, `eh2d.xres`) | cycles G (min of 5) | instr G | ic_fill_miss G | branch-miss G |
|---|---:|---:|---:|---:|
| Verilator | 32.41 | 77.10 | 1.23 | 0.032 |
| base | 31.70 | 80.75 | 1.89 | 0.083 |
| merged marks + no self-wake | 30.84 (-2.7 %, 4 runs) | 79.70 | 1.80 | 0.093 |
| + `select_unpredictable` | 30.27 | 79.43 | 1.46 | 0.089 |
| merged marks + inline (no selu) | 30.38 (4 runs) | 79.20 | 1.19 | |
| **all (default)** | **29.89 (-5.7 %)** | **78.89 (-2.3 %)** | **1.15** | 0.092 |
| merged marks only, self-wake kept (`CARC_TIER_NOSELF2=0`, 3 runs) | 31.60 | 79.72 | 1.64 | 0.093 |

| EH2 dhry, dhry region | cycles G | instr G | ic_fill_miss G |
|---|---:|---:|---:|
| Verilator | 19.06 | 44.50 | 0.79 |
| base | 15.02 | 38.04 | 0.69 |
| **all (default)** | **14.45 (-3.8 %)** | **37.26 (-2.1 %)** | 0.37 |

`cra12_0_t`: 0x20d -> 0x132 bytes, about 85 -> 45 instructions on the common path (the four-flop arm).
Instruction attribution (perf, 300 iterations): `cra*_t` 539 -> 410 samples of 9.1 k (5.9 % -> 4.5 %) before the later steps; the cycle gain is mostly the instruction cache (ic_fill_miss 1.89 -> 1.15 G: 936 arms x 220 bytes less code and no call).
The self-wake alone is worth about nothing in instructions (79.717 vs 79.703 G, as v10-arms2's upper bound said: -1.6 %) and the cycles of the runs with and without it are inside the noise.

| hello region (`eh2.xres`, tier S almost never entered) | cycles G | instr G |
|---|---:|---:|
| EH2 dhry_mt base / default | 34.35 / 34.15 | 85.18 / 85.15 |
| EH2 dhry base / default | 15.81 / 15.69 | 40.53 / 40.51 |

| BlackParrot 1x1 cmark (`+init_mem=prog.mem +iterations=1`), 50 of 92 outlined arms in the cold form, 61 twins inlined | cycles G (min of 5) | instr G | ic_fill_miss G |
|---|---:|---:|---:|
| Verilator | 14.21 | 40.59 | 0.019 |
| base | 17.57 | 46.346 | 0.079 |
| default | 17.58 | 46.345 | 0.067 |

stdout md5 equal to base and Verilator (`[BSG-PASS]`). No change: BlackParrot's clocked work is hot arms (234 hot arm twins) and small inline arms.

| Vortex mini saxpy (`+iterations=1`), 34 of 87 generated forms used (40 self-wakes left out), 44 twins inlined | cycles G (min of 5) | instr G | ic_fill_miss G |
|---|---:|---:|---:|
| Verilator | 26.46 | 76.25 | 0.001 |
| base | 32.46 | 67.063 | 0.349 |
| default | 32.07 (-1.2 %, inside the noise of 0.4 G) | 67.096 (+0.05 %) | 0.326 |

stdout md5 equal to base (633 `%Error` X-assertion lines, as before; Verilator prints none of them).

## 5. Not done, and why

* The arms that stay INLINE in `crun<w>` (an arm of at most 4096 bytes of unfolded text is not outlined) keep the per-unit marks: the cold form is attached to the outlined `cra` function only. BlackParrot has 92 outlined arms of its
  clocked units and Vortex's cold arms already cost what the two-state ones do (v10-carm), so there is no gain to expect there; it would need the same record keyed by arm text inside `crun`.
* The remaining clocked excess of EH2 is the dispatch (`crun<w>_t`: about 20 instructions per arm run, 7 % of the cycles, the same loop as the two-state `crun`) and the comb walk (`dw_t`/`dc_t`, 70 % of the instructions), which this lane does not own.
* Hot arms (`tiers_arm.rs`) and wide/array outputs are unchanged.

## 6. Tests and checks

* `tests/tiers.rs::cold_arms_in_the_merged_two_state_form_stay_exact` (`tiers_arm2s.sv`: four enable flops with an async reset, a counter (self-wake kept), hold-only flop, four hold selects the generator drops the self-wake of,
  a wide register with a partial NBA next to a hot arm, X coming and going through `h` (deopt in the middle of an edge); regions `hot:h`, `allcold`, `rand:4`, `hot:h,k`, `hot:w`; fuzz seeds 1-3 with X and 0 initial values and forced mid-edge deopts;
  every arm outlined; native == interpreter, `CARC_XB_CHECK=1`; the merged text must be in the source with the switch on and absent with `CARC_TIER_ARM2S=0`) and `tiers_carm.sv` under the same: ok.
  `cargo test --release -p carc-codegen-native --test tiers`: 18 passed, 1 ignored (the dump helper). `--lib tiers_cold`: 6 passed (merged text, hold analysis incl. the real EH2 unit text, `select_unpredictable`, the cut of the `_c` functions).
* xspec corpus, `CARC_TIERS=1 CARC_TIER_HOT=twin CARC_TIER_REGION=rand:5 CARC_TIER_FUZZ=2 CARC_TIER_EVERY=2 CARC_XB_CHECK=1 CARC_CRUN_OUTLINE_BYTES=1` (every arm outlined, so the merged form is in every design with a clocked arm), in two parts
  (the first killed after 61 passes to free CPUs for the measurement, the second with `--skip` of those): **240 passed, 13 failed, 2 ignored; the 13 are exactly the source-shape tests of v10-carm section 3** (no native != interpreter divergence).
  With the final code (select_unpredictable, default inlining) the clocked-arm part of the corpus (filters `clock arm nba commit`, same knobs): 18 passed, 1 failed (`the_clocked_arms_of_instances_of_one_module_are_one_function`, one of the 13).
* `cargo fmt --all`, `cargo clippy --release -p carc-codegen-native --all-targets -- -D warnings`: clean (the cold-arm records are type aliases).
