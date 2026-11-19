# v10-xcnt: the recorder never counted the slow branch of a guarded cluster

Lane v10-xcnt (2026-11-19), from 1fa6c088. `carcilator --test xres the_recording_counts_cluster_runs` failed with `{0: (30, 0)}` since v10-hotsel (cc252259).

## Cause
The recorder build (`--cfg carc_xres`) counts the unit runs of a cluster run in `UNIT_FAST` / `UNIT_SLOW`, which `dc<N>` folds into `C <cluster> <fast> <slow>` at `cl_leave`.
The fast branch added `unit_fast(nunits)`, but `stat_slow` (the text put at the head of the slow sequence) was the empty string, on the belief that "a unit run of the slow branch is counted by
its own wrapper (`slow_mark`)". The slow sequence of a guarded cluster is `dc<N>_x`: units inline or by `_s` / `_qn` / `_qx` calls, never through their wrappers, so nothing marked it.
`slow_mark` fires only in a wrapper outside a guarded cluster. Not an X-birth-unit or design issue: the integrator's unreset-register design failed the same way.

## Fix
`xres::unit_slow(n)` (carcilator-rt) and `stat_slow = unit_slow(nunits)` (stat.rs, same dual-unit count as the fast branch; recorder build only, under `#[cfg(carc_xres)]` and the existing
`recorder_wanted() && !tiers::active()` gate, so a normal build contains neither). `tiers_reenter.sv` now records `C 0 30 10`; the unreset-`r` design `C 0 34 1`. The test also asserts a
fast count now, so a broken slow OR fast counter fails it (it was already red on a zero slow count).

## Consequence for v10-hotsel
Its cluster-level slow shares (v5 column, from `CARC_XCL_STATS`) are unaffected. Its unit-level shares (v6 column, from this recorder) counted only wrappers outside guarded clusters, so they
UNDER-counted slow runs of every guarded cluster: the "no statistic separates the winners" conclusion 2 (unit-level) is unverified, and the chooser's `HOTSEL_PCT` never being reached
may be partly this. Re-run the `hello` statistic with this fix before drawing conclusions from the unit-level column. (Counting is per dual unit of the cluster, not per unit that actually took its `_qn` branch.)
