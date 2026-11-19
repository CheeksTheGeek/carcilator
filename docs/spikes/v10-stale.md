# v10-stale: a stale unknown bit of a fused local does NOT keep a cluster slow in the default four-state build (negative: no change landed in the default text)

Lane v10-stale (2026-11-18), branch `lane/v10-stale` from 02948747. Question (v10-div section 5): the stale bitmap bit of a two-plane fused local
(`FastCl::locals`: kept in a register by the guarded fast branch, never stored, not in the epilogue) also sits in the `cx` counters of the default build; does a cluster
take its slow sequence on every run only because of it? Scratch `/mnt/ssd/carc-lanes/v10-stale`; census builds are untrained default LRM builds, CPU 9, `CARC_XCL_STATS=1`.

## 1. Answer

No. In every design measured, slow runs whose only fired guard items are fused locals are 0.0 % to 1.0 % of the slow runs, and cleaning the locals' bits (the v10-div text, now
`CARC_STALE_CLEAN=1`, opt-in) leaves the fast and slow run counts of every cluster unchanged. There is no performance defect to fix in the default build, so nothing is made default.

* **Structure.** A cluster's guard (`plan.tests` + the merged epilogue set `epi`) names the bitmap bits of the variables its units read before the cluster defines them
  (`dual_plan`: `defined_so_far`) and of the outputs that are not locals. A fused local is written and read inside one cluster, after its writer, so its bit is not in the guard
  of any cluster; the `cx` counters are exact sets of the guard's bits (`XSets.any(bits)`, fan-out by bit), so a local's bit is in no counter of another cluster either.
  The exception is a *coverage* local (a variable assembled from constant-position part writes): its bit IS in the guard's tests. Such a stale bit sends the cluster to its slow
  sequence once; the slow sequence runs the unguarded `_f` bodies with their store checks, which clear it, and the next run is fast.
* v10-div's tier-S block is different: tier entry reads the whole bitmap, not a guard, which is why it needed the clean (under `CARC_TIERS`).

## 2. Census (default build, untrained; `XCLLOC` lines of the generator + `XCLSET` joint fired sets of the run, `an.py`)

`locals` = fused locals with a bitmap bit (two-plane, `xbit`), `in tests` = of those, in the guard's tests (coverage locals). `slow` = guarded slow runs, `only-local` = slow runs where
every fired guard item is a local of that cluster (an UPPER bound of the runs caused only by a stale bit: a local that really is X also counts).

| design (test, size) | locals | in tests | fast runs | slow runs | only-local | share of slow |
|---|---:|---:|---:|---:|---:|---:|
| VeeR-EH1 dhry 300 | 4 927 | 790 | 37.27 M | 897 215 | 2 009 | 0.22 % |
| VeeR-EH2 dhry 300 | 13 152 | 1 887 | 47.87 M | 1 682 920 | 12 993 | 0.77 % |
| VeeR-EL2 dhry 300 | 5 191 | 853 | 29.49 M | 2 553 893 | 24 861 | 0.97 % |
| XuanTie-E902 cmark 2 | 1 155 | 342 | 86.99 M | 6 285 168 | 1 412 | 0.02 % |
| Servant qerv dhry 200 | 49 | 0 | 22.09 M | 26 390 278 | 0 | 0 % |
| BlackParrot 1x1 cmark 1 | 8 201 | 808 | 132.29 M | 20 486 254 | 10 185 | 0.05 % |
| Vortex mini saxpy 1 | 3 646 | 397 | 99.86 M | 46 982 250 | 536 | 0.001 % |
| OpenPiton 1x1 fib 5 | 3 172 | 105 | 1.38 M | 344 484 | 17 | 0.005 % |

The largest only-local clusters are the DCCM ECC decode chain of the VeeR cores (`dccm_dout_dc3`, `lsu_ecc_decode_*.dout`: 646 / 4 286 / 7 258 runs, i.e. a few thousand while the never-written
DCCM reads X: real X, one run per read of an unwritten word), not a stuck bit (a stale bit would show as one cluster slow on a large share of its runs).

## 3. A/B: the clean on (`CARC_STALE_CLEAN=1`) vs off, same builds

| design | fast / slow without | fast / slow with | stdout md5 | binary size |
|---|---|---|---|---|
| EH1 dhry 300 | 37 265 511 / 897 215 | 37 265 511 / 897 215 | equal | +4.8 KB |
| EH2 dhry 300 | 47 873 796 / 1 682 920 | 47 873 796 / 1 682 920 | equal | +20 KB |
| EL2 dhry 300 | 29 492 917 / 2 553 893 | 29 492 915 / 2 553 894 | equal | |

(The text differs: the binaries are not identical. EL2's +-1 is the last evaluation of the run.) The clean adds guard bits (merged epilogue) and code and removes no slow run, so it is not made default.
Trained builds were not measured: with equal slow-run counts there is nothing for the cycles to show but the extra code.

## 4. What is in the branch

* `CARC_XCL_STATS=1` (generation time) also prints `XCLLOC <cluster> <var> <in the guard's tests> <name>` for every fused local with a bitmap bit (census).
* `CARC_STALE_CLEAN=1` (generation time, opt-in): the v10-div clean (locals join the epilogue / guard) in a build without `CARC_TIERS`. Default text unchanged.
* Test `tests/tiers.rs::a_fused_local_that_was_x_at_start_up_does_not_keep_its_cluster_slow` (reducer `tests/sv/tiers_stale_local.sv`: the PIC of `tiers_fuse_local.sv` with a counting priority register so
  the cluster runs every clock with known inputs; `CARC_CLUSTER=32`, native == interpreter, `CARC_XB_CHECK=1`, X and 0 initial values): the cluster takes its fast branch after the start-up
  (fast >= 10 x slow; 398 / 13) and the clean changes no count. It guards the property; it passes without any fix because the defect does not exist in the default build.

## 5. Not done

* Trained (`hello`) cycle and Verilator-output comparison of the eight designs: not run (see section 3; no change to measure).
* Closing the cx-set remark of v10-div section 5: it is correct that the stale bit is in the bitmap, harmless to every guard.
