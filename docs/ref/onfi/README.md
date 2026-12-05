<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# ONFI NAND reference notes

Family `onfi`: crates `crates/onfi` (model, checker, host) and `crates/onfi-carc` (Carcilator foreign modules), tools `tools/onfi`, SV reference
`rtl/onfi_ref`. Rule catalogue `rules.md` (generated and gated), per-parameter version history `history.md` (SDR) and `history-ddr.md` (NV-DDR, NV-DDR2/3), tables `timing.toml`, mutation
`mutation-report.md`, open work `wip/STATE.md`.

## Sources and revision choice

* Primary: ONFI 5.2 (`ONFI_5_2_Rev1.0`), text extract in `/mnt/ssd/carc-models-specs/onfi`. Timing tables read: Tables 4-72, 4-73 (SDR), 4-74
  (NV-DDR), 4-75, 4-76, 4-77, 4-79 (NV-DDR2 / NV-DDR3); descriptions Tables 4-63, 4-68, 4-69, 4-70; command set Table 6-1; parameter page Table 6-3;
  Set Features address 01h (Table 6-15); CRC clause 6.7.1.42 and Appendix A.
* ONFI 6.0 was read and does not carry these tables: its introduction states that the legacy SDR / NV-DDR / NV-DDR2 / NV-DDR3 interfaces were removed.
  5.2 is therefore the newest revision with the interfaces this family models. NV-LPDDR4 (5.x) is out of scope.
* History: ONFI 3.2, 4.0, 4.1, 4.2, 5.0, 5.1 read for `history.md` (`tools/onfi/history.py`). Errata (`.docx`, text pulled with unzip under /mnt/bulk):
  5.2 ECN 002 (Set Features tWB starts at the P4 DQS falling edge in the DDR interfaces: applies when NV-DDR2/3 goes through the bar, see STATE.md),
  ECN 003 (parameter page revision bit 14 = 1 for 5.2 devices: applied in `Nand::param_page`).
* Tables are generated, not typed: `tools/onfi/gen_tables.py` anchors on the table captions, writes `timing.toml` (printed cell text) and
  `crates/onfi/src/generated.rs` (integer ps, or integer micro-units of tCK / tDSC / tRC / UI for relative limits; relative limits resolve in
  femtoseconds so `0.43 tRC` is exact). The rows it cannot read are listed under `rejects` in `timing.toml` and are handled in `spec.rs`
  (`MANUAL`, `trst_max`, derived limits); `crates/onfi/tests/tables.rs` has spot values with their table and a gate that every parameter of the
  description tables is tabulated or explained.

## Decisions ("defined here")

* tR / tPROG / tBERS / tCCS are vendor values (Table 4-64): `cfg::Busy` (25 us, 200 us, 700 us, 500 ns); the short busies use the Table 4-65 typicals.
* tADL, tWHR, tCCS are measured from the WE_n rising edge of the last cycle to the start of the next phase (WE_n falling edge for SDR data in, RE_n
  falling edge for data out, the first DQS rising edge for NV-DDR2/3 data in): the figures only show the gap between cycles.
* tRST maxima: SDR mode 0 prints one value (5000 us, used for read / program / erase), mode 3 prints 10/30/500 us (identical in 5.0, 5.1, 5.2, kept as printed),
  other SDR modes and NV-DDR 15/30/500 us, NV-DDR2/3 18/30/500 us. For a reset that interrupts an operation the limit is counted from the latest legal
  R/B_n fall (WE_n rise + tWB), because R/B_n is already low.
* Cycle-to-cycle rules do not span a CE_n deselect. A negative knob only bites when its gap is the binding one.
* Level / four-state rules: ONFI-X1 (a control pin unknown while CE_n is low), ONFI-X2 (DQ unknown at a command / address latch), ONFI-C14 (host and
  target drive DQ together). The target drives DQ unknown (four-state X) from RE_n falling until tREA (SDR) / for tDQSQ before each DQS edge (DDR).
* Device-side rules (ONFI-V*) are checked on the target's outputs; the model sits exactly at each limit and a `DevFault` moves one output
  `fault_ps` past it (1 ps in the unit tests, a few ns under Carcilator whose wake clock is 1 ns).
* SDR EDO timing (modes 4, 5, tRC below 30 ns) is modelled: the host samples tREA after RE_n falling (after RE_n rising), the target holds data tRLOH.

## Gaps (not modelled)

* NV-LPDDR4, SCA protocol, Volume Select, ODT Configure, matrix termination, ODT / VREFQ / warm-up cycles, differential RE_c / DQS_c, training
  commands (DCC, Read DQ, Write TX / RX), LUN-level commands D4h / D5h, Read Unique ID, ZQ calibration timing (accepted, busy only), EZ NAND.
* tCEA, tCOH, tRHOH, tIR (SDR output hold / access from CE_n): not checked. tCLR / tAR / tCR / tCR2 are checked.
* tCLS / tCH / tCS of the CE_n-don't-care data-in cases beyond the tCS3 rule.
* NV-DDR2/3 and NV-DDR: see `wip/STATE.md` for what is still open (SV host NV-DDR driver, max sides of the modes 20..22 pulse rules, some NV-DDR latency
  rules not landed ps-exact).
* NV-DDR decisions: tCAD is measured rising edge to rising edge from the previous non-idle cycle (Figure 4-31 note 1); tQH uses tHP >= 0.43 tCK; tAC is not
  checked (DQ is judged against DQS by tDQSQ / tQH); CLK-stopped data input (tDPZ) is not supported; tCKWR is judged in whole clocks.
