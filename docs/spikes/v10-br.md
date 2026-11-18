# v10-br: where the four-state branch misses are (Vortex saxpy), and why three exact-looking levers do not move them (hand-back after 3 negatives)

Lane v10-br (2026-11-18), branch `lane/v10-br` from 291e025c. No codegen change landed (the one experiment knob was reverted). Tools: `tools/bench/v10br/` (`lbrM.py`, `lbrK.py`, `srcM.py`).
Measurements: Vortex mini saxpy `+iterations=1`, CPU 9, interleaved, stdout md5 (without `- ` lines) equal to the base on every row (633 X-assertion lines).

## 1. Method (precise, per branch site)

`perf record -j any,u -e ex_ret_brn_tkn:u -c 50021` under `setarch -R` records the last 16 taken branches per sample, each flagged `M` (mispredicted) or `P`.
Counting the `M` entries and scaling by 50021/16 reproduces the PMC total (twin: 66 628 `M` entries = 208 M against `branch-misses:u` 0.219 G), so the
attribution is per site, not per skid-shifted sample. A site maps to the generated-source line with `llvm-symbolizer --inlining` on a `CARC_DEBUG_LINES=1` build (the
innermost generated frame; the outermost one would charge every inlined cluster body to the dirty-bit test that calls it). Only TAKEN mispredicted branches are seen
(a predicted-taken, not-taken one is not in the LBR), so the shares below are lower bounds for conditional branches.

## 2. Attribution (share of the mispredicts on the twin build, `CARC_TIERS=1 CARC_TIER_HOT=twin`, 58.7 k `M` entries on the debug-lines twin)

| class | share | kind |
|---|---:|---|
| `crun<W>_t` `match b` (clocked-arm dispatch, one site per word) | 23.7 % | indirect `jmp`, **41-54 % of its executions mispredict** |
| `ccm<W>` `match b` (commit dispatch) | 5.0 % | indirect `jmp` (25-39 %) |
| `dw<W>_t` dirty-bit tests (`if dm[w] & bit != 0 { .. dc(); }`) | 18.7 % | `jcc` |
| `dw<W>_t` group tests (8 clusters behind one test) | 5.9 % | `jcc` |
| plane unit bodies `u*_s`, `u*_p*`, `u*` (`if v.is_one() { break 'l }` control flow, selects) | 16 % | `jcc` (about 7.4 k of the entries are SV `if`/`case` break chains) |
| `xbp` (`if xb[b] != on { xflip }`: the X-ness of a variable changed) | 3.4 % | `jcc` |
| arm outlines `cra*`, `crun` loop/commit tails, `dc*`, `dc*_x`, kernel/RT | ~27 % | scattered over about 4 400 sites (the top 300 sites carry 61 % of the dw misses) |

By branch kind: 69 % conditional, 28 % indirect `jmp`, 1 % ret. Default LRM (base2): dw `jcc` 35 %, crun indirect 18 % (+ 7 % jcc), `u*_s` 13 %, `cra*` 7 %, `ccm` 6 %.
Two-state (`--two-state`, 0.113 G): `crun` indirect `jmp` 12 k + jcc 8.7 k, `dw` jcc 11.8 k, `dc` 3.1 k, `ccm` 2.8 k of 45.7 k. So about 40 % of the two-state misses are
the SAME clocked-arm and dirty-bit gating as in the four-state builds (engine misses); the four-state build adds about +11 k in `dw` and +13 k in the plane unit bodies / `xbp` / `cra`.

## 3. Experiments (Vortex saxpy, LRM default, quiet CPU 9; base = this commit's LRM build: 37.8-38.1 G cycles, 77.83 G instr, 0.240 G branch misses)

| experiment | cycles G | instr G | branch-miss G | verdict |
|---|---:|---:|---:|---|
| `CARC_DISPATCH_SEQ=1` (existing opt-in: crun/ccm as a chain of bit tests instead of `match`) | 38.5-39.1 | 78.67 | 0.260 | **worse**: +2 % cycles and +8 % misses. The wake bit of an arm is data (its inputs changed or not), so the tests mispredict as often as the table did, and every arm pays one |
| all clocked units run at every firing of their clock (no wake test; knob `CARC_ARM_ALWAYS_SZ=100000`, reverted) | 58-61 | 127.9 | 0.238 | the crun `jmp` sites stop mispredicting (below the 100-entry reporting floor) but the misses move into the arm bodies (value-change dependent branches) and the instructions grow 1.64x. Upper bound for "remove the wake test": negative |
| same for units of at most 24 values (almost every arm is that small) | 59.4-60.1 | 125.9 | 0.284 | worse |
| LLVM `-phi-node-folding-threshold=8` (more speculation into selects) | 38.6-38.9 vs 39.8-39.9 same session | 77.86 | 0.2467 vs 0.2473 | no change in misses (the cycle delta is session noise: the machine was loaded) |
| LLVM `-x86-cmov-converter=false` | 37.8-38.1 | 77.83 | 0.2395 vs 0.2397 | no-op |

## 4. Why nothing moves (and where a real lever would have to act)

* The mispredicts are activity entropy, not predictor capacity: with every arm forced to run the arm-dispatch sites predict, the same number of mispredicts reappears at the next data-dependent
  decision (the value-change branches inside the arm bodies, the dirty bits they set). Removing a gate in one place moves the miss to the next consumer of the same data. Verilator
  has 0.043 G because it has no per-cluster gating at all, which costs it executed work that this engine skips (the 1.9x instruction gap of the all-always build).
* The two biggest classes (clocked-arm `match`, dirty-bit tests: 53 % together) are exactly the gating that v8-bpperf3 (bit tests over a table), v8-bpperf4 / v9-chgreg (unconditional cheap
  clusters, default off) and v9-dense already tuned. This lane's SEQ and always-run runs confirm that those choices are at their optimum for Vortex.
* Four-state specific, and the only classes left with a plausible exact lever: the plane unit bodies' SV `if`/`case` break chains (16 %, labeled blocks that LLVM cannot turn into selects because the
  arms hold stores and `xbp` calls) and `xbp` (3.4 %). A lowering of a pure-value `if (c) a = x; else a = y;` to a plane select (`Qn::select(c.is_one(), x, y)`, both arms evaluated) would remove the branch only for units whose
  arms are side-effect free; that needs a CIR-level pass (the units are structured blocks by the time `stat.rs` prints them) and its ceiling is about 16 % of 0.22 G = 35 M misses, about 0.5 G cycles (1.4 %).
  Not built: it is a lane of its own and below the 3 G the brief hoped for.
* Gap accounting: of the 3 G cycles that the brief attributes to branch misses (0.218 G vs 0.043 G), about 40 % are the engine's gating (shared with our two-state build, which Verilator does not have) and about 25 % the plane
  unit control flow and `xbp`; none of it is removable by a code-shape change that keeps the gating.
