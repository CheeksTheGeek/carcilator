<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# ddr4

The JESD79-4C DDR4 SDRAM device model at the pins (`docs/design/ddr4.md`, decisions DD1-DD8): a pure Rust crate, no
simulator and no dependencies. One `Device` is one component (x4/x8/x16, 2/4/8/16 Gb, DDR4-1600..3200 with bin letter).
It is driven by an event-driven pin interface, decodes every command of the truth tables, keeps the bank and rank state,
the mode registers, the data path and a sparse memory, and checks every core timing rule, reporting each violation with
its JESD79-4C citation.

This crate is the foundation for `ddr4-carc` (foreign module + SV shell), the feature modules (CRC, CA parity, MPR
formats, write leveling, VrefDQ, PDA, CAL, gear-down, MPSM, CT, PPR, ODT, DLL-off, frequency change), the reference
controller and the LiteDRAM run.

Sources: `docs/ref/ddr4/*.toml` (machine-readable extraction of JESD79-4C) compiled into `src/generated.rs` by
`tools/ddr4/gen_tables.py`; the specification itself is never in the repository.

## Using it

```rust
use ddr4::{Config, Density, Device, PinsIn, Width};
let cfg = Config::new(Width::X8, Density::Gb8, "DDR4-2400R", 833)?;   // bin as printed in §10, tCK(avg) in ps
let mut dev = Device::new(cfg);
let mut pins = PinsIn::default();          // power-on: RESET_n low, CKE low
// ... on every input change at time t (ps):
let out = dev.eval(t, &pins);              // DQ/DQS/DBI_n/ALERT_n values + output enables
for v in dev.take_violations() { eprintln!("{v}"); }
```

`tests/common/mod.rs` is a complete minimal controller at the pins (reset, initialization, every command, write
DQS/DQ waveforms with preamble/postamble, read capture at the device's DQS edges); use it as the reference for driving
the model.

## Public API

| Item | What |
|---|---|
| `Config { width, density, bin, tck_ps, options }` | `Config::new(width, density, "DDR4-3200AA", tck_ps)`; `with_options`; `bin_tck_ps(bin)`; `geometry()` (bank groups, rows, columns per §2.8 Tables 4-7); `ac_column()`. Errors: unknown bin, clock faster than 3200, clock not an operating point of the bin. |
| `Options` | `check: CheckMode` (`Report` default, `Strict` = record the first violation in `Device::fatal()` for `+DDR4_STRICT`, `Panic` for Rust tests); `uninit: Uninit` (`X` default, `Zero`, `Pattern(u16)`); `trfc_option` (16 Gb tRFC default/optional-1/optional-2, note 51); `hot` (85-95 C: tREFI halved); `optional_bin_values` (parenthesised tAA/tRCD/tRP/tRC and optional CLs, §10.1 notes 5/13); `read_dbi_cl: ReadDbiCl` (`ProgrammedDbiCl` default / `DeviceAddsTdbi`, see Resolved ambiguities 2); the initialization waits `reset_power_up_ps` (200 us), `reset_pulse_ps` (tPW_RESET 1 us), `reset_to_cke_ps` (500 us), `cke_low_before_reset_ps` (10 ns). `Options::fast_init(reset, cke)` shortens the waits for simulation (the checks then use the shortened values). |
| `Timings` | `Timings::resolve(&cfg)`: every `timing.toml` row of the AC column, variant-selected (page size by width, density, tRFC option, temperature). `t(name) -> Time { nck, ps }` (§13.5 integer rounding; `param(name)` is a hash lookup), `hot: Hot` (the rows the device core reads per edge / command / pin change, resolved once at `resolve`: no name lookup on the hot path), `frac(name) -> (min, max)` in millionths of tCK for tCK/UI-relative rows, `param(name)` for the raw `Value`s (`Time`, `Frac`, `Formula`, `Exclusive`, `Missing(NoLimit/Na/Blank/SeeNote)`), `core` (speed-bin tAA/tRCD/tRP/tRAS/tRAS(max)/tRC), `trfc(mode)`, `trefi(mode)`, `eval(formula, &Latency)` / `t_lat(name, &Latency)` for MR-dependent rows (tDAL, tWRPDEN, tWRAPDEN, tRDPDEN, tWR_MPR, tCKESR_PAR, PL, ...). `timing::nck_13_5(ps, tck)` is the rounding rule. |
| `Latency` | `cl, cwl, al, pl, tdbi, wr, rtp, rpre, wpre`; `rl() = AL + CL + PL + tDBI`, `wl() = AL + CWL + PL`. `Device::latency()`. |
| `speedbin` | `cl_row(cfg, cl)`, `cl_dbi_row(cfg, cl)`, `cl_legal(cfg, cl, read_dbi)`, `legal_cls(cfg)`, `legal_cls_dbi(cfg)`, `legal_cwls(cfg, wpre2)`, `tdbi(cfg, cl)`, `in_band`. |
| `Device` | `new(cfg)`, `eval(t_ps, &PinsIn) -> PinsOut`, `outputs()`, `violations()`, `take_violations()`, `fatal()`, `bank_state(bg, ba) -> BankState`, `rank_state() -> RankState`, `mode_registers()`, `latency()`, `timings()`, `config()`, `memory()` / `memory_mut()` (backdoor), `refresh_debt_ps()`, `cycle()`, `add_feature(Box<dyn Feature>)`. `Device: Clone` (snapshots, e.g. one post-initialization state per test). |
| `PinsIn` / `PinsOut` / `Bits` | Four-state pin groups (`Bits { val, unk }`, unk = X or Z). `PinsIn`: `ck_t, ck_c, cke, cs_n, act_n, a` (A17..A0; bits 16/15/14 are RAS_n/CAS_n/WE_n), `bg, ba, c, par, odt, reset_n, ten, dq, dqs_t, dqs_c` (bit 0 = DQS/DQSL, bit 1 = DQSU), `dm_n` (DM_n/DBI_n per byte lane). `PinsOut`: `dq` + per-bit `dq_oe`, `dqs_t/dqs_c` + per-pair `dqs_oe`, `dm_n` (DBI_n) + `dm_oe`, `alert_n` + `alert_oe`, `tdqs_oe`. |
| `command` | `CaFrame` (the pins registered at one CK rising crossing), `decode(&frame, DecodeCtx { cke_prev, otf, in_self_refresh }) -> Command` (Table 35 + Table 36; `Command::abbr()` gives the table abbreviation incl. RDS4/WRAS8/...), `undefined_pins`. |
| `ModeRegisters` | `op[7]` (bit n = An, A17 = bit 17), `written[7]`; typed accessors for every field the core uses (`burst_mode, interleave, cl, wr_rtp, dll_reset, dll_enable, al, al_nck, write_leveling, tdqs, cwl, write_crc, mpr, mpr_page, geardown, pda, fgr, max_power_down, tcr, cal, sr_abort, read_preamble, write_preamble, pl, dm, write_dbi, read_dbi, tccd_l, vref_*`), `decode(mr)` (every field with code and printed meaning), `reserved_fields(mr)`. `mr::field/encode_field/field_value/meaning` work on the generated Table 13-34 rows. |
| `burst` | `read_order(start, interleave, bc4)`, `write_order(start, bc4)` (Table 37). |
| `Memory` / `Addr` | Sparse rows; `read`, `write(addr, bits, mask)`, `backdoor_write`, `backdoor_read`, `rows()` (dump), `poison_row`, `clear`. |
| `rules` | `Rule` (85 core + 54 feature-owned, each with `name()`, `src()`, `owner()`), `Violation { rule, t_ps, cycle, command, bank, detail, src }` (Display: `DDR4 tRCD violated at <t> ps (cycle n) by RDS8 to BG1 BA2: ... [JESD79-4C §...]`), `classify_param(name)` (every `timing.toml` parameter -> rule / latency / device output / clock statistic / refresh interval). |
| `feature` | `Feature` trait, `Ctx`, `FrameAction`, `CommandAction`, `WriteAction` (see Extension points). |
| `datapath` | `ReadBurst`, `WriteBurst`, `Beat` (the burst descriptors features can rewrite). |
| `spec`, `generated` | The raw generated rows (`TIMING_ROWS` 1141, `SPEED_BINS` 24, `CWL_BANDS`, `COMMAND_ROWS` 27, `CKE_ROWS` 11, `MODE_REGISTER_ROWS` 7, `SOURCE_HASHES`). |

## The `eval` contract (for `ddr4-carc`)

* **Call it on every input change**, with the simulation time in ps (monotonic, never decreasing; a decrease panics).
  Repeated calls with the same time and pins are idempotent. CK_t and CK_c may arrive in separate calls: a crossing is
  registered when the differential state changes (CK_t != CK_c, both known); a call where both legs are equal or unknown
  keeps the previous state.
* **Sampling.** Command/address/control (CKE, CS_n, ACT_n, A17..A0 incl. RAS_n/CAS_n/WE_n, BG, BA, C, PAR, ODT) are
  registered at the CK rising crossing with the values passed in that call. A pin that changes at the same time as the
  crossing (same `t_ps`, whether in the same call or a later one) is a tIS or tIH violation; the value passed in the
  crossing call is the one registered. tIS/tIH are checked on the pins the command uses (CKE and CS_n always; ACT_n, A,
  BG, BA when CS_n is low), tIPW on CKE, CS_n and on any pin pulse that straddles a sampling edge.
* **No timers.** The model runs only inside `eval`; durations (tRFC, tREFI debt, tRAS(max), tPD(max), the 200/500 us
  initialization waits) are checked lazily at the next CK edge. Clock-stopped periods (self refresh) are measured in time.
* **RESET_n** is asynchronous: low resets the device at once (outputs off, banks closed, MRs cleared). The first RESET_n
  (power-up) keeps the array (so backdoor preloads survive); later resets destroy it (cells read X; §8.6.1 Table 127
  note 3). CK edges are still counted while in reset (clock stability before CKE high).
* **Write strobe.** DQS is undriven when either leg is unknown (Z/X) or both legs are equal. Write data DQ/DM_n/DBI_n are
  sampled at each DQS crossing; rising edges are classified to the nearest even beat (within +-tCK/2 of the CK edge at
  WL + i/2), falling edges to the odd beats. The DQS/DQ inputs are ignored while the device drives them (DD3).
* **Outputs change only at CK crossings** (DD2, tDQSCK = tDQSQ = 0 nominal; the SV shell may add `#tDQSCK`). Read burst
  with 1 tCK preamble: at the CK rising edge RL-1 DQS goes differential high, at RL-0.5 low, at RL high with beat 0 on DQ,
  then one beat per CK edge; after the last beat DQS stays low half a clock (postamble) and is released at the next
  rising edge (tHZ at RL+4 for BL8, RL+2 for BC4). 2 tCK preamble: differential high from RL-2, low at RL-0.5 (Figure 79
  "toggle" shape; tLZ(DQS) at RL-1 / RL-2 per §4.24.1.3). Back-to-back bursts merge (data beats win over another
  burst's preamble/postamble). DBI_n is driven only with read DBI enabled; DQ is enabled only during data beats.

## Checks (DD5)

85 core rules, all with a negative and a positive CHK test (`tests/chk.rs`):

* Bank/command: tRCD, tRP, tRAS, tRAS(max), tRC, tRRD_S, tRRD_L, tFAW, tCCD_S, tCCD_L, tCCD(2tCK preamble), tWTR_S,
  tWTR_L, tRTW (Table 85), tRTP, tWR, tDAL, tMRD, tMOD.
* Refresh: tRFC (per FGR mode), tREFI(postpone) (debt > 9 x tREFI), tREFI(burst) (> 16 REF-equivalents in 2 x tREFI),
  FGR(rate change) (§4.9.3), SRX(extra REF).
* Self refresh / power-down: tXS, tXS_FAST (ZQ and the fast MRS subset), tXS_ABORT (MR4 A9), tXSDLL, tCKESR, tCKSRE,
  tCKSRX, tCKE, tPD, tPD(max), tXP, tCPDED, tACTPDEN, tPRPDEN, tREFPDEN, tMRSPDEN, tRDPDEN, tWRPDEN, tWRAPDEN,
  tWRPBC4DEN, tWRAPBC4DEN.
* ZQ / DLL: tZQinit, tZQoper, tZQCS, tDLLK.
* Initialization (§3.3): INIT(no reset), INIT(RESET_n pulse), INIT(CKE low before RESET_n), INIT(RESET_n to CKE),
  INIT(clock stable), tXPR, INIT(MRS order), INIT(incomplete), INIT(CKE).
* Protocol: STATE (command illegal in the bank/rank state), CMD(illegal), CMD(RFU), X(command/address), X(clock),
  X(write data), MR(reserved), MR(CL), MR(CWL), MR(WR), MR(tCCD_L), MR(combination).
* Clock and pins: tCK(abs), tCH(abs), tCL(abs), tIS, tIH, tIPW.
* Write strobe/data: tDQSS (tDQSS2 with a 2 tCK preamble), tDSS, tDSH, tDQSH, tDQSL, tWPRE (tWPRE2), tWPST,
  WR(strobe) (missing/extra DQS edges), DQ(setup/hold) (DQ/DM changing at its DQS edge).
* DQ data eye (opt-in, `Device::set_eye`, `src/eye.rs`; JESD79-4C §13.6 Table 171, Figure 229): **TdIVW** (a DQ / DM_n transition inside the
  Rx mask `TdIVW` around `DQS edge + tDQS2DQ(bit)` stores X in that bit of that beat) and **TdIPW** (a pulse of a bit narrower than 0.58 UI).
  `tDQS2DQ` / `tDQ2DQ` limit the per-bit offsets of `EyeCfg` (`set_eye` returns an error beyond them; `tDQ2DQ` is "tbd" in the standard up
  to DDR4-2400 and unchecked there), `tDQSQ` / `tQH` limit the read skews. VrefDQ is not simulated electrically: **defined here** (module doc
  of `eye.rs`) a DQ transition is a constant-slew ramp (default: the Table 171 minimum slew of the grade), the mask band is `Vref +- VdIVW/2`
  at the *effective VrefDQ of MR6* (trained through §4.13) and the board's `Vcent_DQ` is a parameter, so a VrefDQ error moves rising and
  falling edges in opposite directions and shrinks the passing window of the DQ delay. Without `set_eye` the model is unchanged.

Spacing rules count CK rising edges against the §13.5-rounded nCK; tCK-fraction rules compare in exact integer
arithmetic (`ps * 10^6` vs `micro * tCK`), so "at the limit passes, one ps less fails" is well defined.

**Shadowed rules.** tDSS and tDSH cannot fail alone: tDSS 0.18 > 1 - (tDQSS 0.27 + tDQSH 0.54), so any DQS falling edge
that violates them also violates tDQSS (or tDQSH); their negative tests expect {tDSS, tDQSS} / {tDSH, tDQSS}. tRC
binds alone only where nRC > nRAS + nRP after rounding (DDR4-1866M @ 1544 ps, DDR4-2666V @ 1185 ps, DDR4-3200W @ 780 ps
over all bins and clocks); its CHK runs DDR4-3200W at 780 ps. Elsewhere tRC is implied by tRAS + tRP and is still checked.
tDQSS2 (the 2 tCK write preamble, +-0.5 tCK) can never fire alone: it equals the +-tCK/2 window in which a DQS edge is
assigned to a beat, so a waveform beyond it has a missing / extra edge (`WR(strobe)`) instead, and one at the limit already
violates tDSS / tDSH (0.18 tCK); it has no CHK case (mutation report E3). The tDSS / tDSH limits themselves are pinned by
the {tDQSS} result exactly at the limit and {tDQSS, tDSS|tDSH} one ps beyond (`chk_boundary.rs`).

**Data consequences** (DD4/DD5): a RD whose own checks fail (state, tRCD, tWTR, tDLLK, tXSDLL, quiet windows, X address),
or of a row opened by a violating ACT, returns X on every beat; a WR in the same situation stores X; a write burst with a
strobe violation (tDQSS, tDQSH/L, tDSS/H, tWPRE, tWPST, missing/extra edges) stores X for the whole burst (§4.25.7); a beat
with DQ/DM X or changing at its edge stores X; a PRE violating tRAS makes the row X, violating tWR makes the last write
burst X, violating tRTP turns the pending read beats X; an X column on a WR makes the open row X.

Feature-owned rules (registered with name, source and resolved limits; checked by the feature modules): tPAR_UNKNOWN,
tPAR_ALERT_ON/PW/RSP, tCKESR_PAR, tCKSRE_PAR, tCRC_ALERT(_PW), tWR_CRC_DM, tWTR_S/L_CRC_DM, tWLMRD, tWLDQSEN, tWLS, tWLH,
tWLO, tWLOE, tMPRR, tWR_MPR, tMRD_PDA, tMOD_PDA, tPDA_S/H, tCAL, tMRD_tCAL, tMOD_tCAL, tMPED, tCKMPE, tCKMPX, tXMP,
tXMPDLL, tMPX_S, tXPR_GEAR, tXS_GEAR, tSYNC_GEAR, tCMD_GEAR, tGEAR_setup/hold, tAONAS, tAOFAS, tADC, tCK(DLL_OFF), tSDO.
Device-output timings (tDQSCK, tDQSCKI, tDQSQ, tQH, tDVWd/p, tLZ/tHZ, tRPRE/tRPRE2, tRPST, tQSH/tQSL) are produced at their
nominal value, not checked; clock statistics (tCK(avg), tCH/tCL(avg), tJIT, tERR) are not checked beyond the per-edge
tCK(abs)/tCH(abs)/tCL(abs).

## Extension points

The core runs a fixed pipeline per CK rising crossing; every registered `Feature` is called at each stage with a `Ctx`
(time, cycle, config, timings, latency, MRs, pins, `&mut Memory`, `report(rule, command, bank, detail)`):

1. `on_frame(&mut CaFrame) -> FrameAction`: before decode. CAL (delay CS_n by tCAL), CA parity (check PAR, delay by PL,
   ALERT_n, error log), gear-down (2N sampling), MPSM / CT mode (swallow frames).
2. `on_command(&Command) -> CommandAction`: after the core's state/timing checks, before execution; `Handled` skips the
   core's execution. MPR reads/writes (MR3 A2), PDA-qualified MRS, write-leveling entry/exit, PPR, VrefDQ.
3. `on_mrs(mr, old, new)`: after a mode register changed (the core has already recomputed latencies and checked legality).
4. `on_read_burst(&mut ReadBurst)`: rewrite beats/DBI/preamble before scheduling (MPR serial/parallel/staggered formats,
   read preamble training, DLL-off latency).
5. `on_write_command(&mut WriteBurst)`: when the WR is registered, before any DQS edge; a feature may change `nbeats`
   (write CRC: 10 UI; the core then captures and finalizes that many beats) or mark the burst.
6. `on_dqs_edge(lane, rising)`: every input DQS crossing (after the core's capture), followed by `drive`: write
   leveling (sample CK at DQS rising, drive the result on DQ), PDA (DQ0 qualification).
7. `on_write_burst(&mut WriteBurst) -> WriteAction`: captured, before commit (`Drop` for MPR writes / write leveling;
   CRC checks and strips its beats and drives ALERT_n; PDA lane selection).
8. `on_edge(rising)` on every CK crossing and `drive(&mut PinsOut)` after the core drove its outputs: ALERT_n pulses,
   TDQS, write-leveling feedback on DQ, MPR training patterns, ODT state (RTT recorded, not electrical).
9. `on_reset()`.

`tests/api.rs` exercises every hook (including a 10-UI write burst whose beats 8 and 9 are captured).

State the features read: `RankState::Mpr` / `WriteLeveling` (from MR3 A2 / MR1 A7), `Latency.pl` (PL enters RL/WL in the
core), `ModeRegisters` accessors for every field. The rule registry already contains every feature-owned rule with its
resolved limits (`Timings::t/frac/t_lat`), so a feature only implements the check and reports it.

## Feature modules: CRC, CA parity, MPR, write leveling, VrefDQ, PDA, ODT

`ddr4::features::add_all(&mut dev)` registers one composite [`FeatureSet`] (`dev.feature::<FeatureSet>()` for the state
accessors, `dev.odt_state()` for the termination). It holds `crc`, `parity`, `mpr`, `wl`, `vref`, `pda`, `odt`
(`src/features/{crc,ca_parity,mpr,write_leveling,vrefdq,pda,odt}.rs`); they share state (MPR page 1 reads the parity log
and the CRC/parity status, page 2 the effective VrefDQ, ALERT_n is the OR of the CRC and parity pulses), which is why they
are one registered feature. Register features that re-time the frame (CAL, gear-down) BEFORE `add_all`, so parity checks the
frame the DRAM decodes. Each rule below is cited in `Rule::src()`; the module docs state every equation and table used.

| Module | What it does | Rules (all tested in `tests/f_chk.rs`) |
|---|---|---|
| `crc` | Polynomial 0x07, 72-bit tree per x4/x8/x16 lane, `write_frame` (controller side), 10 UI bursts incl. BC4, CRC over the received data before DBI inversion, ALERT_n pulse (tCRC_ALERT from the end of UI9, CRC_ALERT_PW), MR5 A3, DM + CRC blocks the write (x16: failing byte or `mask_all_lanes`), no DM: the lane stores X | `CRC(error)`, tWR_CRC_DM, tWTR_S/L_CRC_DM, tCRC_ALERT, tCRC_ALERT_PW; MR3 A10:A9 (Table 24), CRC with PDA/MPR write (`MR(combination)`), tCCD of the 10 UI burst |
| `ca_parity` | Even parity over ACT_n, A (A17 x4 only), BG (BG1 not x16), BA; PL in RL/WL; error: ignore (frame -> DES), log, MR5 A4, ALERT_n after PL nCK for the middle of tPAR_ALERT_PW, no command executed during the window, all banks closed at its end, checking off until MR5 A4 is written 0 (persistent mode A9 keeps it on) | `PARITY(error)`, tPAR_ALERT_RSP, tCKESR_PAR, tCKSRE_PAR, tPAR_ALERT_ON/PW and tPAR_UNKNOWN (produced); tMRD_PAR/tMOD_PAR/tXP_PAR are reported as tMRD/tMOD/tXP |
| `mpr` | Pages 0-3, serial/parallel/staggered, BL8/BC4 fixed reads, BC4 A2 half, page-0 writes (tWR_MPR), REF, DBI ignored | tMPRR, tWR_MPR, `MPR(usage)`, STATE for forbidden commands, tCCD_L between page 1-3 reads |
| `write_leveling` | MR1 A7: CK sampled at each DQS rising edge returned on every DQ of the byte lane (x16 per lane), Qoff, command restrictions | tWLMRD, tWLDQSEN (incl. the ODT form of Fig 16 note 8), tWLS, tWLH, tDQSH/tDQSL of the pulse, tWLO/tWLOE (produced) |
| `vrefdq` | MR6 A7 training: range, value shadow (the exit MRS does not write A6:A0), 150 ns entry/exit, Vref_time, writes sampled before the reference settles are X | tVREFDQE, tVREFDQX, `Vref_time`, `VrefDQ(sequence)` |
| `pda` | DQ0-qualified MRS held back by the core (`CommandAction::DeferMrs`) until the first falling DQS edge, then committed or discarded | tMRD_PDA, tMOD_PDA, tPDA_S, tPDA_H, tMOD between the enabling MRS and the first qualified MRS |
| `odt` | Table 106 states, DODTLon/off, dynamic ODT (Table 111), read disable (Table 109), asynchronous ODT (DLL off), write leveling (DQS only), self refresh, buffer-disabled power-down; `Device::odt_state()` and `PinsOut::rtt_dq/rtt_dqs/rtt_tdqs` (ohms per byte lane, 0 = Hi-Z), the tADC/tAONAS/tAOFAS window of each change in `OdtState::transition` | `ODTH`, `ODT(MRS)`, `ODT(low)`, `ODT(power-down)`, tADC/tAONAS/tAOFAS (produced) |

Core hooks added for these modules: `feature::Request` (`PrechargeAll`, `MrBits`, `CommitMrs`, `DiscardMrs`) through
`Ctx::request`, `CommandAction::DeferMrs`, `Feature::on_input` (every input change, between CK edges) and
`Feature::as_any`/`Device::feature`, MPR reads without an open row, `ODT`/`PAR` in the tIS/tIH checks, and a VrefDQ-setting
MRS inside training mode with rows open.

Rules produced by the device (ALERT_n pulses, write-leveling feedback, ODT transitions) cannot be violated by a controller;
their tests check the produced waveform at the limits (listed in `DEVICE_RULES` of `tests/f_chk.rs` with the test covering
each) and there is no negative case. All other feature rules have a negative one step inside and a positive at the limit.

## Device features: CAL, gear-down, MPSM, CT, PPR, DLL off, frequency change, temperature, RPT, equalization, TDQS

`features::{cal, gear_down, mpsm, connectivity_test, ppr, dll, freq_change, temperature, read_preamble_training,
equalization, tdqs}` (tests `feat_*.rs`; §4.19 is figures only and is the core's tCCD/tRRD/tFAW/tWTR/tRTP/tWR).
Registration: `features::add_retimers` (gear-down, CAL) BEFORE `features::add_all`, then `add_device_features`
(`features::install` does all three). Core services added for them: `Feature::on_pins` (any input change, also with the
clock stopped; MPSM exit, CT), `Ctx::{set_mode_register, set_dormant, set_clock_period, set_hot}` (dormant = clock and
refresh a don't care: MPSM, CT, hPPR WR case; skipped dormant clock periods count as cycles for the bank timers),
`Device::{set_temperature_c, temperature_c, tck_ps}` (`Options::hot` = initial 90 C), `Memory::repair_row`/spare rows,
`PinsIn::alert_n`, DLL-off read latency RL = AL + CL - 1 and CL = 10 / CWL = 9 legality, `Options::wpre2_cwl`.
Decisions: CAL command = CS_n registered CAL edges earlier, RL from the command edge; gear-down 2N samples edges of the
sync pulse's parity, tGEAR_setup/hold = command bus static around the MRS/sync CS_n pulse; MPSM data lost unless
`Mpsm::retaining(true)`; hPPR tPGM = Table 102 (1000/2000 ms) by default, `Tpgm::Figure185` 200 ms, `Tpgm::Custom`; sPPR
exit is the MR4 A5 write (prose over Fig 187); sPPR destroys the seed and Table 104 associated rows; frequency change only
in self refresh (the text of §4.6; precharge power-down is not allowed); the two 2 tCK write-preamble CWL readings give
the same legal CWLs on every grade that has a 2 tCK preamble. Registered but not violable: tSDO, tCT_IS, tCT_Valid
(device outputs / zero minimum). Not modelled: tIS/tIH at the delayed CAL command edge, MPR page 2 temperature sensor
bits (no encoding in the spec), asynchronous ODT in DLL-off (ODT set).

## Resolved ambiguities (and how)

0. **Feature modules** (the numbered list below is the core's): staggered MPR reads put the whole MPR register on each DQ
   serially (Tables 52-54; `features.md` says "same value for all UIs"); MPR page 2 MPR2\[3\] is MR0 A12 (Table 25; Table 56
   says RFU) and MPR3\[7:5\] are RTT_NOM A10:A8 (Table 56 prints A6); the BC4 CRC tree is the BL8 tree with transfers 4-7
   forced to 1 and gives the same CRC for A2 = 0 and 1 (checked against both printed equation sets on p.76); tCRC_ALERT runs
   from the CK edge that ends UI9 (Fig 51), ALERT_n goes low at the first CK crossing at least 3 ns later and stays 8 nCK
   (middle of 6..10); a 10 UI write needs tCCD >= 5 (bus overlap; Figs 152-155); parity: commands in the tPAR_UNKNOWN window
   are executed and PL is only part of RL/WL; MR5 A3/A4 are device-owned (only a 0 can be written); write leveling returns the
   sample at the DQS edge (tWLO = 0) and a DQS edge within 0.13 tCK of a CK crossing returns X and is reported (a leveling sweep
   crosses it by design); PDA samples DQ0 at the first falling DQS edge and discards an MRS without a DQS burst; Vref_time is
   the 150 ns of Table 68 for every step; RTT_WR is on for MR2 A11:A9 != 000 (Table 20, code 100 = RZQ/3; §5.3.1 prints A9/A10);
   ODTH is ODTH4 (5 with a 2 tCK preamble) for the pulse and ODTH8 from a BL8 write command inside it (no CRC adjustment is
   given); ODT low "DODTLoff + 1 clocks before an MRS" means last high sample + DODTLoff + 2 <= MRS; tANPD = WL - 1.

## Resolved ambiguities (and how), core

1. **AC column at a slower clock.** The `timing.toml` column is the grade whose tCK(avg) range contains the application
   tCK (Table 169/170 note 34), DDR4-1600 below 1600 MT/s (note 36); speed-bin core timings come from the device's bin.
2. **Read DBI latency (genuinely ambiguous; selectable).** §10 Tables 144-150 list "Supported CL Settings with read
   DBI" and tAA_DBI = tAA + 2/3/4 nCK, i.e. MR0 is programmed with the DBI CL (e.g. 19 instead of 16 at DDR4-2400R) and
   RL = AL + CL + PL; Fig 117 instead annotates "CL = 11, Read DBI = Enable" with data at RL + tDBI, i.e. the device adds
   tDBI to the normal CL. Both give the same first-data time for a consistent controller; they differ in which MR0
   value is legal. Default `ReadDbiCl::ProgrammedDbiCl` (the normative table: MR0 legality against the cl_dbi column,
   no adder); `ReadDbiCl::DeviceAddsTdbi` selects the figure reading (MR0 against the cl column, tDBI = cl_dbi - cl
   added). Both are tested (`data_mask_and_dbi`).
3. **2 tCK write preamble CWL.** The legal CWLs are MR2 Table 21's "2tCK" entries for the band's data rate (= prose: 1st
   set + 2, 2nd set unchanged); the figures' "+1" variant is not used. tWTR + 1 nCK and WR >= WRmin + 1 (§4.20.1 "one or
   two") are enforced; 2 tCK preambles are flagged below DDR4-2400.
4. **tIS/tIH** use the tIS(Vref)/tIH(Vref) rows: digital pin transitions are Vref crossings.
5. **tXS / tXPR "tRFC(min)"** is tRFC1 of the density; tXS_FAST/tXS_ABORT use tRFC4 as printed.
6. **Reset with stable power** (§3.3.3 says "steps 2 to 10"): the full sequence through MR0 and ZQCL is required, as
   Figure 8 draws it.
7. **MRS order** is MR3, MR6, MR5, MR4, MR2, MR1, MR0, then ZQCL; repeating the current register is allowed, skipping or
   going back is INIT(MRS order).
8. **Read-to-write** uses the figure form RL + RBL/2 - WL + 1 + tWPRE (equal to Table 85 with AL/PL; it includes tDBI).
   Write-to-read uses Table 85 (CWL + WBL/2 + tWTR, AL "pulled in"); internal write end = WL + 4 (BL8/BC4 OTF) or WL + 2
   (BC4 fixed), note 1.
9. **Auto precharge** begins at max(RD + AL + programmed RTP, ACT + tRAS) for RDA and max(WR + WL + 4|2 + programmed WR,
   ACT + tRAS) for WRA (RAS lockout); the next ACT is checked against tDAL (WRA) or tRP (RDA). Auto precharge is not a PRE
   command for tPRPDEN.
10. **Refresh accounting** starts when initialization completes; the debt is frozen in self refresh and accrues in
    power-down; a pull-in below -8 x tREFI is clamped ("does not reduce further"); FGR modes use weights 4/2/1 so the
    postpone/burst limits hold in tREFI1 time units.
11. **tCKESR** is measured in time against nCK x tCK (the clock may stop in self refresh); **tCKSRX** counts good clock
    periods before the SRX edge; **tCKSRE** flags any bad period within tCKSRE edges of SRE.
12. **tPD(min) = tCKE** is reported as tPD for the CKE-low pulse in power-down, tCKE for the high pulse before PDE/SRE,
    tCKESR for the low pulse in self refresh. **tCPDED** also covers "DES at the next edge after SRE".
13. **PDE** is not subject to tXP/tRFC/tMOD (it is CKE low with DES; tRDPDEN/tWRPDEN/tMRSPDEN/... govern it); PDE before
    tXSDLL after SRX is reported as tXSDLL ("CKE high for the whole tXSDLL").
14. **tMOD/tMRD exemptions** (§3.4.1) apply when an MRS changes only exempt bits (DLL enable/reset, gear-down, PDA, MPSM,
    CA parity latency, CAL, VrefDQ).
15. **Write preamble** is the time DQS has been driven before the beat-0 rising edge, checked only when DQS was released
    since the previous burst (seamless bursts have no preamble); its internal shape is not checked.
16. **Uninitialised MRs** start at 0 (no defaults are stated); MR6 A13/A9/A8 RFU bits are not checked (no required value).
17. **SRX with NOP** is accepted only in gear-down (MPSM exit belongs to the MPSM feature); CKE transitions with other
    commands are CMD(illegal).
18. **x16 bank groups**: BG1 is ignored (masked) for bank selection.

## Open items

* tCK(avg) over 200 cycles, tJIT(cc), tERR(nper) and duty-cycle averages are not checked (only per-edge absolutes).
* Read data uses tDQSCK = 0; skew is the SV shell's job (DD2).
* The read/write preamble shapes (Figs 75/79: differential high, then low for the last half clock) are verified only
  between this crate's harness and device, not against an independent controller (E2E/LiteDRAM will).
* The read-DBI CL reading (Resolved ambiguities 2) should be confirmed against a vendor datasheet or LiteDRAM.
* 3DS (C2:C0, chip ID) is sampled into `CaFrame.c` and otherwise ignored (DD6 "later step"): the device is a monolithic die, so no 2H stack
  is built in the E2E (`gen_shell.py --3ds` emits the pins, nothing in the model decodes them).
* MR6 tCCD_L lower than the AC value is MR(tCCD_L); the checker always uses the AC-table tCCD_L.
* Temperature is a configuration option (`Options::hot`), not derived from MR2 LP ASR or MR4 TCR.
* Self-refresh-exit extra REF and FGR "recommended" SR-entry counts (§4.9.5) are not checked beyond SRX(extra REF).
* Performance: `Timings::hot` (the rows read per clock edge, command and pin change) and a hash index for `Timings::param` replace the string scans of
  the 1141 timing rows; the device model is about 9% of an E2E run of the generated simulator (the rest is the simulator kernel), see
  `crates/ddr4-carc/README.md`. The 77 name lookups of the feature modules (mostly in mode-dependent paths) still go through `Timings::t(name)`,
  now a hash lookup.

## Tables and tests

`python3 tools/ddr4/gen_tables.py` regenerates `src/generated.rs`; `--check` verifies it. The test
`generated_tables_match_toml` recomputes the FNV-1a hashes of the TOML files from `include_str!`, so a TOML edit without a
regeneration fails `cargo test` without Python. Every symbolic cell is mapped to a typed `Formula`; an unknown expression
fails the generator.

* KAT-DDR4 (this crate's part): `kat_tables.rs` (hashes and row counts, every row resolved at every grade/width/density/
  option, §13.5 examples, real-vs-integer rounding on every ns cell, hand-computed anchors, CL-nRCD-nRP of all 24 bins,
  CWL legality, every MR field code encode/decode, typed accessors), `kat_decode.rs` (all 27 Table 35 rows with random
  V/X cells, Table 36 rows, unknown/illegal encodings, Table 37 transcribed, read DBI rule).
* CHK-DDR4: `chk.rs` (85 rules x negative + positive, registry coverage, every timing.toml parameter classified).
* Scenarios: `scenario.rs` (full init with the spec waits, every width at 1600/2400/3200 x BL8/OTF/BC4 x sequential/
  interleaved with all start columns, AL and 2 tCK preambles, bank-group interleaving at tCCD_S/L with a gapless bus,
  auto precharge, refresh incl. postpone 8 / pull-in 8 / FGR 2x, power-down, self refresh with a stopped clock, DM/DBI,
  X propagation, backdoor, Figures 98/100/137/141 and the RL 11/21/15 examples), `api.rs` (check modes, every feature
  hook, states).
* `eval` contract stress: `every_scenario_under_eval_stress` and `chk_every_core_rule_under_eval_stress` rerun every
  scenario and the whole CHK suite with CK_t/CK_c changed in separate calls, every call repeated (idempotence
  asserted) and the outputs looped back onto DQ/DQS/DM_n as the resolved inout nets.
* Boundary pairs found by mutation testing: `chk_boundary.rs` (core limits pinned to the ps at tCK 625/750 ps, FGR 2x/4x
  tRFC, REF4x burst weights, later-reset tPW_RESET, tDQSS min, tCK(abs) min, tWPRE2, ...) and `f_chk_boundary.rs`
  (VrefDQ 150 ns, ODTH8, tANPD, ODT during ZQCL, PL extensions), plus single tests in `feat_dll_freq`, `feat_gear`,
  `feat_mpsm`, `feat_ppr`, `f_odt`, `f_wl`.
* Mutation testing of the checker: cargo feature `mutation` (off by default; `src/mutation.rs`) offsets one named limit of
  the device checker by +-1 nCK/ps via `DDR4_MUTATE` while `Device::timings()` stays pristine; `tools/ddr4/mutate.sh`
  runs the suites per mutant. Result and the list of equivalent mutants: `docs/ref/ddr4/mutation-report.md`.
* Table gates: `generated_tables_match_toml` (source TOML hashes), `generated_body_is_unmodified` (hash of the
  generated body), `generator_check_passes` (runs `gen_tables.py --check` when python3 exists); each was mutation-tested
  to fail.

Build with `CARGO_TARGET_DIR` outside the repository; `cargo clippy -p ddr4 --all-targets -- -D warnings` is clean.

## 3DS addendum (optional, add-only)
`stack::Stack3ds` (JESD79-4-1B 3D stacked DDR4, 2H/4H/8H, chip ID C[2:0]) with its own `StackRule` registry (tRRD_dlr, tFAW_dlr, tCCD_dlr, tRFC_dlr, chip ID range); the planar `Rule` catalogue is unchanged. See `docs/ref/ddr4/3ds.md`, `tests/stack3ds.rs`, `tools/ddr4/gen_3ds.py`.
