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

* NV-LPDDR4, SCA protocol, Volume Select, matrix termination (the electrical effect of ODT: the model stores the ODT Configure matrix and Rtt values, nothing
  is terminated), warm-up cycles, differential RE_c / DQS_c, Write DQ Training Rx side (76h ... 11h, tWTRN) and the per-pin VrefQ / WDCA features
  (FA 40h .. 42h, 24h; they round-trip as plain features), LUN-level commands D4h / D5h, Read Unique ID, EZ NAND.
* Implemented from ONFI 5.2 in this lane: ZQ Calibration (F9h / D9h + LUN address cycle, tZQCL 1 us / tZQCS 0.4 us, ONFI-V14), ODT Configure (E2h, 6.25: matrix and Rtt
  settings stored and retained across every reset, ONFI-O1 .. O3), the power-on defaults and reset retention of the channel ODT (FA 22h = 06h) and internal VrefQ
  (FA 23h = 46h) features, the training commands Read DQ Training (62h, pattern of Figure 6-51), Write DQ Training Tx (63h / 64h, FA 20h B2 read only) and DCC
  training by command (18h), and the DQ window rule ONFI-D10 for the NV-DDR3 modes 13..22 (below).
* tCEA, tCOH, tRHOH, tIR (SDR output hold / access from CE_n): not checked. tCLR / tAR / tCR / tCR2 are checked.
* tCLS / tCH / tCS of the CE_n-don't-care data-in cases beyond the tCS3 rule.
* NV-DDR2/3 and NV-DDR: see "SV reference host and end-to-end runs" below.
* NV-DDR decisions: tCAD is measured rising edge to rising edge from the previous non-idle cycle (Figure 4-31 note 1); tQH uses tHP >= 0.43 tCK; tAC is not
  checked (DQ is judged against DQS by tDQSQ / tQH); CLK-stopped data input (tDPZ) is not supported; tCKWR is judged in whole clocks.

## NV-DDR latency rules: how each limit is landed ps-exact, and the ones that cannot be

A latency is measured to a CLK rising edge, the target of a ps-exact test is `limit - 1 / limit / limit + 1` ps. `Host::nv_exact` re-plans the
cycles before the target edge (each within 250 .. 300 ps of the period, well inside tJIT(per) = 0.5 .. 0.7 ns of Table 4-74) so that an edge lands
exactly on the target.

* tWB, tADL, tWHR, tRHW, tCAD (anchored on a clock edge): the host period is chosen as limit / k inside the mode's window (`period_for`; at most
  250 ps outside the window edge, since each cycle is tCK(abs) = tCK(avg) + tJIT(per)).
* tCCS (500 ns, defined here): same, from the E0h confirm edge.
* tWW (WP_n change), tITC (last DQS edge of the Set Features burst), tRR (R/B_n rising): the event is asynchronous, the clock period is searched in the
  mode's window until limit - 1 ps violates exactly the rule and limit / limit + 1 ps are clean (`nvddr_async_anchored_latencies_ps_exact`, all
  six modes). For tRR the host does not wait for R/B_n: it starts the data output tRR after the instant the device will become ready (tRR and tWRCK are
  both 20 ns, so W/R_n falls at, or 1 ps before, the R/B_n rise); a host that waits first can never make tRR the binding gap.
* tCS3 (CE_n low to data input, CE_n high > 1 us before): the host places the CE_n fall tCS3 (+ knob) before the first data CLK edge.

Not landable (a cited argument, not a missing test). Table 4-74 gives tCADf 25 ns and tCADs 45 ns, measured CLK rising edge to rising edge (Figure
4-31 note 1); k consecutive cycles span at most k * (tCK(m-1) + tJIT) and at least k * (tCK(m) - tJIT), with the window tCK(m) .. tCK(m-1) of the mode
(50, 30, 20, 15, 12, 10 ns) and tJIT(per) 0.7 / 0.7 / 0.7 / 0.6 / 0.6 / 0.5 ns:

| limit | modes | why no whole number of cycles equals the limit |
|---|---|---|
| tCADf 25 ns | 0, 1 | one cycle is at least 49.3 / 29.3 ns |
| tCADf 25 ns | 3 | one cycle spans 14.4 .. 20.6 ns, two span 28.8 ns and more |
| tCADf 25 ns | 5 | two cycles span at most 2 * (12 + 0.5) = 25 ns, open at 25 ns (the average must stay below tCK of mode 4) |
| tCADs 45 ns | 0 | one cycle is at least 49.3 ns |

tCADf mode 2 (one cycle of 20 .. 30 ns, so 25 ns) and mode 4 (two cycles), tCADs mode 1, 2, 3, 5 land by window; tCADs mode 4 needs three cycles of exactly
15 ns, one picosecond outside the window, reached by the 300 ps cycle stretch (the tests run it). tRHW (100 ns) in mode 0: the next cycle after a data output also waits tCKWR, counted in whole clocks (n = ceil((tDQSCK(max) 25 ns + tCK) / tCK) = 2 for every
clock of 50 ns and more, so at least 100 ns), hence any gap below tRHW is also below tCKWR, as this checker compares tCKWR as n x the host period in time (the spec states it as a clock count): the two cannot be separated and tRHW is never the
only violated rule in that mode. tCKWR itself is a
whole-clock rule (the clock-count test `nvddr_tckwr_clock_count`).

## NV-DDR3 modes 20..22: the maximum side of the absolute pulse widths

ONFI 5.2 Table 4-77 prints tDQSH (abs) and tDQSL (abs) as 0.455 .. 0.545 tDSC(avg), and Table 4-79 tRP (abs) and tREH (abs) with training as
0.455 .. 0.545 tRC(avg), for modes 20, 21 and 22 only (modes up to 19 give a minimum only). `checker_ddr.rs` judges both sides of every pulse between
two data edges (the read preamble, the first low pulse of a RE_n burst, is not tRP). The legal maximum is the largest whole ps not above the limit
(0.545 * 714 ps = 389.13 ps: 389 ps is legal, 390 ps violates); `ddr3_pulse_maximum_ps_exact` moves the pulse to max - 1 / max / max + 1 ps
with `Host::nv_clk_max`, the other pulse at its minimum and the period grown to fit (tDSC has no maximum). Because the two absolute limits add up to
exactly 1.0 of the average period, the minimum-side tests of these modes use the absolute minimum period (tDSC(avg) + tJITper min), or the other pulse
would exceed its maximum and report a second rule.

## SV reference host and end-to-end runs

`rtl/onfi_ref/onfi_host_ref.sv` (independent of the Rust host; its timing constants are typed in from the spec tables) runs under Carcilator against the
Rust target and checker (`crates/onfi-carc`), driven by `tools/onfi/run_all.sh` (one build per configuration, the runs of a configuration differ by plusargs).

| interface | configurations | PASS configurations | fault runs (`ONLY:<rule>`) |
|---|---|---|---|
| SDR | `sdr_m0..5` | 6 | S1..S12, C1..C13, V1..V7 |
| NV-DDR (`-G IFACE=1`: CLK on WE_n, W/R_n on RE_n) | `nv_m0..5`, `nv_m2p` (host period 24000 ps) | 7 | N1..N12, V10..V13 |
| NV-DDR2 (`IFACE=2`) | `ddr2_m0..10` | 11 | D1..D9, V8, V9 |
| NV-DDR3 (`IFACE=3`, VccQ 1.2 V power-up) | `ddr3_m0`, `ddr3_m1..10`, `ddr3_m11`, `ddr3_m12`, `ddr3_m13..22` | 23 | D6, V9 |

Every PASS configuration runs 20 seeds (`SEEDS="1 .. 20"` adds `+ONFI_SEED`). A fault run must report exactly its own rule (`ONLY:`: a `VIOLATION` line for
that rule and no other rule id; a timeout or the watchdog never counts).

Final pass (2026-12-05, tree `f3e4cac7`): one `tools/onfi/run_all.sh` with `SEEDS="1 .. 20"` split into 8 shards (`SHARD_K` 0..7 of `SHARD_N` 8, each with its own
`OUT_ROOT` and `ONFI_TARGET_PFX`, fresh builds): 47 configurations built, 1011 runs executed (shards 109 + 129 + 148 + 129 + 129 + 129 + 129 + 109), 1011 `ok`, 0 FAIL, 0 BUILD FAILED, no duplicate result line. 940 PASS runs (47 configurations x exactly 20 seeds) and 71 `ONLY:<rule>` fault
runs (57 distinct rules). The 8 shard logs are the evidence; none ran zero tests (every shard executed 109 .. 129 runs).

NV-DDR driver (`IFACE=1`): a free-running clock on WE_n from the interface change (period of the mode: 50 / 30 / 20 / 15 / 12 / 10 ns, 50 % duty, both edges
on the 500 ps wake grid); every command / address / data cycle sits on a rising edge (CLE / ALE tCALS before it, DQ tCAS before, holds tCALH / tCAH after,
CE_n tCS before the first cycle of a selection and tCH after the last edge). A latency is met to the first rising edge at or after it (tCAD from the
previous non-idle edge, tWB, tADL, tWW, tITC, tRHW, tWHR, tCCS, tRR). A data input burst puts its DQS preamble tWPRE = 1.5 tCK before the first DQS rising
edge, which follows the CLK edge that starts the burst by 1.125 tCK (tDQSS 0.75 .. 1.25 tCK), and returns DQS high tWPST after the last falling edge. A data
output burst lowers W/R_n tWRCK before the first data-output edge, clear of every CLK edge (tCALS / tCALH), samples DQ in the middle of the valid window of
every DQS edge, and raises W/R_n so that it is sampled high tCKWR clocks after the last data-output cycle.

Stimulus deviations. The target and checker foreign modules run only on input changes and wake edges, so an output due at a limit appears on the next wake
edge and an arrival check can see it up to one wake period late; host edges therefore sit on the 500 ps wake grid, and:

* ONFI-N10 (tWRCK) is injected 500 ps short, not 1 ps (a W/R_n edge off the grid moves the target's DQS drive off its tDQSD limit: ONFI-V8 as well).
* ONFI-N6 (tCAD) is injected with the clock period of mode 2 set to 24000 ps (`nv_m2p`, `-G NV_PER=24000`, passed to the target and the checker as the host
  period): consecutive command cycles are one clock apart, 1 ns below tCADf (25 ns). A period of 24999 ps (1 ps short) puts clock edges off the grid and the
  target's DQS edges then arrive after tDQSCK(max) (ONFI-V10 / V12); tWPRE / tWPST of an odd period are 1.5 tCK rounded up.
* ONFI-N11 (tCKWR) runs in modes 3..5 only: in modes 0..2 the early W/R_n also precedes the last CLK falling edge, the target then loses that DQS edge and the
  checker reports ONFI-V10 as well (the documented shadow of `nvddr_tckwr_clock_count`, kept as it is: the target reacts to the physical W/R_n edge).
* ONFI-N1..N3 inject one clock cycle of their own geometry inside a selection and then two cycles that give the time back, so that the grid is the original one
  afterwards (a shifted grid made the target's DQS edges late, ONFI-V10).
* ONFI-N12 raises ALE after the first data-output edge of a burst of two or more cycles: that edge samples CLE = 1, ALE = 0, W/R_n = 0 (reserved).
* ONFI-D1 injects one DQS cycle (the first of a burst) of tDSC(avg) + tJITper(DQS) min - 1 ps, both half periods above the tDQSH / tDQSL (abs) minimum.
* After a data output burst the host re-drives DQS only 10 ns past tDQSHZ(max): a late-releasing target (ONFI-V13 fault) would otherwise fight the host, and
  the monitor would take the host's DQS edge for a target edge (ONFI-V11).
* `crates/onfi-carc` hands `HOST_PERIOD_PS` to the target as well as to the checker (integration wiring: the target's NV-DDR tQH window follows the host clock).

NV-DDR3 modes 1..10 and 13..22: configurations `ddr3_m<n>` (`-G IFACE=3 -G MODE=<n>`, `-G WAKE_HALF=250` from mode 6 on, where the half period is below
1 ns). Modes 13..22 have no tDS / tDH in Table 4-77 (only the training windows, which the checker does not judge), so the host changes DQ in the middle of each
data eye (a quarter period before the DQS edge). In modes 18..22 the DQ valid window of a data output item (half a tRC period minus tDQSQ 0.25 ns: 204 ps in
mode 18, 27 ps in mode 22) is shorter than the 250 ps wake period, so the target's "valid" and "unknown again" updates would land in one evaluation and the
valid data would never appear on the bus: the testbench runs its wake clock at a 10 ps half period during a data output burst only (`-G WAKE_FAST=10`, the
`burst` output of the host). Modes 20..22 run with 50 % duty on DQS and RE_n, inside the maximum side of tDQSH / tDQSL / tRP / tREH (0.455 .. 0.545), so their
PASS runs exercise those checks. There are no fault runs in modes 20..22: the ONFI-D2 / D3 injection (a pulse of 0.45 tDSC - 1 ps) would also break the maximum
side of the other pulse there (the Rust tests inject those pulses ps-exact: `ddr3_pulse_maximum_ps_exact`).

Driven end to end by the SV host (`zq_odt_features`, `training`: ZQ calibration, ODT Configure, channel ODT / VrefQ features, Read DQ / Write Tx training, DCC command; fault runs for ONFI-V14, O1, O2, O3). Not driven end to end (no SV stimulus; see "Gaps" for what the model does not cover): CLK-stopped NV-DDR data input (tDPZ), the per-pin VrefQ features.
