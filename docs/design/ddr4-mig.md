# The MIG-shaped DDR4 memory interface: controller, DFI, PHY, devices (PLAN.md D1/D2/D4)

Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.

A user design that instantiates AMD's DDR4 SDRAM IP (PG150, UltraScale+) runs under Carcilator with no vendor simulation
model: the shell `ddr4_0` (generated, port-exact, `docs/ref/mig_ddr4_ports.md`) contains our controller, our DFI PHY and,
on the pins, our DDR4 device models. Everything is written from the public specifications and from port lists read in
Vivado; no vendor RTL or model is read, copied or run.

## Layers (D1)

```
user RTL -- app_* / AXI4 --> ddr4_mig_mc / ddr4_mig_axi_mc   (crate ddr4-mig, foreign, clocked ui_clk)
                                  | DFI 4.0, 1:4 (docs/ref/dfi)
                             ddr4_dfi_phy   = DfiPhy (pins)  or  DfiMem (+DDR4_PATH=fast)   (crate ddr4-dfi, foreign)
                                  | DDR4 pins (JESD79-4C)
                             ddr4_comp x lanes (crate ddr4 via ddr4-carc, the device model + timing checker)
```

A user with his own controller attaches at DFI: `rtl/ddr4_mig/ddr4_mig_cores.sv` module `ddr4_dfi_phy` (DFI ports in the
`DFI_C2P/DFI_P2C` bundle of `ddr4_dfi.svh`, DRAM pins out, `dfi_clk` generated inside). A user whose RTL is a controller
attaches at the pins with `ddr4_comp` (docs/design/ddr4.md).

## Fast path and composed path (D2)

Both are selected at run time by `+DDR4_PATH=fast`: the same DFI bundle, the same controller, the same DFI checker.

* Composed: `DfiPhy` turns DFI cycles into pin events (CK, command at tIS = tCK/2, write DQS/DQ with preamble and postamble,
  read capture) for the 8 or 9 `ddr4_comp` devices on the shell's pins; the devices check every JESD79-4C rule.
* Fast: `DfiMem` decodes the commands off the DFI bus, keeps open rows and a sparse store and returns read data with the
  PHY's exact latency (`dfi_rddata_en + tphy_rdlat`). No CK, no pin activity: the shell only toggles `dfi_clk`.
* Proof they agree: `crates/ddr4-dfi/tests/diff.rs` (random legal DFI traffic at ratios 1:1, 1:2, 1:4: identical read data at
  identical DFI phase slots, 0 DFI and 0 device violations) and the Carcilator runs (identical results and identical ui cycle
  counts on both paths).

## DFI timing convention of the model (docs/ref/dfi/README.md; the DFI PDF is login-gated, see there)

`tctrl_delay = R` memory clocks, `tphy_wrlat = CWL + AL - 1` (the PHY delays every lane's write waveform by one clock so write leveling can move it either way), `tphy_wrdata = 0`, `trddata_en = CL + AL`, `tphy_rdlat = 3R`.
Cycle semantics: the controller's signals of cycle n are latched by the PHY mid-cycle; the PHY's signals of cycle n are
what the pins delivered up to the start of cycle n and are registered on the falling `dfi_clk` edge so the controller
samples them at the end of the cycle (no zero-delay race between clocked foreign modules).

## Shell clocking

`ddr4_dfi_phy` generates the memory clock (period `TCK_PS`) and `ui_clk` = memory clock / 4; `c0_sys_clk_*` are accepted
and ignored (the board reference). `sys_rst` (active high) resets the controller; `ui_clk_sync_rst` is `sys_rst`
synchronised to `ui_clk` (4 stages). `RESET_PS` / `CKE_PS` shorten the DRAM power-up waits (200 us / 500 us) and must equal
the devices' `FAST_RESET_PS` / `FAST_CKE_PS`.

## Controller (crate `ddr4-mig`)

Request queue of 8, open-page policy with row hits first, one DRAM command per memory clock phase, every timing a
per-bank / bank-group / global ready time resolved by `ddr4` (`DramParams`), refresh every tREFI (PREA + REF), ZQCS every
`ZQ_EVERY` refreshes, user refresh / ZQ requests (`app_ref_req`, `app_zq_req`), write data FIFO of 8 words (data may precede
or follow its command), read data returned in request order (reorder buffer, deadlock-free), SECDED(72,64) for x72,
AXI4 slave adapter (FIXED/INCR/WRAP, 8..64 byte beats, strobes as byte masks).

Application rules `MIG-CMD-1, MIG-CMD-2, MIG-WR-1, MIG-WR-2, MIG-WR-3, MIG-WR-4, MIG-X-1, MIG-X-2` (docs/ref/mig_ddr4_ports.md, from PG150 v7.1) are checked in the controller foreign module.
`+MIG_NEG=<1..10>` shaves one controller timing value by one clock (the device must report that rule).

## Gates

| gate | command |
|---|---|
| DFI catalogue + negatives (31 rules) | `cargo test -p ddr4-dfi --test catalogue` |
| composed vs fast differential | `cargo test -p ddr4-dfi --test diff` |
| controller on both paths, ECC, AXI, injected bugs | `cargo test -p ddr4-mig --release` |
| ports of the six generated shells | `tools/mig/check_ports.py` (run by `tools/mig/run_all.sh`) |
| Carcilator E2E | `tools/mig/run_all.sh <scratch>` |

## Four-state (D4)

On the native interface: read data carries X from the device (never-written or corrupted cells) through `DfiPhy` / `DfiMem`, the controller and out on
`app_rd_data` / `s_axi_rdata`; the application's write data X bits (native interface) travel to the DRAM pins as X. An X or Z on a control
input is never read as 0: on the application interface it is reported as `MIG-X-1` and the request is not issued, on the DFI
control bundle the phase is deselected and `DFI-X-1` is reported. On the AXI4 slave an X or Z on a valid / ready, or on the fields of a
valid channel (address, id, len, size, burst, `wstrb`, `wlast`), is reported as `MIG-X-2` and the channel is treated as idle for that
cycle; unknown `s_axi_wdata` bits are carried (to the DRAM pins as X, read back as X on `s_axi_rdata`) and are not an error.
E2E: `tb_mig_axi.sv` `+MISUSE=1..5` (fault runs) and `+XDATA=1` (carry). Never-written cells read X on both paths
(`+DDR4_UNINIT=x|zero|<hex>`, default X, applies to the devices and to the fast path alike).

## Ranks (PG150: "one cs_n, cke, odt and one ck pair per rank")

Rank options are the DIMM configurations of the IP (Vivado 2025.2, `tools/mig/configs.tcl`): `mig_x64_dual` (two UDIMM slots: cs_n / cke / odt / ck pair x2),
`mig_x72_rdimm` (dual-rank RDIMM, ECC: cs_n / cke / odt x2, one ck pair, plus the RDIMM `c0_ddr4_parity` output, tied low) and `mig_x72_quad` (two LRDIMM
slots: cs_n / cke / odt x4, two ck pairs; x4 devices, 18 strobes, no DM: port-checked only, the PHY has nine x8 byte lanes). `app_addr` carries the rank above the row (PG150 Table 4-10). The DFI bundle widens `dfi_cs_n`, `dfi_odt`,
`dfi_wrdata_cs_n` and `dfi_rddata_cs_n` to 4 x ranks bits (bit `phase * ranks + rank`, `[verify]`); CKE stays one bit per phase (all ranks), replicated on the pins.
The DIMM parts are modelled with x8 components (4 Gb; 16 Gb for the quad LRDIMM so that the port table's `app_addr` width holds), one per byte lane and rank on shared data nets.

* **Controller** (`crates/ddr4-mig`): bank, tRRD, tFAW, tCCD, tWTR and tRFC state per rank; every rank initialised with its own mode registers (`DramParams::mr_rank`:
  RTT_NOM RZQ/4, RTT_WR RZQ/2, a different RTT_PARK per rank); REF to one rank at a time, staggered by tREFI / ranks, so a rank's tRFC overlaps the other ranks' traffic;
  a user refresh request refreshes every rank in series (tRFC / 2 apart, PG150), ZQCS goes to all ranks in parallel after the open banks of every rank are closed.
  JESD79-4C specifies no rank-to-rank command spacing; the spacing follows from the DQS / DQ drive windows (tRPRE 1 tCK, tRPST 0.5 tCK, a fresh preamble per
  rank): RD->RD 6 clocks, WR->WR 5, WR->RD `WL - RL + 6` (vacuous when CL - CWL >= 5), RD->WR the same-rank rule (+1 across ranks, the ODT pulse of the read must have ended).
  The other ranks' ODT pins are pulsed (ODTH8 = 6; a write: from the command's clock, a read: `RL - WL` later) so RTT_NOM spans each burst; a rank that is written
  while its own pin is high keeps it high ODTH8 from the command (device rule `ODTH`).
* **Device shells**: `tools/ddr4/gen_shell.py --ranks R --lanes L --ranks-inc F` writes the rank generate block (R x components on shared DQ / DQS nets, CS_n[r] / ODT[r],
  fly-by skew per component, `DRV_STATE` per component) to be included in a testbench (Carcilator does not take inouts through a wrapper module).
* **Checks**: `RANK_BUS` (two ranks or a rank and the PHY driving DQS / DQ together; half a clock of read postamble is held), `RANK_ODT` (a shadow of JESD79-4C 5 per
  rank and clock: 0 in a read's disable window, RTT_WR in a write's window, RTT_NOM when the pin was sampled high WL - 2 clocks earlier, else the rank's RTT_PARK) in
  `tb_ddr4.sv` and `tb_mig_native.sv`; `DFI-WR-5` / `DFI-RD-6` (data enable rank equals the command's rank) in the DFI checker.
* Four ranks are simulated at the pins (`tb_ddr4` -R 4: 605 rank changes, 55993 ODT checks, 0 failed) and in the Rust benches (`quad_rank_composed_is_clean`); the 4-rank MIG shell is the x4 LRDIMM option and is not.
* **Negative runs** (one step): `+NEG=18` RD->RD, `+NEG=19` WR->RD (DDR4-1600), `+NEG=21` no ODT on the other ranks (`tools/ddr4/run_all.sh`), `+MIG_NEG=11 / 12 / 14` on the MIG
  shell (`tools/mig/run_all.sh`), `cargo test -p ddr4-mig --test ranks`. WR->WR between ranks (5 clocks) is not observable by anything in the device model and has no negative.

## Training (the PHY's calibration engine, `crates/ddr4-dfi/src/train.rs`)

`init_calib_complete` rises only after the controller's three leveling handshakes (`dfi_wrlvl_en`, `dfi_rdlvl_gate_en`, `dfi_rdlvl_en`) were answered, and with the
pin-level PHY the answers come from the DDR4 devices on the pins (PHY-initiated training: the engine drives the pins itself while the controller waits; DFI 5.x
"PHY-independent" in spirit, the DFI specification itself is still not on disk):

1. **Write leveling** (4.7): MR1 A7 (RTT_WR cleared first), eight DQS pulses one quarter clock apart, the device's CK-sample feedback on DQ (0, X inside tWLS / tWLH, 1);
   each byte lane's DQS and data are placed at the 0 -> X -> 1 transition nearest the nominal position. Nothing found: `WL-RANGE lane L`.
2. **Read gate**: MR3 A2 with the staggered MPR format (a different pattern on every DQ, unique over 8 beats), four READs, one per capture shift 0..3 quarter clocks;
   the passing window per lane is recorded. Nothing passes: `RD-GATE lane L` (the lane's data arrives outside the training range).
3. **Read centring**: the capture of each lane is placed in the middle of its window; the lane's capture then moves one more quarter clock later (the delay lines
   below only delay: the baseline is the late end of the lane's window).
4. **Per bit stages, rank by rank** (all inside the third handshake: `dfi_rdlvl_resp` answers only after the last rank was verified, DFI-TRN rules unchanged):
   * **Read DQ deskew** (`RD-DESKEW rank R lane L bit B`): MPR serial format, location 0 (0x55 on every DQ: every bit toggles every beat); one READ per tap value
     0..47 of a per bit read data delay line (`tap_ps` = tCK / 4 / 24: 8 ps at DDR4-2400, 6 ps at DDR4-3200), all bits stepping together; the longest run of passing taps of
     a bit is its window, the tap in the middle is kept (a window under 4 taps: `RD-DESKEW`).
   * **VrefDQ start**: MR6 VrefDQ training mode (4.13: entry MRS with A7 / range, value MRS after tVREFDQE, exit MRS after Vref_time, tVREFDQX) sets code 25 of range 1
     (76.25 %), the middle of the range.
   * **Write DQ deskew** (`WR-DESKEW`): per tap value 0..47 of a per bit write delay line (tap 24 = the classic position, centred on DQS; the PHY's waveform for DQ / DM_n
     is generated a quarter clock early and the line adds `Q + (tap - 24) x tap_ps`) an alternating 0xff / 0x00 BL8 burst is written to a scratch row and read back through
     the trained read path; the passing taps of every bit give its window, as above. **DM_n** follows (`WR-DM`): the DQ taps are fixed, DM_n is swept with a mask pattern
     whose masked beats must keep a prefilled value (DM_n sampled in the wrong beat or inside the mask corrupts the read-back).
   * **VrefDQ** (`VREF-RANGE` / `VREF-COMMON`): in training mode a write / read-back experiment for every code of range 1 (range 2 too when the passing run reaches an end of
     range 1), each after Vref_time (150 ns); a code passes when every bit of every byte lane reads back; the middle of the longest passing run is committed (MR6 is common to the
     components of a rank, one value for all lanes, no PDA): no passing code on all lanes while one lane passes alone is `VREF-COMMON`. The write DQ deskew then runs again at
     the trained VrefDQ (the eye is widest there; the centres follow it).
   * **Verify** (`VERIFY`): a data dependent pattern written and read back with everything trained, then the scratch cells are zeroed, the row precharged and the rank refreshed
     (a REF follows every stage: a 30 us calibration must not leave the device owing refreshes).
   Per rank: every rank has its own tables (`Taps` in the PHY: the data enables select by `dfi_wrdata_cs_n` / `dfi_rddata_cs_n`), trained against its own components (rank 1's
   receivers 24 ps apart from rank 0's give delays 3 taps apart, `crates/ddr4-dfi/tests/eye_train.rs`). The trained delays and VrefDQ are printed (`DDR4 CAL read DQ deskew rank R lane L: delay taps
   (window) per DQ: ...`, `write DQ deskew`, `write DM_n deskew`, `VrefDQ rank R: range 1 code N = P % of VDDQ (passing codes a..b = x % .. y %)`) and kept in `TrainReport`.

Resolution of the lane stages is the PHY's event grid, a quarter clock, per byte lane. The PHY delays every lane's write waveform by one clock nominally (ring of 16 events,
`wr_n` 0..7, nominal 4) and may delay its capture 0..4 quarters (so `tphy_rdlat` is 3R, `tphy_wrlat` WL - 1); the per bit stages work in taps (see above); the pins carry the early
waveform and the delays of the active rank (`PinDrive::dq_e`, `wr_dly_ps`, `rd_dly_ps`), the board / the shell applies them (`PinBench`; `ddr4_dfi_phy` as transport delays). The trained delays are printed
(`DDR4 CAL write leveling lane L: ...`, `read gate`, `read centring`); a failed stage prints `DDR4 CAL FAIL: <reason>` and ends the run (`io.fatal`), it does not hang.
The board is in the testbench: fly-by skew of CK / command per component (`FLYBY_BASE`, `FLYBY_STEP`), read data trailing DQS (`DQSQ_BASE`, `DQSQ_STEP`) and `BAD_LANE`
(untrainable). `cargo test -p ddr4-dfi --test train` and `cargo test -p ddr4-mig --test native` run the same engine against the device models with a board model
(`PinBench::set_board`): trained traffic passes with 0 violations, the same board untrained fails, a late-data lane and an open-DQ lane fail by name.

**The data eye and the per bit board.** The device model has the DQ data eye (docs/design/ddr4.md DD9: Rx mask TdIVW around DQS + tDQS2DQ per bit, VrefDQ mapped into the window, TdIPW,
per bit read window tDQSQ .. tQH). The board has per bit skew: `Board::wr_bit_sk` / `rd_bit_sk` / `rd_stuck` in `PinBench` and, in the Carcilator testbench `tb_mig_native.sv`
with `-D EYEBRD` (component shell from `gen_shell.py --eye`: parameters `EYE_*`, `WR_SK_*`, `RD_SK_STEP`, input `CALIB_DONE`), the same pattern: DQ b of lane l reaches its component
WSB + WSS x ((5 b + 3 l) mod 8) ps after DQS (20 + 19 k at DDR4-2400, 15 + 12 k at DDR4-3200), the PHY RSS x ((3 b + l) mod 8) ps after the lane's read data, the receivers sit up to
+-16 ps from their strobe, read data of bit b is final 5 b (2 b) ps after the strobe and valid for 0.8 UI. Rx mask hits of the sweeps themselves (a delay beyond a window is a probe,
not a violation) are counted apart before `init_calib_complete` (`DDR4 EYE-SWEEP-HITS`), exactly like the write leveling sweeps (`WL-SWEEP-EDGES`). `+DDR4_NOBIT` runs the lane stages only
(the untrained negative run). Delay lines are transport delays on the pins of `ddr4_dfi_phy` (an `#(wd)` NBA per bit with a run-time delay).

## Gates

| gate | command |
|---|---|
| DFI catalogue + negatives (33 rules) | `cargo test -p ddr4-dfi --test catalogue` |
| composed vs fast differential | `cargo test -p ddr4-dfi --test diff` |
| training against a board | `cargo test -p ddr4-dfi --test train`, `cargo test -p ddr4-mig --test native` |
| controller on both paths, ECC, AXI, ranks, injected bugs | `cargo test -p ddr4-mig --release` |
| ports of the nine generated shells | `tools/mig/check_ports.py` (run by `tools/mig/run_all.sh`) |
| Carcilator E2E | `tools/mig/run_all.sh <scratch>` |

## ECC read-modify-write

`wr_bytes` does not serialize the interface: PG150 (Read-Modify-Write Flow) says the RMW "ties up a group machine" and `app_rdy` is not asserted only when all group FSMs
are occupied. Up to four RMWs are in flight (`RMW_MAX`), each with its own internal read; a younger request to the same burst address waits for the merged write (queued ahead
of it), everything else passes. `MigStats::max_rmw`; test `wr_bytes_read_modify_writes_overlap`.

## Results of the runs of 2026-11-28 (Carcilator, `taskset -c 2-3`)

| run | result |
|---|---|
| `tb_ddr4` x8 DDR4-2400R, 1 rank, all 19 directed feature tests | `DDR4: PASS (719 reads checked, 1106 writes, 2 refreshes, 19 feature tests, 2046 feature checks)`, `DDR4 VIOLATIONS: 0`, detected CRC 3 / parity 16 = injected |
| `tb_ddr4` x8 DDR4-1600K, 2 ranks | `DDR4: PASS`, 617 CAS commands changed rank, 37501 ODT checks (0 failed), 0 bus conflicts, 0 violations |
| `tb_ddr4` x8 DDR4-2400R, 4 ranks | `DDR4: PASS`, 605 rank changes, 55993 ODT checks (0 failed), 0 bus conflicts, 0 violations |
| rank negatives (DDR4-1600K, 2 ranks) | `+NEG=18`: 10 x `RANK_BUS` only; `+NEG=19`: `RANK_BUS` only; `+NEG=21`: `RANK_ODT` only |
| MIG native x64 (single rank, trained), 4000 transactions | `MIG: PASS (2018 reads checked, 1982 writes, 10860 ui cycles)`, DDR4 / DFI / MIG violations 0; write leveling DQS delay 5 quarter clocks (+187 ps), read capture 2 (+375 ps), lane 7: 3 (+562 ps) |
| MIG x72 ECC, x64 AXI4, x64 x16 parts, x64 single-ended clock | all PASS, 0 / 0 / 0 violations, trained (x16: four x16 components, one bank group bit; `se`: `c0_sys_clk_i`) |
| MIG dual rank UDIMM x64 (2 CK pairs, DDR4-1866) | `MIG: PASS (986 reads checked, 1014 writes)`, 676 rank changes, 25866 ODT checks (0 failed), 0 bus conflicts; `+MIG_NEG=11 / 12`: `RANK_BUS` only, `14`: `RANK_ODT` only |
| MIG dual rank RDIMM x72 ECC | `MIG: PASS (274 reads checked, 326 writes)`, 8037 ODT checks (0 failed), 0 bus conflicts |
| untrainable board (`BAD_LANE=5`, 1500 ps late read data) | `DDR4 CAL FAIL: RD-GATE lane 5: ...`, `DDR4 CAL: calibration failed ...`, the run ends with 0 reads / 0 writes (no hang) |
| independent DFI master (`tb_dfi_master.sv`), composed and fast | `DFIM: PASS (286 reads checked, 314 writes, ...)`, DDR4 and DFI violations 0 (4509 DFI cycles, 1271 commands monitored); faults 1..4: `DFI-WR-1`, `DFI-RD-3`, `DFI-WR-4`, `DFI-X-1` reported |
| `cargo test -p ddr4-dfi` / `-p ddr4-mig --release` | catalogue 5, diff 3, train 4, native 8, axi 4, ranks 4, app_rules 3, refzq 1: all pass; trained traffic: 0 violations, the same board untrained: 195 of 195 reads wrong |

## Results of the runs of 2026-11-29 (per bit training and the DQ data eye; Carcilator, `taskset -c 1`)

| run | result |
|---|---|
| `tools/mig/run_all.sh` (all configurations, negatives, faults) | `ALL PASS`; every composed / fast pair passes with `DDR4 / DFI / MIG VIOLATIONS: 0` (n64 15051 reads, e72 ECC, a64 AXI, x16 parts, se, dual UDIMM, dual RDIMM); the composed run only differs from the fast one by the calibration time in ui cycles (n24: 28066 vs 21046) |
| eye testbench DDR4-2400 (`n24`, `-D EYEBRD -D TCKPS=833 -D G2400`), composed | `MIG: PASS (4975 reads checked, 5025 writes)`, `DDR4 VIOLATIONS: 0`, `DFI VIOLATIONS: 0`, `DDR4 EYE-SWEEP-HITS: 26317` (the probes of the sweeps); VrefDQ range 1 code 16 = 70.40 % (passing codes 1..31 = 60.65 % .. 80.15 %); lane 0 write taps 19 11 19 9 13 17 10 16 (8 ps per tap, windows e.g. 6..33), read taps 26 22 18 23 19 17 21 17 |
| eye testbench DDR4-3200 (`n32`), composed | `MIG: PASS (4975 reads, 5025 writes)`, 0 / 0 / 0 violations, `EYE-SWEEP-HITS: 31782`; VrefDQ code 16 = 70.40 % (codes 5..27 = 63.25 % .. 77.55 %); lane 0 write taps 19 12 20 9 15 17 11 18 (6 ps per tap), DM_n tap 25 (window 23..28), read taps 34 33 31 33 32 31 33 32 (windows cut by the end of the 48 taps at 47) |
| the same two benches untrained (`+DDR4_NOBIT`: lane stages only) | `MIG: FAIL` (986 reads wrong / unknown), `DDR4 VIOLATIONS: 129516` (2400) / `140657` (3200), `DDR4 TdIVW violated` |
| the same two benches on the fast path | `MIG: PASS`, identical read / write counts (4975 / 5025) |
| `tools/ddr4/run_all.sh` (x8 / x16 at DDR4-1600K / 2400R / 3200AA, 19 directed feature tests, x4, 2133->3200, hot, two ranks, hand-typed timings, 10 + 6 + 1 negatives, rank negatives) | all `DDR4: PASS`, `DDR4 VIOLATIONS: 0`, detected errors == injected; negatives name exactly their rule |
| `cargo test -p ddr4` (with and without `--features mutation`) | 239 passed each; `-p ddr4-dfi` 18, `-p ddr4-mig` 22 passed; `cargo clippy --all-targets -D warnings` clean (also with `--features mutation`) |
| `crates/ddr4-dfi/tests/eye_train.rs` | untrained: 4074 (2400) / 4991 (3200) device violations, 25 / 100 of 100 read clocks wrong; trained: 0 violations, reads identical to the fast path; two ranks 24 ps apart trained 3 taps apart; named failures `WR-DESKEW rank 0 lane 5 bit 3`, `RD-DESKEW rank 0 lane 2 bit 7` |

## Known gaps

* **DFI**: the specifications are on disk (/root/hw-specs/dfi) and the DFI side (the shell's `ddr4_dfi.svh` bundle, `DfiMon`, the model PHY) implements DFI 4.0 at ratio 1:4;
  every rule of the checker (`DFI-*`, 63) cites its section / table and lists the DFI revisions that carry it (docs/ref/dfi/rules.md, versions.md). Rank layout of the widened bundle
  and the PHY-initiated training handshake follow the DFI 4.0 tables (T7, T10, T18). No 3DS, no DBI/CRC/parity movement.
* **Training**: write leveling, read gate and centring (per byte lane, quarter clock), per bit read and write DQ deskew and DM_n deskew (taps), VrefDQ and per rank tables are real
  and verified against the device models' data eye. Not done / limits: write leveling and the read gate are measured on rank 0 and used for every rank (the lane delays `wr_n` /
  `rd_r` are not per rank; only the per bit taps and VrefDQ are); VrefDQ is one value per rank (no per-DRAM addressability: lanes with different eye centres share a code, `VREF-COMMON`,
  which the passing window of the DDR4-2400 / 3200 eye leaves no room to provoke, so that reason has no negative test, and `VREF-RANGE`, `WR-DM` and `VERIFY` have none either);
  the start of the write deskew is a fixed VrefDQ (range 1 code 25, 76.25 %), so a board whose eye centre is more than about 8 % of VDDQ from it fails the first pass (`WR-DESKEW`)
  before VrefDQ is ever swept; a bit can only be advanced by about a quarter clock minus half its data window by the write delay line (24 taps) and delayed by 23 more;
  the scratch row (bank group 0, bank 0, row 0x1ff0, column 0) is left zeroed (the fast path reads X there under `+DDR4_UNINIT=x`; no traffic of the testbenches touches it); no periodic
  re-calibration; a back-to-back read of another rank within a quarter clock of a shifted capture sees the new rank's read delays. The independent DFI master (`tb_dfi_master.sv`)
  does not run the leveling handshakes. The eye shell (`gen_shell.py --eye`) is x8 only; the multi-rank Carcilator configurations train every rank against devices without an eye
  (ranks with different receivers are tested in `crates/ddr4-dfi/tests/eye_train.rs`). The read data window of the device (`tDQSQ` .. `tQH`) is applied pessimistically: a bit is
  unknown outside it even when two consecutive beats carry the same value.
* The four-rank MIG option (`mig_x72_quad`, x4 LRDIMM) is port-checked only. PG150: read from the public v7.1 PDF (2015); the current 1.4 guide could not be read. The AXI4 slave details and the ECC / AXI4-Lite control registers are `[verify]`/`[newer?]`
  rows; the control port is a stub. `app_autoprecharge` is not modelled. DIMM options other than the three above (RDIMM parity, LRDIMM logical ranks / `C` bits, mirroring) are not modelled.
* `MIG-X-2` gating ("the channel is treated as idle for the cycle") lives in the Carcilator glue (`ddr4-mig-carc`); the Rust tests assert the report and the carry of
  `s_axi_wdata` unknowns through `AxiAdapter`, the Carcilator runs (`+MISUSE=1..5`) assert the report, but nothing asserts the channel really stays idle.
* CKE is shared by the ranks (one bit per phase in the DFI bundle); power-down / self refresh are all-rank.
