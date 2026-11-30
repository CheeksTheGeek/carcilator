<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# LPDDR2 checker mutation report

Run: `tools/lpddr2/gen_mutation_targets.py > tools/lpddr2/mutation-targets.txt`, then `tools/lpddr2/mutate.sh <out.tsv>` (4 workers); the raw result is
`tools/lpddr2/mutation-results.tsv`. Every limit the checker enforces (151 targets: the final nCK / ps limit of each rule handed to
`Device::need` / `need_ps` / `setup` / `arm_hold`, each `timing.toml` row the checker resolves, and the two literal counts R and REFBW) is offset by +1 and -1
(one nCK and one ps for a time, one unit for a count). A mutant is killed when the CHK rule cases (stage 1) or the other suites (`exact`, `kat`, `smoke`;
stage 2) fail. `Timings` as seen by the tests is never mutated, so the expected boundaries do not move.

**Result: 302 mutants = 224 killed in stage 1 (chk) + 10 killed in stage 2 (exact) + 56 not applicable + 12 survived. Unexplained survivors: 0.**

`na` (56): the marker that proves the mutation was evaluated was never written, because the target has no numeric limit of its own: state rules
(init_order, mr_state, mr_value, bank_state, ap_busy, bst_state, burst_interrupt, burst_nowrap, nvm_state, x_on_pin, refpb_bank, sr_entry, dpd_entry, pd_nop,
pd_exit_cs, ow_*, RL_WL, clock_stable, sr_reentry_refresh) or a limit that is mutated through its `timing.toml` row instead (tCKb, tCH(abs), tCL(abs), tIPW,
tDIPW through the `param:` targets, tREFW / tREFBW through `lit:`).

## The 12 survivors (all explained)

* `tCH(abs)` min -1 / max +1: the limit is a fraction of tCK(avg) (`Cell::Tck`, millionths); a one ps offset becomes -400 ppm at 2.5 ns and the
  conversion back to ps (`ppm x tCK / 10^6`) truncates to the same value: the mutant is equivalent at every clock.
* `WL(SDRAM)` / `WL(NVM)` min -1: the programmable RL / WL values of MR2 come in fixed pairs (3/1 .. 8/4). A write latency below the bin's minimum
  always comes with a read latency below the bin's minimum, which the RL check (killed) already reports: the WL check is never the only reporter.
* `tCCD(S2)` min -1: tCCD(S2) = 1 clock, -1 gives 0: two commands cannot share a clock.
* `tXP`, `tXP(NVM)`, `tRTP` min -1: the printed floor is 2 nCK and 7.5 ns is below it at every clock the bench can run (RU(7.5 ns / tCK) > 2 needs
  tCK < 3750 ps and then 7499 is not a multiple of tCK): the one ps offset does not change the clock count at any bin's clock.
* `tZQCL` min -1 (max(6 nCK, 360 ns)), `tZQRESET` min -1 (max(3 nCK, 50 ns)): the ps value is one above a multiple of tCK only at a clock longer than
  the 100 ns allowed (359999 / 49999 have no divisor in 1875 .. 17000 ps; 49999 itself leaves the nCK floor binding).
* `tFAW` min -1: 50 ns is one above a multiple of tCK only at tCK = 49999 ps, where 4 x tRRD exceeds tFAW and the limit never binds.
* `tWTR` min -1: the 7.5 ns cells (bins 533 and faster) are one above a multiple of tCK only at 7499 ps (floor 2 nCK); the 10 ns cells are covered by the
  exact-clock suite (3333 ps) and killed.

## Exact-clock suite

`crates/lpddr2/tests/exact.rs` (stage 2) runs the CHK cases of a rule on a slower clock at which its ps limit is one ps above a whole number of clocks
(3333 ps: tRRD, tWTR 10 ns; 14999: tWR; 17999: tRCD, tRPpb, tRPab; 20999: tRPab 8-bank 21 ns; 41999: tRAS; 12857: tZQCS; 15873: tZQINIT). The bench raises
every faster bin's clock to the floor (`TCK_FLOOR`) and runs the boot sequence on a slower boot clock when needed. It kills the -1 mutants of
those limits (10 of the stage-2 kills).

## Model defects the end-to-end runs and this suite found (all fixed, each with a regression test)

auto precharge never closed the bank (`smoke::auto_precharge_closes_the_bank`); back to back read bursts lost their strobe in the next burst's preamble
window (`smoke::back_to_back_reads_keep_the_strobe_toggling`); the device's own delayed read strobes on the DQS pins were taken as a write strobe
(`smoke::own_read_strobes_are_not_write_strobes`); the boot clock was not stable / duty-cycle exempt and used the operating clock for RU(tDQSCKmax); NVM
tRRD applied to the same row buffer pair; tRAS(NVM) was not checked at Preactive; tINIT4 bypassed the mutation hook.
