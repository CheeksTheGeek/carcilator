<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# sd2 lane state (resume note)

Lane sd2, branch worktree-agent-a56ebf9d5301d53ed, scratch /mnt/bulk/carc-scratch-models/sd2 (helper scripts ct.sh = cargo in crates/sdx, ra.sh = tools/sdx/run_all.sh with the lane env).

NOTE: the SD Host Controller 4.20 PDF is NOT a 0-byte file any more (2,459,579 bytes, pdftotext gives 13,454 lines). ADMA3 / Version 4 stay out of scope by the task.

| Item | State |
|------|-------|
| a. PIO writes + Auto CMD23 (model, rules SDX-H9 .. H18, faults, unit tests `tests/sdhci_auto.rs`) | model + rules + faults + unit tests done, E2E hc run pending |
| b. nbdd0121/sdhci unmodified vs the card model | not started |
| c. SDIO in SPI mode | not started |
| d. UHS-II tables from the spec figures | not started |
| seeds / sweep (`sdx::seed`, `+SDX_SEED`, `tools/sdx/sweep.sh`) | written, untested |
| mutation (tools/sdx/gen_mutation_targets.py, mutate.sh) | not rerun |

Model bugs found and fixed so far: (1) HostEng accepted a response whose start bit came at edge 65 after the command (limit is 64); (2) Sdhci wiped REP[127:96] / REP[63:32] on every response (SDHC 3.00 2.2.7: unmodified bits are preserved, Auto CMD12 / CMD23 response lives in REP[127:96]); (3) a multi-block PIO read with Auto CMD12 never issued the CMD12; (4) the CRC status token of a DMA write was never checked.
