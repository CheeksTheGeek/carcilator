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
| Sideband bus | JESD403-1C | `sb`, `i3c` | byte-level `SbDev` (also a `periph` I2C `Behavior`), transaction bus, CRC-8 PEC, the Table 2 CCCs; **pin level** (`i3c`): a target engine and a controller engine for I2C mode and I3C Basic SDR (SDA / SCL, open-drain and push-pull phases, ACK hand-off, T bit parity, PEC, CCCs SETAASA / RSTDAA / SETHID / ENEC / DISEC / DEVCTRL / SETBUSCON / GETSTATUS / DEVCAP, in-band interrupt with MDB 0x00 and tAVAL, timed reset), an independent pin monitor and 18 rules `I3C-H1..H9`, `I3C-D1..D9` |
| SPD5 contents | JESD400-5D.01 | `spd5` | key bytes, CRC-16, reserved bytes, clock / core timing bytes, CL mask, density / width codes, module block bytes 192 / 193, manufacturer ID, write protect of blocks 0~8; reference RDIMM / UDIMM / CUDIMM images and a negative image per rule |
| PMIC5100 (+5000 / 5010) | JESD301-2, JESD301-A.03 | `pmic`, `pmic_tb` | VR enable / disable (R32), power-on / off timeline, PWR_GOOD, status / clear / mask registers, over-voltage shut-down, PWR_GOOD input, address; client delta: four switchers, t1.8V_Ready 3.5 ms |
| TS5111 | JESD302-1A | `ts5111` | identification, SA-pin address, MR7 HID, temperature format, limits / status / clear, tSense_SA |
| CKD01 | JESD82-531B | `ckd` | PLL mode mapping (bypass / single / dual), per-output disable, reset, tSTAB unknown window |
| RDIMM / CUDIMM | JESD305 / 309 / 323 (raw-card level) | `module`; Carcilator `tb_rdimm`, `tb_cudimm` | end-to-end bring-up (Rust level in `module`; under Carcilator the SV reference controller drives the RCD and the DRAMs, see "Module integration" below): SPD read -> PMIC enable (PWR_GOOD) -> RCD programming -> DRAM init -> traffic with the data checked (RDIMM: 2 channels x 2 ranks of `crates/ddr5` x8 DRAMs, rank 1 on the B copy; CUDIMM: CKD clock + host-driven CA) |
| MRDIMM | JESD82-542 / 543 / 552 / 553 | `mrdimm` | operating-mode / fCLOCK matrix of MRCD02 / 03 (also on the measured DCK period), module-type check, the DCA scrambler LFSR (Table 17) and the DCA CRC (3.7.1); the feature-by-feature list with quotes is `mrdimm-features.md` |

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
* Sideband: the bus is modelled at pin level in `crates/ddr5mod/src/i3c` (I2C mode and I3C Basic SDR). Defined here (the licensed set has no MIPI I3C text): the T bit of a read byte is driven by the target and released at the SCL rise, the controller ends an open read with a repeated START inside the T clock, with PEC enabled a read burst is the device's burst length (hub: MR18[1]) followed by the PEC byte with T = 0; the packet layout of an I3C transaction equals the I2C one; HDR modes and ENTDAA are not defined by JESD403-1C and are not modelled; the PMIC and TS5111 have no I3C packet text modelled beyond the generic engine (their own tables 7 ~ 15 of JESD302-1A / 6.17 of JESD301-2 are the same layouts as the hub's).
* PMIC / TS: the register maps are the host region subset that drives the timeline and the status; PWR_GOOD delay (4 ms), step per switch
  (1 ms) and the 1.8 V / 1.0 V / management times inside their limits are model values; secure mode, PMIC power-up configuration timings
  other than the sequence order, and the vendor region are not modelled. Every rule family has Carcilator fault runs (see "Carcilator runs"). The PMIC / TS5111 scenarios judge the model's output pins at probe times with a 2 ns margin around a model value or a spec limit (the 1 ns wake grid), the host-rule runs at "at limit" put the data byte of the transaction at or after the limit.
* CKD: PLL behaviour, ICT / driver / delay words and the ID words are not modelled; tSTAB of the PLL modes and the propagation delay are
  "defined here" (the numeric value is in a table the text extraction does not show).
* MRDIMM: the free-standing digital definitions are implemented and tested against the numbers of the standard (fCLOCK matrix, module type, scrambler LFSR with the Table 16 / 17 mapping, CRC8 D64, the 8-bit training LFSR, the CS configuration modes of Table 7, the rank-mode DCS -> QCS map of Table 8, the MDB BCOM truth table of Table 17); every other clause is listed in `mrdimm-features.md` with its verbatim text and the reason (timing diagrams, analog parameters, register files of the MRCD / MDB).
* Module integration under Carcilator (`rtl/ddr5mod_ref/tb_rdimm.sv`, `tb_cudimm.sv`): see the next section. At Rust level (`tests/module_e2e.rs`, `module_sweep.rs`) the DRAM side stays a `ddr5::bench::Bench` fed from the RCD outputs (2 channels x 2 ranks); under Carcilator each sub-channel has one rank (1Rx8, x8 DRAM): a second rank would need a second controller arbitrating the same DCA bus.

## Module integration under Carcilator

`tools/ddr5mod/build.sh rdimm|cudimm` builds a module: the sideband (`mod_sideband.sv`: SPD5118 hub with the reference SPD image, PMIC, TS5111 on the I2C / I3C bus, the host `sb_host` playing scenario `MOD`, the pin monitor), then per sub-channel (`mod_chan.sv`) the SV reference controller `rtl/ddr5_ref_ctrl/ddr5_ctrl.sv` (parameter `MODSYNC = 1`) and one x8 `ddr5_comp` of `crates/ddr5`; the RCD (`rcd_dev` + `rcd_mon`) sits between the controllers and the DRAMs. Sequence: SPD read through the hub (judged by every SPD5 rule) -> PMIC select + VR enable -> PWR_GOOD -> temperature -> DCK starts, DRST_n released -> RCD programmed through the sideband (RW05, RW01, QRST_n and QCS release, DDR host mode with CA pass-through for the DRAM initialization, which needs the multi-cycle-CS MPCs) -> the controllers initialise the DRAMs through the RCD (DLL reset, ZQ, MR0 / MR6 / MR13 / MR2, 1N) -> the RCD leaves pass-through, parity checking on -> traffic with every read checked by the controller's scoreboard. The link of the module is explicit: a command reaches the DRAM one clock plus tPDM after the controller issued it (the RCD launches half a clock after the DCS sample, the DRAM clock is DCK delayed by tPDM), so `ddr5_params` carries a write adder of 1 clock and a read adder of `1 + ceil(tPDM / tCK)` clocks and the testbench adds the matching delays to the data lines (transport delay tPDM controller -> DRAM, `K * tCK - tPDM` back). The CUDIMM has no RCD: the CKD (single PLL mode written before the clock, outputs unknown for tSTAB) supplies the DRAM clock and the controllers drive the DRAMs directly. Fault runs in module context: an SPD negative image (`+MOD_SPD_FAULT=<rule>`) and an RCD defect on a path the DRAM does not use (`+RCD_FAULT=no_invert`) are caught by their rule and no other; the 20-seed sweep varies the controllers' seeds. Two debugging plusargs exist and are never part of a gated run: `+NOSB` skips the sideband phase (the sideband monitor then reports no checks and the reset is short, so `run_all.sh` rejects such a run) and `+MODTRACE` prints the first command cycles at the host and at the DRAM.

## Carcilator runs

`tools/ddr5mod/run_all.sh` builds nine testbenches (RCD generation 0 at 416 ps, RCD generation 5 at 217 ps, data buffer, SPD5 hub, sideband bus `sb`, CKD `ckd`, MRDIMM configuration `mr`, RDIMM `rdimm`, CUDIMM `cudimm`) and runs
every rule in both kinds (violating / at-limit twin, or defect / clean) plus the SPD5 reference images and negative images, the sideband scenarios
(`sb_*`: I3C rules, hub CCC rules, PMIC and TS5111 rules, bring-up), the CKD scripts (`ckd_*`), the MRDIMM configurations (`mr_*`) and the module runs. A run passes when
it ends ("MOD E2E DONE"), the monitors made checks (> 0), and the `MOD VIOLATION` lines are exactly the expected rule ID (never a timeout, never
an extra rule). Two kinds of scenario inject a host error on purpose and so expect the monitor's finding of that host rule as a `MOD NOTE` line (not a violation): the error packets of `D6` / `D7` (a write with a bad PEC: I3C-H7) and `HO10` (a byte with a bad T bit: I3C-H6); the device under test must survive them, which the host judges. The module runs also require `DDR5 VIOLATIONS: 0` from the DRAM models in every run (fault runs included). Every run is bounded (`timeout`, `prlimit --as`). `tools/ddr5mod/test.sh` runs the unit tests and clippy (`-D warnings`, also
with the `mutation` feature). `tools/ddr5mod/mutate.sh` offsets each limit key by +1 / -1 and requires a failing test and the "applied" marker.
