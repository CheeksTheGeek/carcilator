<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# sd2 lane state (resume note)

Lane sd2, branch worktree-agent-a56ebf9d5301d53ed, scratch /mnt/bulk/carc-scratch-models/sd2 (helper scripts there: ct.sh = cargo in crates/sdx, ra.sh = tools/sdx/run_all.sh, nb.sh = tools/oss/sdhci_nbdd.sh, all with the lane environment).

NOTE: the SD Host Controller 4.20 PDF is NOT a 0-byte file any more (2,459,579 bytes, pdftotext gives 13,454 lines). ADMA3 / Version 4 stay out of scope by the task.

| Item | State |
|------|-------|
| a. PIO writes + Auto CMD23 (rules SDX-H9 .. H18, 10 faults, tests/sdhci_auto.rs, E2E hc 29/29 at commit 58e55b6f) | done |
| b. nbdd0121/sdhci unmodified vs the card model | bridge + bench + script written; the first real run was in progress; docs/ref/oss-sdhci-nbdd.md and the gate in tools/oss/sdhci_nbdd.sh still to finish (the gate must fail on an undocumented rule id and be proven able to fail) |
| c. SDIO in SPI mode (sdio_spi.rs, SDX-I1 .. I10, 11 faults, tests/sdio_spi.rs) | done at byte level; NO Carcilator SV testbench (bit level SPI engine + sdx-carc modules + tb would be the next step) |
| d. UHS-II tables (uhs2_tab.rs, SDX-L14 .. L17, CMD_BASE fix, docs/ref/sdx/uhs2-figures.md) | done |
| seeds / sweep (`sdx::seed`, `+SDX_SEED`, `tools/sdx/sweep.sh`) | hc, bus card timing, uhs2 host script, nbdd bridge are seeded; sweeps still to run |
| mutation (tools/sdx/gen_mutation_targets.py, mutate.sh) | run started once; results in docs/ref/sdx/mutation-results/ to be copied and every survivor explained |
| final gates (cargo test / clippy / test.sh / run_all / sweep) | to run on the final tree |

Model bugs found and fixed: (1) HostEng accepted a response whose start bit came at edge 65 after the command (limit 64); (2) Sdhci wiped REP[127:96] / REP[63:32] on every response (SDHC 3.00 2.2.7); (3) a multi-block PIO read with Auto CMD12 never issued the CMD12; (4) the CRC status token of a DMA write was never checked; (5) UHS-II CMD_BASE was 100h, Table 6-1 puts CMD_REG at 200h.
