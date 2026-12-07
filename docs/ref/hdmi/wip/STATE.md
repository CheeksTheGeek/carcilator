<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# HDMI 2.0 / 2.1 lane (hdmi4): state

Everything of the task is done except the numbers of the 20-seed sweeps, which are recorded in the lane report; nothing is left to implement.

* Source mutation (all four groups) and limit mutation: see `mutation2.md` (lead 1005 mutants: 864 killed, 36 equivalent, 105 CFAIL; frl 165: 157 + 8; ext 248: 245 + 3; earc 223: 222 + 1; limits 351: 348 + 3 equivalent).
* Model bug found and fixed: `earc/dmac.rs` `block_done` panicked after a lost sub-frame. Testbench defects fixed: `scdc_master.sv` (STOP after a NACKed address), `tmds20.rs` (`nosc` EDID declared LTE_340Mcsc_scramble).
* Environment: `CARGO_TARGET_DIR=/mnt/bulk/carc-target/hdmi4*`, scratch `/mnt/bulk/carc-scratch-models/hdmi4` (OUT_ROOT `final`, `final2` for dmac / earc_cm / ext rebuilt after the last model change).
* Resume (only if a sweep must be repeated): `OUT_ROOT=<dir with the builds> SKIP_BUILD=1 SEED=n tools/hdmi2/run_all.sh <config>` for n in 1..20, or `tools/hdmi2/sweep.sh 20 <config>`; the FRL 16b18b tables and RS vectors stay UNVERIFIED (spreadsheets not available).
