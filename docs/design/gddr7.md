# GDDR7 SGRAM channel model at the pins (PLAN.md section 5.1, owner: DRAM pins first)

Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.

Source of truth: JEDEC JESD239F (August 2026, revision of JESD239E; licensed, kept outside git at /mnt/ssd/carc-models-specs/gddr7/; never committed).
Extracted, cited data: docs/ref/gddr7/ (timing.toml, commands.toml, mode_registers.toml, pam3.toml, pinout.md, features.md, README.md).
Everything is written from the specification; no vendor model is used. Built the way DDR4 was (docs/design/ddr4.md), in its own crates.

## What it is for

A user's memory controller + PHY RTL drives GDDR7 devices at the pins. In simulation it needs a device that behaves as JESD239F says, reports every
protocol and timing violation loudly and runs fast. This model is one CHANNEL (8 DQ + DQE, CA[4:0], WCK, RCK, ERR); a chip is up to four of them
(`gddr7::Chip`, 2- or 4-channel mode by the CA0 strap).

## Decisions

**GD1. Crates.** `gddr7` (pure Rust: pin-event API `Device::eval(t_ps, &PinsIn) -> PinsOut`, all state and checks; also `bench` = a pin-level
test bench) and `gddr7-carc` (the Carcilator foreign channel + the codec helper + `gddr7_params`). Proprietary. The GDDR7 crates do not depend on any
other DRAM crate.

**GD2. Pin timing: event driven.** CA[4:0] are sampled at rising WCK crossings (SDR), a CK4 frame is 4 of them; DQ / DQE are sampled and driven at
BOTH WCK crossings (two PAM3 symbols per WCK cycle; a 16-symbol burst is 8 WCK cycles = 2 nCK4, tCCD = BL/8). The foreign module is combinational (evaluated on
every input change, `io.time()` in ps). Timeline conventions (the specification gives them as figures): a command completes at the last rising edge of its last CK4
cycle and every nCK4 rule counts from that cycle (Table 150 note 6); read data starts RL cycles, write data WL cycles after it, the DQE symbols DQERL later on reads.
Analog output delays (tWCK2DQO, tADR, ...) are 0 / the profile value; inputs are checked at nominal sampling points only.

**GD3. PAM3 in four-state SV.** A pin is `Level` in Rust (-1 / 0 / +1 / X). In SV every PAM3 pin is a 2-bit level code, DEFINED HERE (docs/ref/gddr7/pinout.md):
`11` = +1, `01` = 0, `00` = -1 (the binary column of Table 4), `10` (the invalid code) = unknown; a z / x net bit is read as unknown. NRZ pins use `11` / `00`.
DQ[9:0] are `inout [19:0] DQ_LV`, DQE `inout [1:0] DQE_LV`, ERR `output [1:0] ERR_LV`. The 11b7S / 3b2S / 2b1S codes, the burst mapping, CRC-9 and the scrambler are
checked against the printed tables by KAT-GDDR7 (all 2048 rows of Table 8).

**GD4. Device profile.** Table 150 note 3: blank cells are vendor specific, and every core timing (tRCD, tRP, tRAS, ..., all of Tables 151-154) is blank. The model uses a
profile DEFINED HERE (`gddr7::Profile`): one self-consistent set of ns values legal in every MR range; numbers the specification prints (tREFI 1.9 us, tRRF, tINIT*, tATS, ...)
and every printed formula (tRC, tCCD = BL/8, tRTW, tWR / tWTR sums, tCPDED, tCATX, ...) are used exactly. A rule that depends on a profile value says so (`Rule::basis`).

**GD5. Timing checker.** Every `timing.toml` parameter is classified (`rules::classify_param`): checked by a named rule (168 rules, each with its JESD239F citation), a device
output, an analog quantity, a definition, or NOT checked (listed below). Violations are reported (default) or fatal (+GDDR7_STRICT); an access that violated a rule returns / stores X.
The command-to-command delays are one table (`gap.rs`, Table 90 + Table 150 rows).

**GD6. Functionality.** Reset / initialisation (§3.1), CA training with the DQ echo and CATX, CSP phase resolution (§6.4), MR0-MR31 with every field and the RFU / reserved /
latency / MR12 checks, CABI and CAPAR (error on ERR as -1 after CAPAR2ERR, CAPARBLK blocking until CATE after tCAPAR_UNLOCK), the whole Table 75 command set, banks with auto
precharge, PAM3 and NRZ read / write bursts, read and write CRC (CRC error on ERR as 0 after WRCRC2ERR, the data is dropped), scrambler, poison / severity symbol, on-die ECC reporting
(1 injected bit is corrected, 2 or more are uncorrectable and flagged SEV), REFab / REFpb with the set rules, tREFI postponement and tRAS(max), power-down, self refresh, sleep and self
refresh sleep with the CA0 exit (SLX2CAT / SRSLX2CAT), FIFO data training (LDFF, RDTR, WRTR) and LFSR data training (PRBS15 / PRBS11 generators with 42 bit lookahead, 3b2S encoder, per-lane shift / inversion / lane mask / eye mask,
WRTR burst error counters in 12-bit or dual 6-bit mode with saturation, RDWTEC read-out, automatic or manual counter reset; KAT against Tables 61-64), the Info Read table (IRA 0-127,
Tables 76-87, temperature code and maximum temperature log), DQ map mode, the RCK command / MR rules (RCKSTRT / RCKSTOP delays to Read, MRS, PDE and each other, tRCK_ST, tRCK_HS,
tRCKSTOP2MR9_12, tMODRCK; RCK itself is a sketch), tMOD15, tRPD, tIRD2IRDSA, rows that do not exist at 6 / 12 / 24 Gb.

**GD7. Memory.** Sparse store per (bank, row, column) of 256-bit bursts with poison and injected-error state; never-written cells read X (configurable).

**GD8. The controller helpers.** The SV controller (rtl/gddr7_ref_ctrl) does not re-implement the 2048-entry 11b7S table, CRC-9 or Table 75: it calls the crate's `Gddr7Codec`
foreign module (validated by the KATs against the specification's tables). It is therefore NOT an independent reading of those tables (no third-party GDDR7 controller exists
to cross-check); the independent checks are the KATs against docs/ref/gddr7.

## Not checked / not modelled (honest list)

* LFSR data training: the NRZ bit order of a lane word (bit u = beat u), the NRZ burst error counter (any beat error counts once in counter 0) and the seed reload by the MR24 / MR25 write are defined here (the
  specification fixes the pattern, not these two). A CAPAR error does not invalidate the LFSR state (§5.4.1.4 only requires the host to re-seed). The FIFO bit-pair-per-symbol mapping is defined here.
* RCK waveform (JESD239F §6.9, `crates/gddr7/src/rck.rs`): the device drives the RCK pins as phases with exact boundaries: High-Z, static (t low / c high) after tRCK2LZ, half WCK rate for RCK_LS (4 RCK cycles in 2 CK4,
  toggling on the rising WCK edges), WCK rate (RCK_t = WCK_t), static from the edge at which RCKSTOP_LAT expires, High-Z tRCK2HZ later; always-on RCK goes from High-Z straight to WCK rate; CA training drives a
  differential full-swing RCK at CK4 rate; RCKTYPE (RCK_c High-Z) and RCKLEVEL (half swing = +1 / 0, PAM3) are applied. tRCK2LZ and tRCK2HZ are vendor maxima (Table 150): 2 ns each, defined here; tCATE = 10 ns and
  tSLX_CAT = 20 ns (vendor cells, defined here). The nominal device sits exactly at every limit it must meet.
  Host-side checks of the waveform (rules tRCK2LZ, tRCK_ST, RCK(ls), tRCK_HS, tRCKPST, tRCK2HZ, tRCK_AON_CATX = tCATX + tCSP_POST (Table 150 note 82), tRCK_AON_SLX = tSLX + tCSP_PRE + tCSP_POST (note 83),
  tCATE2RCK = tCATE + tADR - tCK4, tSLXCAT2RCK = tSLX_CAT + tADR - tCK4, RCK(catx_stop) = the CK4-rate RCK stops within tCATX, RCK(sleep) = an always-on RCK is High-Z within tCPDED of SLE / SRSE) observe the
  generated waveform at its exact times; tRCK_ST and tRCK_HS found on the waveform are not reported again when the command-time rule of the same command already fired (one fault, one report).
  `Options::rck_defect` (`+GDDR7_RCK_DEFECT=<n>` under Carcilator) builds a device whose waveform is one step beyond one limit; CHK and E2E require exactly the rule of that limit and nothing at the limit.
  Not modelled: the tRCKPST maximum (vendor, Table 88), tCAT_RCK2DQ. tRCK_AON_SLX after a sleep exit with a WCK frequency change is tSLX + tSLXFC + tCSP_PRE + tCSP_POST (Table 150 note 83).
* DCC (MR8 OP[6:5], §5.6): rule tDCC (the hold MRS at least tDCC nCK4 after the start MRS; tDCC is a vendor cell, 20 nCK4 defined here); the correction itself is analog and not simulated.
* CA training timing (§5.2): tDQE_POST = MAX(10 ns, 10 nCK4) is a checked rule (CA must stay valid after a DQE change); tCATE / tSLX_CAT (10 ns / 20 ns, vendor cells, defined here) are device outputs: the echo of the CA samples on DQ starts only from the first sample at or after the entry + tCATE.
* ECC internals (the H-matrix is vendor specific, §7): the code is not modelled, a cell carries the number of injected array bit errors (1 corrected, 2 or more uncorrectable).
* Auto ECS (§7.2.6, `crates/gddr7/src/mgmt.rs`): one ECS operation = one 272b code word (one stored burst) at an address counter that runs column, row, bank (a full wrap = one tECS period; DEFINED HERE: the
  operation granule and, for the simulation, `Feat::ecs_scan` shrinks the counter's range and `Feat::ecs_interval_ps` scales tECSint). REFab with TR = L runs one operation; a self refresh with TR = L or a self refresh
  sleep runs one per tECSint of its duration (defined here). A code word that was never written has no valid check bits and is skipped. Correctable = written back; uncorrectable = not written back (UEAL, CEAL
  with the two ECS_LOG_RULES settings, UECL up to 15 rows per tECS period, flags and logs of IRA 16 / 18-24 with the IRA 24 read-out clearing the flags; unsupported UE count / column read 1111B / 11111111B).
  Rules: tECSint (9 x tECSint without a REFab TR = L, the window DEFINED HERE like the refresh postponement; Table 112 says "average"), ECS(mr) (ECS_ON / ECS_LOG_RULES unchanged after the first operation unless
  ECS_RESET), tSLX_ECS (CSP after an ECS enabled self refresh sleep exit; vendor cell, 100 ns defined here), tCSP2IRD_ECS (the ECS logs read earlier read X; vendor cell, 200 ns defined here), tREF_ECS_PDE
  (REFab TR = L to PDE, 8 nCK4 defined here). tECSC is a device output (the log is updated by the REFab itself; tRFCab covers it).
* hPPR (§7.7): the guard key of Table 126 (rules hPPR(guard)), ACT / PRE / MR31 OP11 = 0 in order (hPPR(seq)), banks idle and RCK stopped at the entry (hPPR(state)), a resource in the bank (hPPR(resource), IRA 25 / 26),
  tPGM (2 s), tPGM_Exit (= tRP in time), tPGMPST (500 us), WCK 200 - 2000 MHz (fWCKPGM, measured from the WCK edges), RESET_n after the procedure (hPPR(reset)). A repair that observed tPGM and tPGM_Exit uses
  the e-fuse of its bank (permanent: it survives RESET_n, IRA 25 / 26 and `Device::hppr().repaired`); an incomplete one does not (the specification leaves it open: defined here). The array is not retained during hPPR
  (defined here: the whole array becomes unknown at the ACT) and no refresh deadline applies. The other channels of the chip are not modelled (one channel per device model). `Feat::hppr_tpgm_ps` scales tPGM for simulations.
* Refresh management (§6.13, `device_mgmt.rs`): the generic device REQUIRES RFM (RAAIMT 16, RAAMMT 6 x, RAADEC 1.0 x, IRA 4 = 40H; defined here, `Feat::rfm` changes it, `rfm=0:..` = a device that executes RFM as
  RNOP). Per-bank RAA count the host is held to: ACT +1, REFpb / RFMpb the bank and REFab / RFMab all banks -RAADEC x RAAIMT / -RAAIMT (floor 0), a bank with a DRFM sample gets no credit, self refresh
  (sleep) of at least tRAASRF (100 ns, vendor cell defined here) resets the counts, entering / leaving gives no credit. Rules RAAMMT (no ACT at RAAMMT), RAA(arfm) (the ARFM level changes only with all counts 0; levels A - C
  through `Feat::arfm`, IRA 4 - 7), tDRFM (2 x BRC x tRRF after a DRFMpb: no ACT / REF / RFM), DRFM(rate) (1024 DRFMpb to one bank / row per tREF; the window is DEFINED HERE as 32 ms, §6.13.2 names tREF without a
  value), tABREF (a REFab at least every 1 ms while the calibration updates are on; classified from Table 150 note 66). DRFM: PREpb with the DRFM bit 0B and MR8 OP2 on samples the row (one per bank, kept in self refresh,
  dropped when DRFM is disabled or by reset); an RFMpb with DRFM bit 0B and a sample is a DRFMpb (gives no RAA credit), without a sample a regular RFMpb. tREFIPB is the tREFI(postpone) rule.
* ERR users (§2.11 Tables 12-14): SEV2ERR (MR5 OP9: the uncorrectable error of a read burst on ERR, trit 0, RL nCK4 after the read, tSEV2ERR = RL DEFINED HERE after Figure 103; DQE no longer carries it), DQE_HZ (MR5 OP10:
  DQE High-Z), their combination rules (MR(combination): NRZ, no RDCRC / WRCRC / Poison / DPP, Severity on, DQE_HZ also with Severity off), ERR High-Z while none of CAPAR / WRCRC / SEV2ERR / DPP / CSP feedback uses it
  and in sleep (released tMOD after the last feature is disabled). CSP feedback (§7.6): ERR = 0 from tCSP_ACK_PRE after a CATX / sleep exit until tCSP_ACK_POST after the acknowledged CSP (vendor cells, 20 ns
  each, defined here), a CSP with a CA parity error is not recognised (ERR -1 after CAPAR2ERR; CAPARBLK sends the device into CA training), rule CSP(retry) = max(CAPAR2ERR + 1 tCK4, tCSP_ACK_POST) and CAPARBLK off.
  A CSP that is lost without a parity error cannot be produced at the pins and is not modelled.
* ECC engine test mode (§7.3, MR30 OP0 / OP1 / OP[7:2], `device_mgmt.rs`): WR is the error vector (the burst is not stored: the core is not accessed), RD after the WR of the same bank / column returns the outcome:
  no error or one error (a data bit differing from CW0 / CW1, or the injected parity bit) the code word and NE / CE severity, two or more the input pattern and UE (Tables 116 / 117); CE is the trit 0 of the 2b1S
  symbol (IRA 2 DQ2 = 0B, `Feat::ecc_eng_ce`, otherwise +1). Rules ECC_TM(cmd) (only WR / RD / MRS), ECC_TM(seq) (a single WR then a single RD), ECC_TM(addr) (same address); the entry needs Severity on, Poison and DPP
  off (MR(combination)); ECC_PAR_SEL 10XXXXB is RFU (MR(reserved)). No ACT is needed (and none is legal). The two pass (ECC_2CH) variant is not required by this device (IRA 3 DQ4 = 1B). The symbol boundary
  of the code word is vendor specific: the vector is the 256 data bits as written (defined here).
* CAOSC (§5.5.2, MR23 OP6, IRA 40 - 42): Start CAOSC resets the count and runs the oscillator, Stop CAOSC latches it: count = elapsed time / the oscillator period (250 ps, vendor specific: DEFINED HERE), 23 bits
  saturating, IRA 42 DQ7 = valid (not valid before the first run, while running and until tCAOSCO has passed). tCAOSCO and tCAOSCINT = MAX(40 ns, 8 nCK4) are checked.
* Data Path Protection (§7.8, MR8 OP8, MR5 OP11, IRA 3 DQ7, IRA 15 DQ7; `pam3.rs` `encode_*_dpp` / `decode_*_dpp`): the device supports it with `Feat::dpp` (IRA 3 DQ7 = 0B, default off = DQ7 1B and MR8 OP8
  is MR(combination)). The parity bit is the XOR of the 256 data bits (before the scrambler) and the poison bit, with the 3 remainder bits as 000B on a PAM3 poison transfer. PAM3: metadata symbol = Table 130
  (SEV -1, parity 1 -> 0, parity 0 -> +1), poison = the invalid (0, 0) pair of the remainder 3b2S encoder on DQ4 (Table 131); NRZ: DQE beat 0 = SEV, 1 = parity, 2 = PSN (L = set, Table 133), beats 3 - 7 +1, the CRC covers the PSN beat
  as input 161. Reads carry the corrected data's parity (inverted in DPP test mode); a write whose parity bit does not match is dropped, reported as ERR 0 after WRCRC2ERR (the code of a write CRC
  error, Table 132; `Event::DppParity` is counted with the CRC errors by the Carcilator shell), rule DPP(parity), and sets IRA 15 DQ7 until it is read. The host codec (`Gddr7Codec`) has the DPP ports `enc_dpp`
  and dec_f[7:6]. DPP is not combined with SEV2ERR (MR(combination)) and not with the ECC engine test mode. NRZ poison does not invalidate data bits (defined here: Table 131 is PAM3 only).
* Hibernate and the sleep exit (§6.15, §6.15.1, §6.18, `device_mgmt.rs`): MR8 OP11 (self clearing) makes an SRSE, or an SLE issued in self refresh, a Hibernate Self Refresh Sleep; the first CA0 low pulse
  (>= tXHP = 10 ns, after >= tHSLEEP, vendor cell 100 us defined here) leaves it for plain Self Refresh Sleep, which must last tXSH = 500 us before the exit pulse of tSLX; tSRFSLP (vendor cell, 200 ns
  defined here) is the minimum of the plain Self Refresh Sleep. WCK frequency change: with MR12 OP[8:4] different from the clock the device runs at, tSLXFC (vendor cell, 100 ns defined here) follows tSLX before the CSP
  / CA training and the always-on RCK restart limit grows by it; the device retunes all its nCK4 limits to the WCK period measured from the first two edges after the exit (the configured rate is the
  rate at power-up only). DVS: a change of the VDD / VDDQ range (MR12 OP[3:0], the only trace a supply change leaves at the pins) between two CSPs needs tCPDED + tVS (vendor cell, 10 us) between the sleep
  entry and its exit pulse (rule tVS, defined here). tSLX_CAT is a device output (the CA training echo start).
* WCK frequency and the §3.1 sequence (`device_mgmt.rs` `wck_monitor`, rule WCK(fchange)): the device starts at the initialisation rate (WCK at most fWCKNRZ = 2 GHz, rule INIT(WCK)) and the
  operating rate is reached the way §3.1 step 14 and §6.17 prescribe: the MR12 code is written (postponed, below), the channel sleeps (SLE), WCK is stopped and restarted at the operating rate, the CA0 low
  pulse exits the sleep, tSLXFC follows tSLX (the MR12 code differs from the one of the rate the channel ran at, `run_code`; 0 = the power-up default), then CSP. The bench (`Bench::bring_up`,
  `Bench::sleep_retune`) and the E2E controller do exactly this. Outside sleep the measured WCK period (two consecutive rising edges) may deviate from its reference (the first period after the clock
  started or restarted, or the one last reported) by at most 1/32 of the reference: DEFINED HERE, the specification prints no tolerance (a bench / controller whose period is not a whole number of ps
  stays inside it, and a measured period within it never retunes the limits). A change takes a transitional period (between the last old and the first new edge) and the first full new period: at most two
  reports. NOT detected: a WCK stop outside sleep (a gap longer than 5000 ps = fWCK(min) 200 MHz is not a frequency: a testbench may skip simulated time with a static WCK, so those periods restart the
  reference) and WCK that is static between the sleep exit pulse and the CSP. MR12 OP[8:4] is checked against the measured WCK range at ACT / RD / WR (rule MR(WCK frequency); the default 0 names any rate
  at or below 2 GHz).
* FD_FLAG (§4 p.39-40, rules FD_FLAG(pending), FD_FLAG(MR12), FD_FLAG(CAPAR)): with MR0 OP11 = 0B a write to MR10 - MR15 is kept (only the last code of each register; writing the current code back
  cancels it) and takes effect at the next sleep exit (the sleep entry + exit sequence of §6.17 steps 2 - 5; the exit is when the model applies it, CAPAR checking begins from the CSP, no tMOD15); MRS
  value checks (RFU, latency ranges, feature combinations) run on the written code at the MRS. With FD_FLAG = 1B the FDMRs behave like any other register (tMOD / tMOD15). FD_FLAG 0B -> 1B with a
  change pending, MR12 written with FD_FLAG = 1B, CAPAR2ERR changed with FD_FLAG = 1B while CAPAR is on and CAPARBLK_LAT changed while CAPAR and CAPARBLK are on are reported.
* Self Refresh (§6.14, Table 103, Figure 112 note 1): `St::Sr` remembers the TR bit of the SRE (`sr_tr`). With TR = H the channel accepts MRS, IRD, RCKSTRT / RCKSTOP and data training (LDFF,
  RDTR, WRTR, RDWTEC; no open bank is needed: Self Refresh requires all banks precharged); with TR = L these are rule SR(TR) and are dropped; CATE and SLE are accepted regardless. tSRE2LDFF /
  tSRE2RDTR / tSRE2WRTR (Table 150 vendor cells, DEFINED HERE: 50 / 60 / 70 ns, each above tCPDED and distinct; RDWTEC uses tSRE2RDTR, Table 150 lists no tSRE2 row for it) count from the SRE. After a
  CATE in Self Refresh (Table 103 note 3) and after a Self Refresh Sleep exit (SRSE, or SLE in Self Refresh: Table 103 note 4, §6.15 p.211) the CSP returns the channel to Self Refresh with TR = H; SRX and
  tXS follow (tSR counts real time from the SRE / SRSE: the WCK stops in a Self Refresh Sleep). The SRE is not recorded as a REFab for the delay matrix (REFab-to-training rows do not apply).
* Info Read: every IRA is decoded per Tables 76-87. The optional features are advertised as the options of `Options` / `Feat` have them (SEV2ERR, CSP feedback, scramble, DPP, ECS UE count / column logging,
  RFM / ARFM, ECC_ENG_CE, hPPR resources per bank); defaults: not supported, except RFM which the generic device requires. ECS logs (IRA 16 / 18-24), the hPPR resources (IRA 25 / 26), the CAOSC count (IRA 40 - 42),
  the write DPP parity error flag (IRA 15) and the RFM registers (IRA 4 - 7) read the state of the functions above; the manufacturer ID is the reserved code 0000B and the serial ID 0 unless set through `Options`.
* tCCD / BL/8 cannot be violated through the pins (CA bus occupancy); its positive run executes, the negative one is listed (`NEG_UNREACHABLE`).

## Gates

* KAT-GDDR7 (`crates/gddr7/tests/kat_pam3.rs`, `kat_ca.rs`): the PAM3 codes against pam3.toml, Table 75 against commands.toml, CABI / CAPAR.
* CHK-GDDR7 (`tests/chk.rs`): for every one of the 168 rules a negative run (one nCK4 on the violating side: that rule is reported) and a positive run at exactly the limit; the delay
  matrix at three data rates; the catalogue gate fails if a rule has no run or a timing.toml parameter is unclassified.
* Device scenarios (`tests/features.rs`), mutation (`tools/gddr7/mutate.sh`, tools/gddr7/mutation-report.md).
* E2E-GDDR7 (`tools/gddr7/run_all.sh`): a reference controller in SV drives the channel under Carcilator at several data rates / densities: init, training, random traffic with refresh,
  CRC and CA parity, scoreboard, 0 violations; one-step negative runs (controller steps and the 12 device RCK waveform defects), each reported by exactly its rule.
