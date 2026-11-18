# v10-stuck: stuck-X constant fold of tier S: exact and tested, but NOT faster (Vortex saxpy -0.2 % instructions, no cycle gain; BlackParrot cmark +0.0 %, 20.84 vs 20.56 G cycles); opt-in only

Lane v10-stuck (2026-11-18), branch `lane/v10-stuck` from 8b556d48. Code: recorder (`carcilator-rt::native::xres`, `carc-codegen-native::xres`), the fold
`crates/carc-codegen-native/src/tiers_stuck.rs` (new; two hooks in `tiers.rs`, one in `tiers_hot.rs`), tests `tests/tiers.rs` (+ `tests/sv/tiers_stuck.sv`),
`crates/carcilator/tests/xres.rs`, `tiers_stuck::tests`. Default off (needs `CARC_TIERS=1 CARC_TIER_HOT=twin` and a recording, `CARC_XRES_IN`; `CARC_STUCK=0` turns the fold off).
Scratch `/mnt/ssd/carc-lanes/v10-stuck`.

## 0. Summary (read this first)

1. **The premise "the stuck set is structural, `hello` trains it" is false.** The X *region* generalises from `hello` to saxpy; the stuck *set* does not. 80 of the 122
   recorded-stuck variables that the saxpy census can see were X-free at some point in saxpy (`cache_mshr.prev_sel.genblk1.addr`, 0.7-1.1 M X-free observations per bank;
   the warp-3 instruction buffer / scoreboard `ibuffer_if[3].data`, `instr_buf...pipe_register...`, 0.05-0.5 M; the FPU commit/tag store, 3e4): `hello` runs one or two warps, saxpy four.
   "Never written in `hello`" says nothing about saxpy. A fold whose validity is a global fact therefore cannot be exact AND useful (section 3, design 1).
2. **Design 2 (built, kept): the fold is guarded per unit.** Exact whatever the program does; Vortex saxpy and BlackParrot output byte-identical; no deopt.
3. **It does not pay.** Vortex saxpy, CPU 9, min of 3: twin 34.97 G cycles / 73.48 G instr; twin + stuck fold 35.21 G / 73.32 G (-0.2 % instructions, cycles within the +-1 G noise).
   The variants reach 85 % of the candidate runs, so reach is not the limit; the saving per run (about 10 instructions net of the guard) is. Section 5 has the arithmetic: the fold trims
   operator arithmetic inside a plane run, the plane run's own machinery (call, snapshot/compare, stores, marks) is what costs.

## 1. The recorder: stuck sets (step 1)

`carcilator-rt::native::xres` keeps, besides the X region of v10-xres, **per narrow/wide scalar the AND over the samples of the window of its unknown plane** (the bits that were X
every time) and flags: bit 3 = some bit stuck over the window (second half of the run, the two rolling epochs of the region), bit 4 = the same over the whole run. Sampling: every
8th static evaluation + the between-round hook (`xb | nb`: a variable with no X at a round boundary is not stuck, word operations), plane reads every 8th sample for the variables still alive (a few
thousand loads). Arrays: the elements whose unknown plane was all ones at every scan (`A` records get an 8th column); Vortex and BlackParrot have none. File format: `V` records
gain a 6th column (the stuck mask, hex) and `A` records an 8th; the reader accepts both shapes (`carc-xres 1` unchanged), `XEntry::{stuck, stuck_all, stuck_mask, stuck_elems}`, merge of same-named
variables ANDs the stuck bits. Test: `crates/carcilator/tests/xres.rs` (`u <= u + 1` is stuck over the window and the run with mask ff, `p <= {4'bx, k}` has exactly the high nibble, `t`/`r` none, mem element 2).

**Definition drift against the brief.** "Stuck" as built is *the unknown plane is one at every sample* (mask AND), which includes a register that is written every cycle with an X result
(`u <= u + 1`). The brief's separate "written in the window" flag was NOT recorded: a write that keeps the value all-X changes nothing the fold relies on, a store of known bits is caught by
the run-time guard (section 2), and no sampler can see a write of an equal value. Flag bit 4 (stuck over the whole run, reset included) is the practical "never written" proxy: 2248 of 2263 on Vortex.

| hello training run (every=8) | Vortex mini | BlackParrot 1x1 |
|---|---:|---:|
| four-state scalars / X region | 10901 / 4666 | 28508 / 16886 |
| stuck over the window (a non-empty mask) | **2263** (89 009 bits), 2136 with the whole width | **3394** (55 147 bits), 3299 whole width |
| stuck over the whole run | 2248 | 3393 |
| of them wider than 64 bits | 235 | n/a (not counted) |
| arrays with stuck elements | 0 | 0 |

**Hot-unit runs reading stuck operands** (`an2/cen.sax1.err` / `sax2` and `bpcen.c1/c2`; steady = iterations 2 minus 1; a census run "reads" the variables of its `XSRUN` set = the operands X at the unit entry; names map by dropping `tb.` / `testbench.`):

| | Vortex saxpy | BlackParrot cmark |
|---|---:|---:|
| steady unit runs / with an X operand ("slow") | 349 394 556 / 171 074 137 | 137 787 707 / 35 924 381 |
| slow runs whose X operands are ALL stuck (partly: some bit) | **24 695 586 (14.4 %)**, 131 units | **8 102 260 (22.6 %)**, 93 units |
| ... all operands stuck over their WHOLE width | 686 854 (0.4 %) | 4 496 893 (12.5 %) |
| ... all operands narrow (<= 64) stuck | 20 491 376 (12.0 %), 91 units | n/a |
| slow runs with >= 1 stuck operand | 25 291 717 (14.8 %) | 8 840 347 (24.6 %) |

The integrator's 23 % ("variables never observed X-free": 187 on Vortex, 688 on BlackParrot) is a different cut: a variable can be X in every census observation and still have
known bits that change, which the AND mask correctly refuses to fold. On Vortex 14.4 % of the slow runs read only variables with SOME bit stuck, and only 0.4 % read only fully-stuck ones.

## 2. The fold that was built (design 2)

`tiers_stuck.rs`, applied to the plane units of the hot cluster twins (`tiers_hot::xseq`), per unit:

* the recording's stuck variables that are narrow (<= 64 bits), hot, scalar and whose unknown-plane field type matches their width (2028 of 2263 on Vortex, 15 600 bits) are the foldable set;
* a plane unit that reads one through `Qn::<T, W>::raw(s.qv<N>, s.qx<N>)` (the only read shape folded) and does not store it gets a second copy `u<..>_pf<c>` in which the read is
  `raw(qv, M)` (the mask covers the whole width) or `raw(qv, qx | M)`; LLVM folds the plane formulas through the constant (`a & X`, `0 & X`, `sel ? X : b`, compares, ..);
* the call site is `if (qx<A> & MA) == MA && (qx<B> & MB) == MB { u_pf(s); } else { u_p(s); }`. **The guard reads the real planes immediately before the unit runs**; a unit runs
  atomically and does not store what it folds, so the folded copy only runs when its constants are exact. Nothing about the training run is assumed at run time: a write of known bits into a
  "stuck" register by any code (a unit, an arm, an NBA commit, the testbench, DPI, force) just makes the guard fail, and the unfolded copy runs. **There is no deopt and no tier change;**
  the entry test, store checks and tier-S invariant of the task brief ("any store to a stuck variable raises the deopt flag") are NOT part of the built design (section 3 says why). The
  tests therefore look for the guard, not for a deopt.
* Vortex mini: 372 units with a variant (420 reads, 381 guard terms; 367 call sites in the final source), build wall +20 % in the loaded harness (the second copies, section 4).

## 3. Design 1 (built, measured, replaced): global invariant with a deopt

First version, as the brief describes it: stuck set = recording; entry into tier S requires every stuck variable to hold its stuck bits (`tier_stuck_ok`, a plane scan in `tier_try`);
every statement that stores `qx<N>` of a stuck variable anywhere in the generated source (units, arms, NBA commit, port setters: all text-visible) was followed by
`if (qx<N> & M) != M { stuck_hit(s) }` which raised `s.tdeopt` (tier S exits, the storing cluster finishes); the unit twins folded the reads of the variables not stored by a unit of the same cluster.
It was exact (hand test with deopt and re-entry, `CARC_XB_CHECK`, fuzz seeds) and on Vortex saxpy it **left tier S for good**: G->S 1, S->G deopt 1, 518 static evaluations in tier S and 3 862 657 in tier G
(vs 1 entry, 0 deopts, 99.4 % of the evaluations in S without the fold). The first write of a variable the hello recording calls stuck (warp 3's instruction buffer) breaks `tier_stuck_ok` for the rest of the run,
because a stuck variable that became known never becomes all-X again. Making the global assumption robust would need the stuck set to be a property of the design, not of the training program (it is
not, section 0), so the assumption was moved to run time and made local (design 2). Design 1's code was removed from the branch (commit 163f2dc4 holds it).

## 4. Measurements (Vortex mini saxpy `+iterations=1`, CPU 9, 25 idle, interleaved, 3 runs, min; trained on `hello`; `CARC_XRES_IN` = the recording of section 1)

Output: 633 `%Error` X-assertion lines and `TEST PASSED` in all builds; the stdout is byte-identical between base2 / vA / vC except the last line (`$finish` path: one `../` more, the
cwd depth of my run directory, not a content difference).

| build | cycles G | instr G | branch-miss G | ic_fill_miss G | frontend no-op slots G | backend stall slots G | L1d-load-miss G | tier S / deopts |
|---|---:|---:|---:|---:|---:|---:|---:|---|
| base2 (default LRM) | 38.13 | 77.86 | 0.24 | 0.82 | 114.7 | 21.1 | 1.79 | - |
| twin (integrator's build) | 34.97 | 73.48 | 0.22 | 0.48 | 110.3 | 13.4 | 1.87 | 1 / 0 |
| vA: twin, my build, `CARC_STUCK=0` | 34.98 | 73.49 | 0.22 | 0.53 | 111.3 | 12.5 | 1.87 | 1 / 0 |
| **vC: twin + stuck fold** | **35.21** | **73.32** | 0.22 | 0.57 | 111.8 | 13.5 | 1.87 | 1 / 0 |

(cycle runs: base2 39.40 39.90 38.13; twin 36.48 35.85 34.97; vA 35.91 35.66 34.98; vC 36.42 35.21 35.48. Instructions are deterministic: vC -0.17 G = -0.23 % of vA.)

BlackParrot 1x1 cmark `+iterations=1` (same method, `CARC_XRES_IN` = the BP hello recording, 3147 of 3394 stuck variables foldable, 17 943 bits; 153 units with a variant, 182 reads, 167 guard terms):

| build | cycles G (runs) | instr G | branch-miss G | ic_fill_miss G | frontend no-op slots G | backend stall slots G | L1d-load-miss G |
|---|---:|---:|---:|---:|---:|---:|---:|
| base (default LRM) | 20.65 (21.94 20.77 20.65) | 45.57 | 0.06 | 0.21 | 55.6 | 11.8 | 0.89 |
| bpA: twin, `CARC_STUCK=0` | 20.56 (20.88 20.56 21.07) | 49.18 | 0.05 | 0.14 | 55.8 | 10.5 | 0.90 |
| **bpB: twin + stuck fold** | **20.84** (20.84 21.50 21.24) | **49.19** | 0.05 | 0.15 | 57.7 | 10.5 | 0.90 |

stdout identical (md5) in all three, `[BSG-PASS]`. The fold changes the BP instruction count by +0.01 G (nothing): 22.6 % of the slow runs read only stuck operands, but the folded variants
(153 units) do not reduce the work. The twin itself is +8 % instructions on BP (v10-tiers2 measured +9 %).

Build wall in the (loaded) harness: Vortex vA 406 s -> vC 501 s, BlackParrot bpA 433 s -> bpB 547 s (second copies of 367 / 153 units; the sessions were not quiet, treat as +20 % +-10).

## 5. Why it does not pay (the ceiling arithmetic)

* **Reach is not the limit.** Of the 20.5 M steady slow runs whose X operands are all narrow-stuck (91 units), 17.3 M (85 %, 82 units) are in units that have a folded variant;
  19.1 M slow runs in all are in such units.
* **The saving per run is.** 0.17 G instructions / 17.3 M runs = about 10 instructions per run net of the guard (a load, a mask and a compare per folded variable; 381 guard terms
  for 367 call sites). Even if every one of the 20.5 M runs saved 20 instructions and the guard were free, the gain would be 0.4 G of 73 G (0.6 %), inside the cycle noise of one build.
* The fold deletes operator arithmetic inside a plane body. What a plane run costs (about 80 instructions per run in the v10-ceil measurement) is the machinery around it: the call/inlined
  frame, the unknown-plane snapshot and compare of the outputs, the stores of both planes, the dirty marks. When every input of a unit folds, the unit still stores its (constant) outputs
  and still compares them; skipping that would need the outputs to be known constant as well AND the unit to be triggered by nothing else, but a unit with a stuck operand runs because
  ANOTHER (known, changing) operand changed (the census set lists only the X operands). That is partial evaluation across units, not a plane-formula fold.
* The brief's "23 % of slow runs read only variables never observed X-free" holds as a count of runs (14.4 % with the stricter AND-mask, 12 % narrow) but not as a share of cost.

## 6. Tests

* `crates/carcilator/tests/xres.rs` `only_the_register_that_stays_x_is_in_the_region` (extended): stuck flags, masks and the array element, round trip of the text.
* `carc-codegen-native/tests/tiers.rs` `stuck_bits_fold_behind_a_guard_per_unit` (`tests/sv/tiers_stuck.sv`, a hand recording): an unreset register `s` that is X, written known at k==12 and X again
  at k==14 (the guard fails and the unfolded copy runs, then the folded one again), an undriven wire `z` (dominated results `& 0`, `| ff` are known, others X), `p` with a stuck high nibble that is
  known once per period, a combinationally stored `m` whose readers sit in the same cluster; the source holds the `_pf` copies, the guards and the folded `raw(.., 0xffu8)`; native equals the
  interpreter bit for bit, X initial values and zero initial values, fuzz seeds 1-3 (forced switches at random places, `CARC_XB_CHECK=1`, tier S entered every evaluation); without the recording
  no variant and the same output. (The brief's "written later: deopt + re-entry" is not a property of design 2, see section 2.)
* `tiers_stuck::tests` (4): fully / partly stuck reads, one guard with two terms, a stored variable / wrong storage type / other read shapes / empty set are not folded.
* The other 7 tests of `tests/tiers.rs` pass unchanged.

## 7. Not done

* Wide (> 64 bit) stuck variables (235 on Vortex: 4.2 M more candidate runs), array elements (none stuck on either design), `qsel_pl` / part-select reads of a stuck variable, the `Qn` forms of 1-bit
  views other than the whole-variable `raw`.
* Dropping the output compare/stores of a unit whose inputs all fold (section 5): needs the unit-level activity analysis.
* A per-recording threshold (only fold variables stuck in the second half AND the whole run): bit 4 is recorded, the generator uses bit 3.
