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
the boundary test `wck_at_the_pins` has the WCK on exactly at the clock of the lead and off one clock earlier, so +1 and -1 both fail it. The full run above reports the
first failing test binary, and the boundary tests run first; so a second pass restricts the killer set to one PHY E2E binary at a time
(`BIN_FILTER='^lpddr5_e2e' TARGETS_ONLY='tphy_wrlat trddata_en tphy_rdlat dfirw_length wck_wr_lead wck_rd_lead' tools/dfi/mutate.sh ...`) for the limits the PHYs set:

| limit (+1 / -1) | `ddr5_e2e` | `lpddr5_e2e` | `lpddr6_e2e` |
|---|---|---|---|
| `tphy_wrlat`, `trddata_en`, `dfirw_length` | killed / killed | killed / killed | killed / killed |
| `tphy_rdlat` | survived / killed | survived / killed | survived / na |
| `wck_wr_lead` | survived / na | killed / killed | killed / killed |
| `wck_rd_lead` | survived / na | killed / na | killed / na |

Every non-killed cell is explained. `tphy_rdlat` is a MAXIMUM (RD-4): a looser limit (+1) is accepted by any run that meets the tighter one, so only the boundary test
`read_valid_latency` can kill it; the PHYs declare the tightest value their traffic meets, which is why -1 dies (DDR5 3, LPDDR5 `(Rc - 1) * ckr`; the first versions declared
6 and `2 * Rd` and the run showed -3 and -2 surviving: they were tightened); LPDDR6 declares `(2 + 2 * RL) mod Rd`, which is 0 at both ratios of the E2E (RL 17), so -1 is at its floor (n/a).
The DDR5 PHY has no WCK interface (`wck_*_lead` apply to LPDDR5 / LPDDR6 only: +1 survives because DDR5 never has `dfi_wck_en`, -1 is at the floor 0); `wck_rd_lead` is 0 for both
LPDDR PHYs (the read enable is aligned with the pins), so -1 is at the floor; its +1 is killed by the single-clock hole at the first read clock
(`NoWckRdFirst`), and `wck_wr_lead` is pinned from both sides by the holes at the first and the last write clock at the pins (`NoWckWrFirst` / `NoWckWrLast`). A control
limit that does not exist (`TARGETS_ONLY=nonexistent`) comes out n/a, not killed. The remaining limits are decided by the `dfi` crate's own tests (a clean PHY run never
exercises a frequency change or a PHY managed request): in an E2E-only pass 65 of the 76 mutants survive, which is why the killer set of the table above is the union.
The Carcilator gate (`tools/dfi/run_all.sh`) is not run per mutant (a Carcilator build per mutant would take hours); it uses the same checker.
Unexplained survivors: 0.

What the first run found (before the boundary tests existed, 32 of 46 DDR4 mutants survived, and the generic checker had five limits that accepted one clock
more than the specification's "within N cycles"): DFI6-INIT-3, DFI6-INIT-6, DFI6-LPC-5 / LPD-5, DFI6-UPD-5, DFI6-PHM-1 and DFI-INIT-7, DFI-UPD-4, DFI-UPD-12, DFI-TRN-7
tested the late clock only after the acknowledge or the new level had been accepted. They are corrected (rules-dfi6.md "Unit conventions", rules.md "Deliberate corrections").
Limits without a mutation target: the command reference offsets and spans of `MemType` (fixed by Table 54, covered by the positive runs of every memory type), the
DDR4 `wr_path`, `tphy_wrdata`, `tphy_lvl_resp` (PHY side, not checker limits); the PHY timings of `crates/dfi-phy` (`tphy_wrlat`, `trddata_en`, `tphy_rdlat` are checker limits and are mutated; how a PHY
chooses them is its own property, shown by its E2E run).
