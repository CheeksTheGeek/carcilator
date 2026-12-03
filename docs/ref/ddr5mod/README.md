<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# ddr5mod: the DDR5 module ecosystem

Rust models, monitors and Carcilator runs for the devices of a DDR5 DIMM, written from the licensed JEDEC texts in
`/mnt/ssd/carc-models-specs/modules` (short cited quotes only; no vendor simulation models). Crates: `crates/ddr5mod` (pure Rust, workspace
member, simulator independent), `crates/ddr5mod-carc` (Carcilator foreign modules, out of workspace). Reference RTL: `rtl/ddr5mod_ref`
(script-driven testbenches). Tools: `tools/ddr5mod` (`build.sh`, `run_all.sh`, `test.sh`, `mutate.sh`, `gen_shell.py`;
`crates/ddr5mod/examples/d5mtool.rs` writes the scenario scripts). Rule catalogue: `rules.md` (generated from the code, tests fail when they
differ). Limit keys for mutation: `mutation-keys.txt`. Mutation outcome: `mutation-report.md`.

## What is modelled

| Device | Spec | Module | Checks |
|--------|------|--------|--------|
| RCD01..06 | JESD82-511 .. 516 | `rcd` (`model`, `generation`, `cw`, `mon`, `host`, `bench`, `scen`) | 18 host-side rules (`RCD-I*`: control-word spacing per speed band, reserved bits, read-only / global words, tSTAB02, fCLOCK, X pins, tCSALT, tPDEX, SRE pulse / tCKoff, pass-through preconditions, reset skews) and 21 output rules (`RCD-O*`: DDR / SDR mapping, idle, B-copy inversion, QCS forwarding / blocking / parity cases, ALERT_n timing / width / static hold, latency adder, tPDM in ps, CW forwarding, MR63 read, reset / QRST_n / QCS release, pass-through, DCS / DCA / QCS training, clock-stop self refresh, error log, error blocking) |
| DB01 | JESD82-521 | `db`, `db_tb` | BCOM sequences (MRW 7, MRR 4, MPC 3, WR / RD / PDE 1 data cycles), reserved bits, X pins, control words (paged), DB_WL / DB_RL window equations per nibble with the fractional training words, burst length, non-target termination, power down, BCOM training mode, tPDM_RD window |
| SPD5118 hub | JESD300-5B | `spd5118` | NVM in 16 write-protectable blocks, MR0..MR52, I2C legacy addressing (MR11 page / 2-byte), HID address, CCCs (SETAASA / RSTDAA / SETHID / ENEC / DISEC / GETSTATUS / DEVCAP), write recovery (busy NACK), parity T bit, hub temperature sensor registers and limits |
| Sideband bus | JESD403-1C | `sb` | byte-level `SbDev` (also a `periph` I2C `Behavior`), transaction bus with I3C Basic SDR framing, CRC-8 PEC, the Table 2 CCCs |
| SPD5 contents | JESD400-5D.01 | `spd5` | key bytes, CRC-16, reserved bytes, clock / core timing bytes, CL mask, density / width codes, module block bytes 192 / 193, manufacturer ID, write protect of blocks 0~8; reference RDIMM / UDIMM / CUDIMM images and a negative image per rule |
| PMIC5100 (+5000 / 5010) | JESD301-2, JESD301-A.03 | `pmic`, `pmic_tb` | VR enable / disable (R32), power-on / off timeline, PWR_GOOD, status / clear / mask registers, over-voltage shut-down, PWR_GOOD input, address; client delta: four switchers, t1.8V_Ready 3.5 ms |
| TS5111 | JESD302-1A | `ts5111` | identification, SA-pin address, MR7 HID, temperature format, limits / status / clear, tSense_SA |
| CKD01 | JESD82-531B | `ckd` | PLL mode mapping (bypass / single / dual), per-output disable, reset, tSTAB unknown window |
| RDIMM / CUDIMM | JESD305 / 309 / 323 (raw-card level) | `module` | end-to-end bring-up: SPD read -> PMIC enable (PWR_GOOD) -> RCD programming -> DRAM init -> traffic with the data checked (RDIMM: 2 channels x 2 ranks of `crates/ddr5` x8 DRAMs, rank 1 on the B copy; CUDIMM: CKD clock + host-driven CA) |
| MRDIMM | JESD82-542 / 543 / 552 / 553 | `mrdimm` | operating-mode / fCLOCK matrix of MRCD02 / 03, module-type check (configuration limits only: see below) |

Every pin model is four-state (`ddr5::Bits`: value and unknown planes). The numeric spec limits of the RCD, data buffer, PMIC, TS, hub and
CKD checkers (the 33 keys of `mutation-keys.txt`) are read through `mutation::lim` / `limu`; thresholds that are bit-pattern rules (the SPD
byte rules, command encodings, reserved bits) are not numeric limits and have no key: they are covered by the per-rule negative images /
scripts, not by the mutation run. `tests/limits_kat.rs` holds the limits as literal spec values so that a mutated limit cannot move its
own expectation.

## Rule outcomes

A *host-side* rule (`I*`) has a violating script and an at-limit twin that must stay clean; an *output* rule (`O*`) has a device defect
(`RcdFault`, `DbFault`, `HubFault`, ...) that breaks exactly that rule and the clean run of the same script. The monitors (`RcdMon`, `DbMon`)
are independent of the models: they rebuild what the outputs must be from the pins (their own control-word mirror, decoder and slot table)
and compare the zero-delay "core" outputs after each launching edge and the delayed outputs in picoseconds (the tPDM window).

## Defined here (the spec leaves it open) and gaps

* RCD: the SDR2 QCS placement (RW00[1] = 1: CS in the first of the two held cycles, SDR1: the second), the parity-error blocking after the
  first error (cleared by CMD 9 / 10 or by the end of a re-enabled pulse), `tPDM` model value (mid window), the DCS / DCA training result
  latency (output at the evaluating edge, limit 20 tCK), the SDR error-log layout (same as DDR), the QCSTM pattern (toggle every cycle),
  clock-stop self refresh entry (DCS_n low for tCSSR after SRE; exit on the next DCS_n low after it rose), tMRC for RCD06 / tMRD2N_L2
  extrapolations (the RCD05 / 06 columns that the text extraction does not show follow the legible +8 / +10 per-band progression).
  The control-word spacing limits are per speed band (fCLOCK columns 2030 ... 4669 MHz) taken from Table 190 of each generation; the
  ALERT_n pulse width is 0.03 x data rate nCK (96 at DDR5-3200 ... 276 at 9200 in the legible tables).
  Not modelled: DFE training, loopback, VrefCA / VrefCS words, dual-frequency change, output-delay words (RW12..1E) and the sideband bus
  protocol of the RCD itself (one control-word write entry point, `Rcd::sb_write`, is shared by the in-band and the sideband path), the in-band
  event interrupts.
* DB: the data bits are not modelled (enable windows only); DRAM mode registers other than MR0 are not snooped (CWL = CL - 2); the
  postamble is one nCK, the preamble 2 nCK.
* Sideband: I2C mode is bit-level through `periph` (the Carcilator SPD5 runs); I3C Basic SDR (push-pull hand-off, T bit, IBI arbitration,
  DEVCTRL) is transaction-level only; the I3C packet layout equals the I2C one and PEC is CRC-8 (0x07), both "defined here".
* PMIC / TS: the register maps are the host region subset that drives the timeline and the status; PWR_GOOD delay (4 ms), step per switch
  (1 ms) and the 1.8 V / 1.0 V / management times inside their limits are model values; secure mode, PMIC power-up configuration timings
  other than the sequence order, and the vendor region are not modelled. The PMIC, TS, CKD and MRDIMM rules and the CCC / I3C-mode / NVM-corrupting
  hub rules (SPD5118-O7, O8, O9, O10, O12) run at Rust level only (scoreboards with the device defects: NOT done under Carcilator); the
  Carcilator fault runs cover the RCD, the data buffer, the SPD5 contents rules and the hub's I2C-mode rules O1~O6 and O11 (host probe).
* CKD: PLL behaviour, ICT / driver / delay words and the ID words are not modelled; tSTAB of the PLL modes and the propagation delay are
  "defined here" (the numeric value is in a table the text extraction does not show).
* MRDIMM: provided are the MRCD fCLOCK matrix and the module-type check. Not modelled, with reasons: the MRCD control-word and CA / CS
  behaviour is the RCD02 / 03 text (covered by `rcd`), the multiplexed-rank CA path (mux 2N) is described only by timing diagrams, and the MDB
  data path (2:1 rank multiplexing, PS0 / PS1 strobe selects) is defined by analog timing parameters without a digital state machine beyond
  the DB01 BCOM command set.
* Module integration: the DRAM side is a `ddr5::bench::Bench` (the controller reference of `crates/ddr5`) per (channel, rank) fed
  cycle by cycle with the RCD's outputs: the RCD -> DRAM link is slot aligned (QCK = DCK delayed by the same tPDM), the picosecond delay is
  judged by the RCD monitor. The multi-cycle-CS MPCs of the DRAM initialization (DLL reset, ZQ start / latch) are issued DRAM-side by the
  Bench because the RCD forwards them only in CA pass-through mode; the mode-register writes, SET_1N and all traffic go through the RCD.
  The module run is not a Carcilator run: the SV reference controller `rtl/ddr5_ref_ctrl` is not wrapped around the module (the `ddr5-carc` README lists multi-rank shells as a gap; instantiating two `ddr5_comp` behind the foreign RCD was not tried here), so the end-to-end module bring-up and its 20-seed sweep run at Rust level (`tests/module_e2e.rs`, `tests/module_sweep.rs`).

## Carcilator runs

`tools/ddr5mod/run_all.sh` builds four testbenches (RCD generation 0 at 416 ps, RCD generation 5 at 217 ps, data buffer, SPD5 hub) and runs
every rule in both kinds (violating / at-limit twin, or defect / clean) plus the SPD5 reference images and negative images. A run passes when
it ends ("MOD E2E DONE"), the monitors made checks (> 0), and the `MOD VIOLATION` lines are exactly the expected rule ID (never a timeout, never
an extra rule). Every run is bounded (`timeout`, `prlimit --as`). `tools/ddr5mod/test.sh` runs the unit tests and clippy (`-D warnings`, also
with the `mutation` feature). `tools/ddr5mod/mutate.sh` offsets each limit key by +1 / -1 and requires a failing test and the "applied" marker.
