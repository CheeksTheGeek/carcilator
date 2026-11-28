<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# ddr4-carc

The `ddr4` device model (`docs/design/ddr4.md`, DD1-DD3, DD8) as a Carcilator foreign module, `ddr4_carc::Ddr4Device`: one value per
DDR4 component, COMBINATIONAL (no `carc_clock`): Carcilator evaluates it on every input change and `io.time()` is the simulation time.

* `src/lib.rs`: the `Foreign` glue. Inputs are read as four-state planes into `ddr4::PinsIn`, `Device::eval(t_ps, &PinsIn)` runs, every
  violation is printed through `io.print` as `DDR4 VIOLATION [<instance>] DDR4 <rule> violated at ...`, the outputs and output
  enables are set with `set_output_planes`. The device carries the whole feature set (`ddr4::features::install`: CAL and gear-down re-timers first, then
  CRC, CA parity, MPR, write leveling, VrefDQ, PDA, ODT, then MPSM, CT, PPR, DLL off, frequency change, temperature, read preamble training, equalization, TDQS).
  The last instance to finish prints `DDR4 DEVICE-DETECTED: CRC(error) <a> PARITY(error) <b>`, `DDR4 WL-SWEEP-EDGES: <n>` and `DDR4 VIOLATIONS: <total>`:
  CRC and parity errors (the DRAM is meant to detect the ones a test injects) and the tWLS / tWLH reports of a write-leveling DQS sweep are counted apart and are
  not violations; the gate compares the detected errors with the injected ones.
* `src/image.rs`: per-component memory image (`+DDR4_LOAD` / `+DDR4_DUMP`).
* `src/bin/ddr4_params.rs`: the reference controller's parameter include (resolved nCK timings, latencies, MR0-MR6 opcodes).
* Shell: `tools/ddr4/gen_shell.py <width> <density> <grade>` (the JEDEC pins, inout split as DD3; plus two simulation-control extras: the `TEMP_C` input and the
  `ODT_STATE` output, the model's on-die termination per byte lane; the core reads ALERT_n as an input too, pulled up). Reference controller + PHY + testbench:
  `rtl/ddr4_ref_ctrl/`. Build: `tools/ddr4/build.sh`; gate: `tools/ddr4/run_all.sh <scratch dir>`.

## Parameters (of the generated component, forwarded to `ddr4_core`)

`WIDTH` 4/8/16, `DENSITY_GB`, `GRADE` (a speed bin as printed in section 10, `DDR4-2400R`), `TCK_PS`, `TIME_UNIT_FS`, `FAST_RESET_PS` /
`FAST_CKE_PS` (shortened power-up waits for simulation, 0 = 200 us / 500 us), `HOT`, `OPTIONAL_BIN`, `DBI_ADDS_TDBI`, `TRFC_OPTION`. The shell
adds `tDQSCK_PS` / `tDQSQ_PS`, transport delays on the read outputs (DQS and DQ from the clock edge; DQ/DM further from DQS). They are NOT `assign #d`: that delay is inertial (IEEE 1800 10.3.3) and removes every pulse shorter than the delay, which made all LiteDRAM reads X with a 2000 ps board round trip; the shell delays the enable and the value with non-blocking assignments instead.

## Time unit

`Io::time()` is in the design's global time precision, which the foreign API does not expose. `TIME_UNIT_FS` (default 1000: a `1ps/1ps`
design) states it; the first CK period seen is compared with `TCK_PS` and a mismatch is fatal ("TIME_UNIT_FS ... is not the design's
time precision"). Verified: the same design under `1ns/1fs` reports times 1000x larger.

## Plusargs

`+DDR4_STRICT` (first violation fatal), `+DDR4_FAST_INIT=<reset_ps>,<cke_ps>` (overrides the parameters), `+DDR4_UNINIT=x|zero|<hex>`,
`+DDR4_LOAD=<file>` / `+DDR4_DUMP=<file>` (the instance name is appended as `<file>.<instance>`, or replaces `%m` in the argument),
`+DDR4_STATS` (evaluation counters), `+DDR4_QUIET` (count violations, do not print each; at most 400 per instance are printed anyway, 3 per rule unless `+DDR4_PRINT_PER_RULE=<n>`), `+DDR4_TRACE=<from_ps>,<to_ps>` (debug trace of decoded commands except NOP, committed write bursts with the captured DQ/DM_n, and read bursts with the beats scheduled, as `DDR4 TRACE [<instance>] t=.. cyc=.. ...`; the diagnosis aid that located the LiteDRAM X reads in the shell, docs/ref/litedram-ddr4.md F9).

## Foreign-module facts learned here

* Every output must be set on EVERY evaluation. An output left unset reads X in the generated model (contrary to the "keeps its previous
  value" wording of `foreign.rs`): the first version set only changed outputs and every DQ/DQS/enable stayed X.
* `inout` port connections must be a whole net or a constant part select written `[hi:lo]` (not `+:`) of constants (a `localparam`
  derived from the generate variable is fine); unconnected `inout` ports are refused, so the testbench ties them to dummy nets.
* `Drop` of the instances runs at `$finish` (the summary lines and `+DDR4_DUMP` rely on it).

## E2E-DDR4 (`tools/ddr4/run_all.sh <scratch>`)

`rtl/ddr4_ref_ctrl/` holds two controllers that share one pin bus (`tb_ddr4.sv` switches from the first to the second when the first is done):

* `ddr4_ref_ctrl.sv` + `ddr4_phy.sv`: the random-traffic controller of the first version (power-up per 3.3.1, MRS MR3,6,5,4,2,1,0, ZQCL, a 4-entry
  command queue with per-bank / per-bank-group ready times, BL8 / BC4 / OTF, auto precharge, refresh, power-down and self-refresh excursions, a
  scoreboard that compares every read burst with `!==`). `NEG` (parameter, or `+NEG=<n>` at run time) shortens one rule by one clock (1 tRCD, 2 tRP,
  3 tRAS, 4 tRRD_L, 5 tCCD_L, 6 tWTR_L, 7 tRFC, 8 tFAW, 9 tWR, 10 tRTP); `+NTXN=<n>` sets the number of transactions.
* `ddr4_bfm.sv` + `ddr4_bfm_tests*.svh`: the directed feature tests, a bus functional model written from JESD79-4C. It owns the command bus, the
  DQ/DQS/DM_n pins, ODT, PAR, TEN, the case temperature and the clock period; every test starts with a full power-up of the devices (RESET_n pulse,
  MR3,6,5,4,2,1,0, ZQCL) with the opcodes it needs, so tests are independent. `+TESTMASK=<hex>` selects tests (bit n = test n), `+NEG=<n>` (n >= 11)
  applies one deliberate one-step violation to the rule of a test.

Board model (`tb_ddr4.sv`, so that the trainings have an answer): component c sees CK, the command/address pins and ODT `SKEW_BASE + FLYBY_PS * lane(c)` ps
late (fly-by; `SKEW_BASE` defaults to 3/16 tCK, above tWLS = 0.13 tCK so that the write-leveling sweep starts on the "CK low" side) and its read DQ trails its
DQS by `DQSQ_BASE + DQSQ_STEP * lane(c)` ps. The random-traffic PHY carries a fixed write-path delay (`WD` = `SKEW_BASE`, the coarse answer) and a read capture delay
of 3/20 tCK. Write data is driven from the controller's CK (tDQSS = 0 at the controller) delayed per byte lane by the write-leveling result; reads are
captured on the device's DQS delayed per byte lane by the read-training result, inside a window opened 5/8 tCK before the first beat.

| Test | What runs end to end | Checked against |
|---|---|---|
| 0 basic | init, mixed BL8/BC4 traffic over banks and rows | read data |
| 1 dm_dbi | DM (MR5 A10): old data kept in masked byte lanes, all-masked BC4; write DBI (MR5 A11), data with many zeros; read DBI (MR5 A12, MR0 CL = the "supported CL with read DBI" CL): DBI_n low exactly when the decoded byte has more than 4 zeros | merge of old/new data, the DBI rule of 4.11 |
| 2 mpr | page 0 serial / parallel / staggered for every location (spec Tables 46-54), a page-0 write (A7:A0), pages 2/3 | the spec's tables |
| 3 write_leveling | MR1 A7, a DQS pulse per sweep step (1/32 tCK) on every lane at once, the DQ feedback per lane; X (the model's answer inside tWLS/tWLH of a CK edge) is "edge here" and stepped past; the delay is the middle between the last 0 and the first 1; the result is used for the following writes | leveled delay == the lane's fly-by skew (+-2 steps), data afterwards |
| 4 read_capture_training | MPR page 0 location 0, serial then staggered, sweep of the capture delay (1/32 tCK) per lane; the centre of the window that passes in both formats is used for the following reads | delay == DQ trail + tCK/4 (+-2 steps), data afterwards |
| 5 read_preamble_training | MR4 A10 inside MPR mode (also with the 2 tCK preamble, MR4 A11, from DDR4-2400): DQS driven low/high before the read, first DQS rising edge after RD measured in clocks | == RL, DQS static after the burst |
| 6 vrefdq_training | entry (MR6 A7), value sweep 0..50 in both ranges with a write/read at every value after Vref_time, final value, exit; MPR page 2 MPR1 | readout == {range, value, gear-down} |
| 7 write_crc | 10 UI frames (own CRC-8 0x07 implementation, x4/x8/x16 trees, BC4, DM and DBI cases), an injected bit flip: ALERT_n pulse (6..10 nCK), MPR page 1 MPR3 bit 7 (MR5 A3) set and cleared by an MRS, the failing lane stores X (no DM) / keeps its data (DM + CRC, WR and MR3 A10:A9 of Table 24), tWR_CRC_DM at its limit | ALERT_n, MPR, data |
| 8 ca_parity | traffic with PL (MR5 A2:A0), an ACT with wrong parity: ALERT_n within PL + 6 ns, width in [tPAR_ALERT_PW], the logged command (MPR page 1 MPR0..MPR2, spec Table 56 layout), status in MPR3 (bit 6, PL), recovery by writing MR5 A4 = 0, persistent mode (A9) with tPAR_ALERT_RSP at its limit | ALERT_n, MPR, traffic |
| 9 odt | RTT_NOM / RTT_PARK / RTT_WR: the model's ODT state (resistance per byte lane, DQ and DQS) at DODTLon / DODTLoff = WL - 2 (before and after), dynamic ODT on a write (ODTLcnw = WL - 2), termination off during read data, ODTH4 at its limit | the model's ODT state output |
| 10 cal | MR4 A8:A6 (the smallest CAL >= tCAL(min), and 8), tMOD_tCAL at its limit, traffic with CS_n early by CAL | data |
| 11 pda | MR3 A4, MRS held back until DQ0 is sampled: only the component whose DQ0 is low executes it, one component gets a different RTT_NOM; the others are addressed by nobody (DQ0 high) | MPR page 2 MPR3 of every component |
| 12 mpsm | MR4 A1, CKE low, CKE toggle with CS_n high (stays), exit with CS_n low at the CKE rising edge (tMPX_S, tMPX_LH), first command at tXMP | data lost (model), traffic |
| 13 temperature | MR4 A3/A2 (TCR extended) at 90 C (`TEMP_C` input of the shell), REF every tREFI/2 over 14 intervals (`-G HOT=1` builds the devices hot instead) | no tREFI(postpone) |
| 14 tdqs | MR1 A11 on x8: TDQS termination on, same resistance as DQS | the model's ODT state |
| 15 sppr | MR4 A5, the guard key of Table 100 (4 MR0 writes), ACT, WR with the target DRAM's DQs low for 4 tCK, PRE, tPGM_Exit, exit, MR0 re-programmed | the target reads X (spare row), the other DRAMs keep their data, an unrelated row is intact, rewriting works |
| 16 gear_down | DDR4-2666 and faster: initialization with the gear-down MRS (static command, 1N CS_n pulse, tSYNC_GEAR, sync pulse), then every command held two clocks on the sync pulse's parity, tCMD_GEAR at its limit | data |
| 17 dll_off | DLL off (MR1 A0 = 0), self refresh, clock to 8 ns, SRX, CL = 10 / CWL = 9 (MR0 / MR2), traffic with RL = AL + CL - 1 | data |
| 18 frequency_change | DDR4-2133 -> DDR4-3200 through self refresh (`build.sh -t 938 -t2 625`): MR6 tCCD_L, the clock changes in self refresh, CL / CWL / WR for the new clock | data, timings re-resolved |

Gate lines (printed by the testbench and by the devices): `DDR4: PASS (...)` (random traffic and feature checks), `DDR4 VIOLATIONS: 0`, and
`DDR4 DEVICE-DETECTED: CRC(error) a PARITY(error) b` which must equal the testbench's `DDR4 BFM EXPECTED-DETECTIONS:`: the CRC / parity errors the
tests inject on purpose are reported by the model (they are the DRAM's job to detect) but are not violations and are counted apart; likewise the
tWLS/tWLH reports inside a write-leveling sweep (`DDR4 WL-SWEEP-EDGES`, they are the sweep crossing a CK edge by design).

### Run matrix (`run_all.sh`)

* `x8` and `x16` at DDR4-1600K / 2400R / 3200AA: random traffic (3000 transactions, power-down every 700, self refresh every 1100) then every directed test
  that the grade allows (gear-down from DDR4-2666, the 2 tCK read preamble from DDR4-2400, CRC + DM at every grade).
* `x4` DDR4-2400R: sixteen x4 components (DM/DBI/TDQS do not exist on x4: those tests skip).
* `x8` DDR4-3200AA initialised at DDR4-2133 (938 ps) with the second operating point DDR4-3200 (625 ps): the frequency-change test.
* `x8` DDR4-2400R with the controller's timing values typed in by hand (`tools/ddr4/hand_DDR4-2400R_x8.svh`, every value cites its table and page of
  JESD79-4C; `build.sh -H`): `tools/ddr4/apply_hand.py` replaces the generated values and prints every difference between the hand-typed and the
  table-derived values (`hand.txt` of the build directory); the run must still be clean.
* Negative runs, one deliberate one-step violation of the rule each (`+NEG=<n>` of an already built model): the random-traffic controller 1 tRCD, 2 tRP,
  3 tRAS, 4 tRRD_L, 5 tCCD_L, 6 tWTR_L, 7 tRFC, 8 tFAW, 9 tWR, 10 tRTP; the feature tests 11 tWR_CRC_DM (CRC timing), 12 tPAR_ALERT_RSP (parity),
  13 ODTH (ODT), 14 tMOD_tCAL (CAL), 15 tCMD_GEAR (gear-down), 16 tXMP (MPSM), 17 tPGM_Exit (PPR). Every feature test exercises its rule at the exact limit
  in every run (it must be clean) and one clock / one step inside under `+NEG`. The rules the DRAM is expected to detect (CRC, parity) are the only exception to
  `DDR4 VIOLATIONS: 0`, see the gate lines.


### Last run of `tools/ddr4/run_all.sh` (the log of one run over a matrix directory: every model was built from this branch, the x8 and x16 ones before the final commits that only touch the controller's negative-run bookkeeping, the x4 CRC status check, per-edge accessors and docs; the x8 DDR4-2400R line was rebuilt at the final commit as a check, see below)

```
x8 DDR4-1600K: DDR4: PASS (1282 reads checked, 2042 writes, 5 refreshes, 19 feature tests, 2028 feature checks); DDR4 VIOLATIONS: 0; detected errors == injected (CRC(error) 3 PARITY(error) 16)
x8 DDR4-2400R: DDR4: PASS (1283 reads checked, 2042 writes, 5 refreshes, 19 feature tests, 2046 feature checks); DDR4 VIOLATIONS: 0; detected errors == injected (CRC(error) 3 PARITY(error) 16)
x8 DDR4-3200AA: DDR4: PASS (1288 reads checked, 2046 writes, 5 refreshes, 19 feature tests, 2027 feature checks); DDR4 VIOLATIONS: 0; detected errors == injected (CRC(error) 2 PARITY(error) 16)
x16 DDR4-1600K: DDR4: PASS (1297 reads checked, 2021 writes, 6 refreshes, 19 feature tests, 1969 feature checks); DDR4 VIOLATIONS: 0; detected errors == injected (CRC(error) 3 PARITY(error) 8)
x16 DDR4-2400R: DDR4: PASS (1298 reads checked, 2021 writes, 5 refreshes, 19 feature tests, 1987 feature checks); DDR4 VIOLATIONS: 0; detected errors == injected (CRC(error) 3 PARITY(error) 8)
x16 DDR4-3200AA: DDR4: PASS (1303 reads checked, 2025 writes, 5 refreshes, 19 feature tests, 1968 feature checks); DDR4 VIOLATIONS: 0; detected errors == injected (CRC(error) 2 PARITY(error) 8)
x4 DDR4-2400R: DDR4: PASS (1271 reads checked, 2029 writes, 5 refreshes, 18 feature tests, 1914 feature checks); DDR4 VIOLATIONS: 0; detected errors == injected (CRC(error) 2 PARITY(error) 32)
x8 DDR4-3200AA 2133->3200: DDR4: PASS (1285 reads checked, 2045 writes, 5 refreshes, 19 feature tests, 2050 feature checks); DDR4 VIOLATIONS: 0; detected errors == injected (CRC(error) 3 PARITY(error) 16)
x8 DDR4-2400R hot devices: DDR4: PASS (104 reads checked, 206 writes, 0 refreshes, 1 feature tests, 41 feature checks); DDR4 VIOLATIONS: 0; detected errors == injected (CRC(error) 0 PARITY(error) 0)
  HAND: 31 timing values replaced, 0 differ from the table-derived ones
x8 DDR4-2400R hand-typed timings: DDR4: PASS (1283 reads checked, 2042 writes, 5 refreshes, 19 feature tests, 2046 feature checks); DDR4 VIOLATIONS: 0; detected errors == injected (CRC(error) 3 PARITY(error) 16)
negative controller NEG=1 tRCD: reported exactly tRCD (device): DDR4 VIOLATION [tb.g_dev[0].x16.dev.core] DDR4 tRCD violated at 5305950 ps (cycle 6370) by WRAS8 to BG1 BA3: ACT to WR + AL: 15 nCK < 16 nCK [JESD79-4C §10 Tables 144-150 (tRCD); §4.22]
negative controller NEG=2 tRP: reported exactly tRP (device): DDR4 VIOLATION [tb.g_dev[0].x16.dev.core] DDR4 tRP violated at 5383419 ps (cycle 6463) by ACT to BG0 BA1: precharge to ACT: 15 nCK < 16 nCK [JESD79-4C §10 Tables 144-150 (tRP); §4.23]
negative controller NEG=3 tRAS: reported exactly tRAS (device): DDR4 VIOLATION [tb.g_dev[0].x16.dev.core] DDR4 tRAS violated at 5836571 ps (cycle 7007) by PRE to BG1 BA1: ACT to PRE: 38 nCK < 39 nCK [JESD79-4C §10 Tables 144-150 (tRAS min); §4.24.3]
negative controller NEG=4 tRRD_L: reported exactly tRRD_L (device): DDR4 VIOLATION [tb.g_dev[0].x16.dev.core] DDR4 tRRD_L violated at 5480880 ps (cycle 6580) by ACT to BG0 BA1: ACT to ACT (same bank group): 7 nCK < 8 nCK [JESD79-4C §13.4 Table 169/170 (tRRD_L); §4.1
negative controller NEG=5 tCCD_L: reported exactly tCCD_L (device): DDR4 VIOLATION [tb.g_dev[0].x16.dev.core] DDR4 tCCD_L violated at 5432566 ps (cycle 6522) by WRS4 to BG0 BA1: WR to WR (same bank group): 5 nCK < 6 nCK [JESD79-4C §13.4 Table 169/170 (tCCD_L), MR6 Ta
negative controller NEG=6 tWTR_L: reported exactly tWTR_L (device): DDR4 VIOLATION [tb.g_dev[0].x16.dev.core] DDR4 tWTR_L violated at 5393415 ps (cycle 6475) by RDAS4 to BG0 BA2: WR to RD: 24 nCK < 25 nCK [JESD79-4C §13.4 Table 169/170 (tWTR_L, note 1); §4.25.6 Tabl
negative controller NEG=7 tRFC: reported exactly tRFC (device): DDR4 VIOLATION [tb.g_dev[0].x16.dev.core] DDR4 tRFC violated at 13440195 ps (cycle 16135) by ACT to BG1 BA3: REF to command: 420 nCK < 421 nCK [JESD79-4C §4.26 Fig 157; §13.4 Table 169/170 (tRFC1/2/
negative controller NEG=8 tFAW: reported exactly tFAW (device): DDR4 VIOLATION [tb.g_dev[0].x16.dev.core] DDR4 tFAW violated at 5322610 ps (cycle 6390) by ACT to BG0 BA0: fifth ACT within tFAW: 35 nCK < 36 nCK [JESD79-4C §13.4 Table 169/170 (tFAW); §4.19 Fig 72]
negative controller NEG=9 tWR: reported exactly tWR (device): DDR4 VIOLATION [tb.g_dev[0].x16.dev.core] DDR4 tWR violated at 5495041 ps (cycle 6597) by PRE to BG1 BA1: write data end to PRE: 17 nCK < 18 nCK [JESD79-4C §13.4 Table 169/170 (tWR, note 1); §4.25.5
negative controller NEG=10 tRTP: reported exactly tRTP (device): DDR4 VIOLATION [tb.g_dev[0].x16.dev.core] DDR4 tRTP violated at 5460888 ps (cycle 6556) by PRE to BG0 BA0: RD to PRE (AL + tRTP): 8 nCK < 9 nCK [JESD79-4C §13.4 Table 169/170 (tRTP); §4.24.3]
negative feature NEG=11 tWR_CRC_DM: reported exactly tWR_CRC_DM (device): DDR4 VIOLATION [tb.g_dev[0].x16.dev.core] DDR4 tWR_CRC_DM violated at 18760566 ps (cycle 22522) by PRE to BG0 BA1: write data end to PRE 22 nCK < tWR_CRC_DM 23 nCK [JESD79-4C §13.4 Table 169/170]
negative feature NEG=12 tPAR_ALERT_RSP: reported exactly tPAR_ALERT_RSP (device): DDR4 VIOLATION [tb.g_dev[0].x16.dev.core] DDR4 tPAR_ALERT_RSP violated at 12690495 ps (cycle 15235): command 54145 ps after ALERT_n went low (> tPAR_ALERT_RSP 53312 ps): the controller must send DES [
negative feature NEG=13 ODTH: reported exactly ODTH (device): DDR4 VIOLATION [tb.g_dev[0].x16.dev.core] DDR4 ODTH violated at 11359361 ps (cycle 13637): ODT high for 3 nCK < ODTH 4 nCK [JESD79-4C §5.2.2 Table 109 (ODT high for at least ODTH4/ODTH8)]
negative feature NEG=14 tMOD_tCAL: reported exactly tMOD_tCAL (device): DDR4 VIOLATION [tb.g_dev[0].x16.dev.core] DDR4 tMOD_tCAL violated at 11202757 ps (cycle 13449) by ACT to BG0 BA1: ACT 28 nCK after an MRS < tMOD_CAL = tMOD + tCAL = 29 nCK [JESD79-4C §13.4 Table 169/
negative feature NEG=16 tXMP: reported exactly tXMP (device): DDR4 VIOLATION [tb.g_dev[0].x16.dev.core] DDR4 tXMP violated at 11702557 ps (cycle 14049) by ACT to BG0 BA3: ACT 359439 ps after the MPSM exit CKE edge < tXMP 360000 ps (only DES, then NOPs while CS_n
negative feature NEG=17 tPGM_Exit: reported exactly tPGM_Exit (device): DDR4 VIOLATION [tb.g_dev[0].x16.dev.core] DDR4 tPGM_Exit violated at 11897479 ps (cycle 14283) by MRS: PPR exit MRS 19992 ps after PRE < tPGM_Exit 20000 ps [JESD79-4C §4.32.5 Table 102 (15 ns); §4.3
negative feature NEG=15 tCMD_GEAR: reported exactly tCMD_GEAR (device): DDR4 VIOLATION [tb.g_dev[0].x16.dev.core] DDR4 tCMD_GEAR violated at 9596680 ps (cycle 15355) by MRS: MRS 22 nCK after the sync pulse < tCMD_GEAR 24 nCK [JESD79-4C §13.4 Table 169/170]
```

### Findings

Model / spec findings of the feature runs (each in a test of the directory above; item 1 also has a unit test):

1. **MPR page 0 survived RESET_n** (model bug, fixed in `features/mpr.rs`, unit test in `tests/f_mpr.rs`): test 2 writes MPR1 = 0xA5, the next test re-initializes the
   device and still read 0xA5 (staggered read training failed). JESD79-4C 4.10.5: "after power up, the content of MPR page 0 should have the default value"; RESET_n
   restarts the device like a power-up (3.3.2). `Mpr::on_reset` now restores the defaults.
2. **MR(WR) in the mandated initialization order** (model false positive, FIXED): enabling CRC (MR2) and DM (MR5) in the order of 3.3.1 reported `MR(WR)` against
   tWR_CRC_DM because MR0 is written last. The model now holds MR0 WR only to WRmin of tWR (Table 13 note 2); the CRC + DM test initializes the device with CRC, DM and
   the Table 24 MR3 latency in the standard order.
3. **MR(combination) for RTT_WR in the initialization order** (model false positive, FIXED): MR2 (RTT_WR) is written before MR1 (DLL enable). The combination is now
   judged on a write command with RTT_WR selected and the DLL off (5.3.1), not at the MRS.
4. **tWR_CRC_DM above the largest WR code** (FIXED): at DDR4-2933/3200 tWR_CRC_DM = 30 nCK > 26 (largest WR code). tWR_CRC_DM is now checked as a time (data end to PRE, and
   to the internal precharge of WRA), not as an MR0 code, so CRC + DM runs at every grade. Reasoning and citations: docs/ref/ddr4/README.md (Resolved).
5. **tWLS / tWLH, CRC(error), PARITY(error)** are reports of events the tests provoke on purpose (the DQS sweep crosses a CK edge; injected CRC and parity errors).
   They are counted apart (`DDR4 WL-SWEEP-EDGES`, `DDR4 DEVICE-DETECTED`) and the gate compares the detected errors with the number injected.
6. tPDA_S / tPDA_H are exact: 0.25 tCK = 208.25 ps at 833 ps, so a DQ0 level changed at tCK/4 trips them by a quarter of a picosecond (the model compares exactly); the PDA
   test holds DQ0 from a clock before the first strobe edge to half a clock after the last.
7. **NOP is not a command for any spacing rule** (model change, tests `crates/ddr4/tests/f_nop.rs` + CHK case `NOP(use)`): LiteDRAM idles with NOP (CS_n low, RAS/CAS/WE high) after REF and everywhere else, and the
   model counted that as a command inside tRFC (837 `tRFC` reports per run). JESD79-4C Table 35 defines NOP as an encoding and note 10 says it "should be used" in Gear Down and Max Power Saving exit;
   Fig 157 draws DES in tRFC, but nothing forbids NOP there, so it no longer counts for tRFC, tMOD, tXS/tXP, init completion, tCMD_GEAR, tPGMPST or tMOD_tCAL. Its use outside Gear Down /
   MPSM exit / SRX-with-NOP (Table 36 note 12) is reported as the separate rule `NOP(use)` (still counted in `DDR4 VIOLATIONS`). A NOP with an undefined BG/BA/A level stays `X(command/address)`:
   the NOP row of Table 35 has `V` in those cells and note 4 defines V as a defined level.

### Gaps

* 3DS (C2:C0): the device model samples the chip ID and ignores it (a monolithic die), so no 2H shell build is run (`gen_shell.py --3ds` emits the pins only).
* Not exercised end to end: hPPR (tPGM of 1000 / 2000 ms; the sPPR path is), connectivity test (TEN), MPR page 3 content, read DBI with the figure reading of the CL (`DBI_ADDS_TDBI`),
  CAL together with CA parity, fine granularity refresh modes, MR4 A9 self-refresh abort, the 2 tCK write preamble, x16 PDA through DQU, write leveling with ODT.
* Gear-down needs DDR4-2666 or faster (DDR4-1600K / 2400R runs skip it); the DLL-off test skips in the
  frequency-change build (that test leaves the clock at its new period; the two clock tests run last).
* The random-traffic controller still runs with every option off; the options run in the directed tests (their own scoreboard), not in the 3000-transaction traffic.
* Timing values of the directed tests are generous (tMOD + 16 and the like) except at the one limit each negative test shortens by one step.

### Performance (x16 DDR4-2400R, 3000 transactions with power-down / self-refresh excursions, 20 us init waits, three runs each, user CPU seconds)

| model | user s |
|---|---|
| the first version (no feature modules, no board model, no directed tests) | 11.8 |
| feature set installed + board model + idle BFM, string lookups (commit 9e81e5f) | 18.9 |
| + `Timings::hot` (rows resolved once) | 18.7 |
| + hash index for `Timings::param`, direct mode-register accessors, no allocation in the ODT edge hook (HEAD) | 18.3 |

The device model (`ddr4` + `ddr4-carc`) is 9.4% of the profile before and 8.2% after, `Timings::param` 0.51% -> 0.29%: the run is dominated by the
generated simulator kernel, and the +55% against the first version comes from the feature modules running on every clock edge of 4 components and from the
testbench (fly-by delay lines, the BFM's idle processes), not from the name lookups, which were about 1% of the run.
