<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->

# Mutation test of the DFI checkers

`tools/dfi/mutate.sh <out.tsv> ["cores"]` (generic DFI 6.0.1 checker and the DDR5 E2E) and `MODE=ddr4 tools/dfi/mutate.sh ...` (DFI 4.0 checker of `crates/ddr4-dfi`).
Every numeric limit of the checker's link configuration is offset by +1 and by -1 (`crates/dfi/src/mutation.rs`, `crates/ddr4-dfi/src/mutation.rs`, feature
`mutation`, environment `DFI_MUTATE=<limit>:<delta>`), the test binaries run, and the mutant is killed when one fails. `na` = the offset leaves the value unchanged
(the limit is already 0). `CARGO_TARGET_DIR` outside the repository; run under `taskset`.

| checker | limits | mutants | killed | survived | not applicable |
|---|---|---|---|---|---|
| DFI 6.0.1 (`crates/dfi`, tests negatives + boundaries + catalogue, `crates/dfi-phy` DDR5, LPDDR5 (3 ratio pairs) and LPDDR6 (2 ratio pairs) E2E) | 38 | 76 | 76 | 0 | 0 |
| DFI 4.0 (`crates/ddr4-dfi`, tests catalogue + boundaries) | 23 | 46 | 45 | 0 | 1 |

The `na` mutant is `tphy_crcmin_lat` -1 (the default is 0; the window's lower edge is pinned by the run that raises the alert at the enable clock, which kills +1).
The two limits added with the LPDDR5 / LPDDR6 PHYs are `wck_wr_lead` and `wck_rd_lead` (DFI6-WCK-3, data clocks between an enabled data clock and the data at the pins):
the boundary test `wck_at_the_pins` has the WCK on exactly at the clock of the lead and off one clock earlier, so +1 and -1 both fail it. The Rust-level LPDDR5 / LPDDR6 E2E runs
(`crates/dfi-phy/tests`) are part of the killer set: they configure the checker with the timing parameters of the real PHY, so an offset limit shows up there too. The
Carcilator gate (`tools/dfi/run_all.sh`) is not run per mutant (a Carcilator build per mutant would take hours); it uses the same checker.
Unexplained survivors: 0.

What the first run found (before the boundary tests existed, 32 of 46 DDR4 mutants survived, and the generic checker had five limits that accepted one clock
more than the specification's "within N cycles"): DFI6-INIT-3, DFI6-INIT-6, DFI6-LPC-5 / LPD-5, DFI6-UPD-5, DFI6-PHM-1 and DFI-INIT-7, DFI-UPD-4, DFI-UPD-12, DFI-TRN-7
tested the late clock only after the acknowledge or the new level had been accepted. They are corrected (rules-dfi6.md "Unit conventions", rules.md "Deliberate corrections").
Limits without a mutation target: the command reference offsets and spans of `MemType` (fixed by Table 54, covered by the positive runs of every memory type), the
DDR4 `wr_path`, `tphy_wrdata`, `tphy_lvl_resp` (PHY side, not checker limits); the PHY timings of `crates/dfi-phy` (`tphy_wrlat`, `trddata_en`, `tphy_rdlat` are checker limits and are mutated; how a PHY
chooses them is its own property, shown by its E2E run).
