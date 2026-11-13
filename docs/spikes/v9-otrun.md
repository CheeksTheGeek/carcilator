# v9-otrun: OpenTitan earlgrey at the LRM default, end to end (blocked by DIDNOTCONVERGE at the base)

Lane `v9-otrun` (2026-11-13), base = integ/v88 + lane/v9-otboot. CPUs 28-31.

* Testbench copy `tools/bench/v9/OT_chip_earlgrey_verilator.sv` now zeroes the six flash info memories and bank 1's data memory at time 0
  (comment quotes LRM 6.8 and says why Verilator needs nothing). Bank 0's data memory is not zeroed there: chip_sim_tb's `$readmemh` loads it in an unordered time-0 initial block.
* One harness build (`NATIVE_ONLY=1 RTLMETER_COMPAT=0`, `FILE_SUBST`, OD_ROOT `/mnt/bulk/carc-bench/v9-otrun`): native build passes (1255 s wall, 5.4 GB; 188 865 static units, 10 of 228 280 dynamic, 0 forced dynamic).
* All five tests (hello, aes, sha, rsa, cmark) stop at once (0.2-0.3 s) with
  `DIDNOTCONVERGE: combinational logic (13992 units through u_dut.top_earlgrey.u_lc_ctrl.kmac_data_i) did not converge after '--converge-limit' of 10000 tries`.
  This is the base's convergence regression that another lane is fixing (as flagged in the brief), not reproduced or chased here. No boot, so the flash-init fix is untested.
* Verilator reference (same CPUs, this run): hello 17.75 s cpu / 102 709 kcycles-s-field `ver_cycles`; aes 117.8 s; sha 128.2 s; rsa 101.6 s; cmark 96.3 s (noisy, host load ~15-24).
* Remaining after the convergence fix: rerun `/mnt/ssd/carc-lanes/v9-otrun/run.sh` (the model is built; only a rebuild with the fixed engine is needed), compare stdout, measure instructions/cycles, profile classes.
