# v10-tiers2: static widening of the X region (Vortex saxpy deopts 88 089 -> 0) and the exact straight-sequence hot twins: exact, but NOT faster (Vortex saxpy -6.6 % instructions, no cycle gain; BlackParrot cmark +9 % instructions), so opt-in (`CARC_TIER_HOT=twin`)

Lane v10-tiers2 (2026-11-18), branch `lane/v10-tiers2` from 7f980ce2 (v10-tiers merged). Default off (`CARC_TIERS=1`). Code: `crates/carc-codegen-native/src/tiers_hot.rs` (new),
`tiers.rs`, hooks in `stat.rs`, `sshare.rs`, `ceil.rs` (helpers made `pub(crate)`). Tests `tests/tiers.rs` (+2 sv files). Scratch `/mnt/ssd/carc-lanes/v10-tiers2`.

**Measurement caveat.** The machine ran at load 50-77 during every measurement (other lanes), so cycle counts below are noisy (+-10 %, runs of one build differ by 4 G).
Instruction counts are deterministic and are the reliable column; cycle minima of 3 interleaved runs on CPU 9 are given where useful.

## 1. Region misses: static widening (default on under `CARC_TIERS`, `CARC_TIER_BIRTH=0` turns it off)

* Why `decode.op_type` goes X: `VX_decode.sv` starts the `always_comb` with `op_type = 'x` and the `case` has `default:;` arms, so any opcode `hello` never decodes
  (saxpy's first FP / non-`hello` instruction) leaves `'x` in it. The writer unit `u0_2550` has no fast body (`unit u0_2550 has no fast body: constant with X or Z bits`). The BlackParrot
  `fwd_mux_oh.data_o/data_masked` are different: X data flowing out of the never-written FP register file through a one-hot mux (no X-creating operation in their writer).
* Rule: a variable written by a unit with no fast body (the emitter's `XBIRTH` / refusal: a constant with X/Z bits, an out-of-range select, ..; design section 4) is hot.
  `stat.rs` reports the written variables (`tiers::note_birth`), `tiers::hot_fn` adds them to the recorded region.
* Vortex mini: 89-97 such variables, 64 of them outside the recorded region (cold 6242 -> 6178 of 11013). Saxpy: **G->S 88 090 / deopts 88 089 -> G->S 1 / deopts 0**, 99.4 % of the evaluations in S;
  the output is byte-identical (633 `%Error` lines as the base, `TEST PASSED`). sgemm: 2 entries, 1 deopt (`cache_mshr.entries.prev_..`, a data-dependent variable).
* BlackParrot 1x1 cmark: the rule widens by only 7 variables; the 75 deopts (`fwd_mux_oh.*` 66) remain: that X is data flow from a region variable, not an X-creating operation. The static
  closure "a unit that reads a hot variable makes its outputs hot" would catch it but turns most of the design hot (3 750 of Vortex's plane units read a hot variable); not built. S is
  still 99.6 % of the evaluations there, so the 75 deopts cost nothing measurable.

## 2. Hot cluster twins (`CARC_TIER_HOT=twin`)

Design as built (`tiers_hot.rs` module doc): the twin of a hot cluster is ONE straight sequence; `xb` of the HOT bits is always set while S runs (entry sets them, exit rebuilds them from the planes
(`tier_rebuild`), `xflip` ignores clears of hot bits in S, so G text reached from S stays exact); a unit is *plane* (inlined `_s`) when it has no two-state body, a bail, reads a hot variable / hot array
or a cold variable that a plane unit of the same cluster stores (fixpoint `WC`), else *fast* (inlined `_f`, `xbc` of a hot bit `true`, of a cold bit `false`, of a `WC` bit real). The store of the unknown plane of a
cold variable by a plane body is the checked store (`let ux = e; if ux != 0 || s.tdeopt { qx = ux; xbp(s, B, ux != 0) }`: nothing is stored while it stays known; the `xbp(true)` raises the deopt flag); `WC` variables keep real bitmap tests
so units after a mid-cluster store see the exact bit (the FOLD caveat of v10-tiers, handled statically per cluster, no abort/re-run); the output unknown-plane compare covers hot outputs, wide `WC` ones, and compares `qx != 0` for narrow
`WC` ones (they were zero at entry), nothing for other cold outputs. Reads of cold variables outside `WC` fold to a known value (`ceil::fold_reads`). Every site this pass does not recognise keeps tier G's text (still exact);
clusters with `_qc` units or an inline slow sequence run tier G's code. `CARC_XB_CHECK` verifies the cold bits exactly and the hot bits as a superset while S runs. sshare is off under `CARC_TIERS` (the twins need each unit's own body).
Bug found on the way (xspec `xbody_qacc`): `{ let nz = qa3.to_planes(&mut qv, &mut qx); xbp(s, B, nz); }` has a side effect (it IS the wide store): dropping a hot xbp block must keep the expression.

Vortex mini: 515 hot twins of 1204 clusters (194 stay tier G: 84 `_qc`, 110 inline), 6 847 plane units / 1 463 fast units; plane because no fast body 133, reads hot 3 750, hot array 2 333, reads `WC` only 631; 1 684 cold variables real;
2 836 checked stores; 5 942 `xbp` removed. BlackParrot: 427 hot twins (186 stay G), 3 234 plane / 1 036 fast units.

| build (all trained on `hello`, region from the training run, CPU 9) | cycles G (min of 3, loaded machine) | instr G | notes |
|---|---:|---:|---|
| Vortex saxpy, v10-tiers + birth rule (default) | 38.1 (quiet) / 40.4 | 78.27 | 1 entry, 0 deopts |
| Vortex saxpy, `CARC_TIER_HOT=twin` | 40.5 | **73.14** (-6.6 %) | 0 deopts, output identical |
| + `CARC_TIER_DUAL=1` (plane units test their hot inputs at run time) | 43.3 | 74.79 | worse: hot inputs are unknown most of the time |
| Vortex sgemm, default / twin | 54.1 / 54.1 | 89.34 / 90.38 | 1 deopt |
| BlackParrot cmark, base LRM | 23.2 | 44.91 | |
| BlackParrot cmark, default tiers | 22.7 | 44.74 | 75 deopts |
| BlackParrot cmark, twin | 24.9 (22.4-25.4) | **49.09** (+9 %) | `[BSG-PASS]` |
| BlackParrot cmark, twin + dual | 20.4-20.8 (base 19.4 same session) | 49.83 | |
| reference: Verilator / our two-state / the inexact recipe | 26.5 / 18.25 / 23.7 | 76.3 / 38.7 / 48.8 | v10-light2 |

## 3. Why the exact twins do not reach the recipe (24 G / 49 G instructions)

* The recipe's speed is partly inexact by construction: its hot variables are the stores of the hot-list units **intersected with the recorded region** (572 variables) and every other read of an unknown plane folds to ZERO,
  including the 4 000 region variables that are X-stuck (never stored by a hot unit): the X they hold is simply ignored. The exact version must run every unit that reads such a variable in plane form (3 750 units) and treat
  what they store as possibly unknown (`WC`, checked stores). That is the 73 G (vs 49 G) of instructions: ~34 G of the comb work is plane bodies (v10-ceil: ~80 instructions per plane run).
* On BlackParrot the dual path of tier G is better than a straight plane sequence: most runs of a hot cluster there have X-free inputs (G's fast branch), and a run-time per-unit test (`CARC_TIER_DUAL=1`) costs as much as it saves.
  A cluster-level run-time test of the hot inputs' planes (instead of the always-set `xb`) with the fast branch kept would be the exact form; the fast branch's own bitmap tests (output bits, bails) then need the same treatment. Not built.
* Not done: lever (c), the cold clocked arms in the two-state arm shape (v10-arm: +1.4 to +2 G cycles on Vortex): it needs the generator's `--two-state` arm emitter on the value planes and a commit that checks
  the unknown plane; tier S's cold arm twins still keep the LRM arm text with the constants folded. The `xb`-not-maintained part of (a) is done for the twins only (hot bits); `xb` of cold bits stays exact in S (the checked store sets it).
  The Vortex target (<= 24 G) and BlackParrot under Verilator were not reached; Vortex saxpy default is 38 G (1.4x Verilator, quiet machine), BlackParrot cmark under tiers 0.98x of our base.

## 4. Tests

* `tests/tiers.rs` (7 + 1 ignored dump helper; all green): the 4 of v10-tiers (now run with the twins), `a_plane_unit_stores_x_in_the_middle_of_a_hot_cluster` (`tiers_mid_cluster.sv`: a plane unit stores X into a cold
  wire, a following unit that masks it must see the unknown bit and a known-input unit stays known; regions `hot:h`, `allcold`, `rand:4`, fuzz seeds 1-3 with X and 0 initial values), `tier_s_is_left_and_entered_again_many_times`
  (`tiers_reenter.sv`: entry sets the hot bits, exit rebuilds them from the planes, 40 cycles), `the_default_model_without_hot_twins_is_exact_too`.
* `tiers_hot::tests` (4): statement splitting / group parsing, bitmap constants per cluster context, the checked store and the `xbp` removal, the `WC` fixpoint.
* xspec corpus under `CARC_TIERS=1 CARC_TIER_HOT=twin CARC_TIER_REGION=rand:5 CARC_TIER_FUZZ=2 CARC_TIER_EVERY=2`: see the hand-back message for the pass count (source-shape tests that count guards or shared bodies
  are expected to fail under tiers: `a_small_class_of_four_state_bodies_is_left_unshared_by_the_size_rule`, `part_selects_and_stores_of_a_wide_variable_in_a_shared_body_take_the_window_forms` (sshare is off under tiers),
  and the three listed in v10-tiers section 4).
