# v9-core: nothing new after v9-xarm / v9-xseq (negative, spike note only)

Lane v9-core's first version (arm-guard counters, opt-in deferred two-plane NBA planes) duplicated v9-xarm; its entry-guard counter duplicated v9-xseq. Rebased onto main 451e44dc, no code
remains. What the lane measured that is not in main:

* EH1 default dhry (3000 it): Verilator 52.55 G instr / 18.08 G cycles, ours `--two-state` 60.88 / 18.67, LRM 71.3 / 25.9 (before xarm). LRM profile: `dw` 59.6 %, `dc` 11 %, `_f` 7.9 %, clocked
  arms 5.2 %; comb work costs 1.37x the two-state cycles (1.17x instructions). EH1's gap is cluster runs and the dirty walk, not the arms. `u0_8751_f` (3.1 %) is a 512-bit bus unit, samples
  evenly spread.
* Deferred unit-local planes for self-read NBA targets *without* a change compare in the writer: Servant shadows 28 -> 0, instructions -1.4 %, cycles +2 % (the arm snapshots 22 variables
  per run). xarm's `qloc` supersedes it.
* Entry/slow-sequence counters on the pre-xseq base: counters for sets of >= 2 bits slowed EH1 +0.9..1.6 % cycles (3310 two-bit one-word entries); >= 3 bits helped (EL2 -6 %, Servant -0.9 %),
  a counter on the xq slow-sequence guard was slower (Servant +1.9 %, BP +3.3 %).
* Against main 451e44dc (xseq's entry counters need >= 2 words): `CARC_XUNIT_CX_WORDS=1` (counter for every entry set, i.e. also the one-word ones) measured instructions flat and cycles
  slightly worse (EH1 25.04 -> 25.29 G, Servant 29.41 -> 29.60 G, EL2 23.94 -> 24.11 G, min of 5): xseq's word threshold is right; no change made.
