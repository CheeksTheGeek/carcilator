<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# sd3 lane state (round 3)

Done and committed (see git log of the lane): item 1 (nbdd F1 root cause, gate, doc), item 2 (SDIO SPI bit level: `spi_bit.rs`, `sdx-carc/src/spim.rs`, `rtl/sdx_ref/tb_spi.sv`, `tests/spi_bit.rs`),
item 3 (SD Host Controller Version 4 mode + ADMA3: `sdhci4.rs`, rules SDX-H19 .. H44, 26 faults, `tests/sdhci_v4.rs`, `hc-versions.md`).

RESUME checklist if a later session continues (in this order):
1. `tools/sdx/run_all.sh sdx_hc sdx_spi` with `SDX_REBUILD=1` (the last full run was made before the driver waits were shortened: a3_auto12 / a3_ignores_valid ran 30 ms of simulated time) -> every run ok.
2. `tools/sdx/sweep.sh 20 sdx_hc sdx_spi` (same OUT_ROOT as run_all) and `SWEEP_FAULTS=1 tools/sdx/sweep.sh 3 sdx_hc sdx_spi`.
3. `tools/sdx/mutate.sh <out.tsv>` on the frozen tree (STAGE1 now includes `sdhci_v4 spi_bit`), classify every survivor in `docs/ref/sdx/mutation-results/round3-run.tsv`.
4. `tools/oss/sdhci_nbdd.sh` (default 20 seeds + repaired-RTL proof) from a snapshot of the tree (`/mnt/bulk/carc-scratch-models/sd3/nbsnap.sh`), then record the numbers in `docs/ref/oss-sdhci-nbdd.md`.
5. README "Gate record" of round 3, `cargo test --workspace`, `tools/sdx/test.sh`, clippy.
