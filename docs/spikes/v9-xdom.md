# v9-xdom: X-dominance guards on LRM Servant (negative: code in, off by default)

Lane v9-xdom (2026-11-16), branch `lane/v9-xdom` from 89328291. Servant qerv dhry `+iterations=1500` (and `100` for the counters), LRM default, CPU 11 with 27 idle, interleaved, min of 3-5.
Base = 89328291: 47.90 G cycles, 156.23 G instructions, 65.8 M branch misses (the integrator's 48.1 / 156.3). Harness builds: 14 Servant (13 s each); no other design built, because the switch is off by default (default build: instructions identical to base, 156.2262 G, cycles 47.93 vs 47.90 G).

## 1. Instrument (`CARC_XSPEC_STATS=3`, new): slow unit runs whose output is known

After a unit's four-state body the wrapper tests the X-present bits of the variables it writes (`quad::xs_out`, line `XSOUT`). 100 iterations, 49.77 M slow unit runs:

* 19.1 M (**38 %**) leave every written variable known; 30.7 M leave an unknown bit.
* Largest known-output groups (runs): `u0_271` csr mcause 2.1 M of 3.8 M, `u0_268` csr_out 1.70 M of 1.70 M, `u0_255` rf_csr_out 1.49 M of 1.49 M, `u0_105` rf_wreq 1.30 M of 1.30 M, `u0_17` ram.we 1.21 M of 1.21 M, `u0_216` new_pc 1.08 M of 1.08 M, `u0_239` 1.14 M of 2.05 M, `u0_242` 1.11 M of 1.64 M, `u0_27` 0.92 M of 2.60 M.
* All of the pure-known units are the same three shapes: `x & {W{known_enable}}` (replicated mux of constants, then AND), `known_mask | x`, and `sel ? a : b`. The always-unknown units (`u0_235` result_lt/eq, `u0_264`, `u0_245`, `u0_244`, `u0_266`, `u0_204`) really compute X from the RF RAM's `'x`: nothing can make them fast.
* The cluster guard (dc9, dc12, ...) stays slow whenever any unit input is X; a slow cluster runs its units one by one through their own entries, so unit-level dominance cannot give a cluster back its fast branch (cluster slow 20.0 M runs, fast 16.0 M; 7 of 16 clusters hold a persistently X variable: mcause, mstatus, add_cy_r).

## 2. Implementation (all opt-in: `CARC_XDOM=1`, generation time; `CARC_NO_XDOM=1` wins)

* `fast.rs`: `lazy_dom_operand` (v9-dom, `&&` `||` `&` `|`) generalised into `lazy_dom_side`, plus `lazy_dom_mux` (`c ? a : b`: the reads only arm `a` computes are irrelevant when `c` is known zero, arm `b` when non-zero; the select's own reads stay on the entry guard, so `c` is known). Exact: a test fires the four-state body exactly when the dominated operand's unknown bits are not dominated; an X select is never skipped (it is on the entry guard) and still merges per LRM 11.4.11 in the four-state body.
* The tests are collected (`lazy_pending`) and emitted as **one** non-short-circuit branch before the first store (v9-dom emitted one branch per operand, which doubled the branch misses). Scalars are included (`CARC_XDOM_NOVARS=1` restores arrays only); the counters of v9-dom are `CARC_XDOM_ADAPT=1`.
* `stat.rs`: the lazy body is a **second** fast function `<unit>_fl` of single-block comb units; the clusters' guards, `recs`, `fbody` and the inlined bodies keep the plain `_f` and the full tests (a lazy test leaving a cluster's fast branch costs a redo of the cluster: +13 % cycles when tried). The wrapper becomes `entry_tests ? _s : (lazy_var_bit_set ? (out_bit_set ? _s : _fl) : _f)`; `out_bit_set` (the unit's written variables held an unknown bit at its last run) sends the units that would bail anyway straight to `_s`.
* Counters: `CARC_XDOM_STATS=1` (`quad::xdl`, line `CARC_XDL unit= runs= bails=`).
* Reducer: `xspec_dom.sv` gains mux, X-select and replicated-enable cases; `a_deciding_operand_makes_the_other_operands_unknown_bits_irrelevant` runs native == interpreter with `CARC_XB_CHECK=1` for `CARC_XDOM=1`, `+CARC_XDOM_ADAPT=1`, `+CARC_XDOM_NOVARS=1`, and checks `_fl` exists only with the switch. Green.

## 3. Experiments (Servant qerv dhry 1500; cycles min, instructions, branch misses; base 47.9-48.0 G / 156.23 G / 65.8-68.8 M)

| # | variant | cycles | instr | misses |
|---|---|---:|---:|---:|
| 1 | v9-dom as committed, scalars + static (`CARC_XDOM_VARS=1 CARC_XDOM_STATIC=1`) | 53.3 G (+11 %) | 158.08 G | 112 M |
| 2 | + mux, tests in the shared fast body, one branch per operand | 54.3 G (+13 %) | 156.12 G | 115 M |
| 3 | lazy body only in the standalone entry (`_f` of clusters plain), one branch per operand | 52.0 G (+8 %) | 155.17 G | 101 M |
| 3b | same, tests merged into one branch before the store | 51.8 G (+7.6 %) | 165.55 G | 78 M |
| 4 | + entry takes `_fl` only while a tested variable has its X bit (`lz`) | 49.7 G (+3.1 %) | 157.75 G | 72 M |
| 5 (committed) | + predictor `out_bit_set` -> `_s` | 49.14 G (**+2.6 %**, five-run min; 49.35 G median vs 48.16 G) | 155.91 G (-0.2 %) | 71 M |

Counters (100 iterations): wrapper four-state runs 49.77 M -> 20.39 M, lazy runs 17.7 M of which 4.5 M still bail (25 %; without the predictor 31.5 M runs, 16.8 M bails = 53 %). Per unit the lazy test is either a clean win (`u0_17`, `u0_216`, `u0_268`, `u0_105`, `u0_217`: 0 bails) or a loss (`u0_235`, `u0_264`, `u0_244`, `u0_245`, `u0_266`, `u0_204`, `u0_243`, `u0_219`: 100 % bails, genuinely X).

## 4. Why it does not pay (stop rule: 3+ negatives, handed back)

* A converted unit saves only its own `_s` body; the slow *cluster* sequence (`dc*_x`: output snapshots, `xne` compares, flip flags, `xflip`) around it still runs whenever the cluster guard fires, and the cluster guard cannot hold a data-dependent dominance condition (it is bitmap word tests). Of the 16 G cycle gap B, the unit bodies are the smaller part: removing 12.6 M of 49.8 M slow unit runs (25 %) moved instructions by -0.2 %.
* Each dominance test costs loads + compares on every run that reaches it, and a mispredictable branch (the bitmap bits flip about once per clock): 1.0-1.5 % instructions for the tests, 4-6 M misses.
* What the data say would help (not done here, other lanes): shrink the cluster slow sequence itself (v9-xclus), and the 38 % known-output share is concentrated in 5 units that could be handled by a *static* rule only if their enable were a primary input; here the enables are computed.

Not run: the EL2 / E902 / BP1x1 comparisons, because the default build is byte-identical in behaviour to base (instructions equal to 4 digits on Servant); v9-dom already measured the opt-in form on EL2 (+1.4 %) and BP1x1 (neutral).
