# LPDDR4X-NVM device model at the pins (JESD326-4A), built the way DDR4 was (docs/design/ddr4.md)

Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.

Source of truth: JEDEC JESD326-4A (August 2025, owner-supplied, kept outside git at /mnt/ssd/carc-models-specs/lpddr4x-nvm/; never
committed). Background where JESD326-4A points at LPDDR4 and is silent: JESD209-4E (cited as "JESD209-4E" every time it is used).
Extracted data: docs/ref/lpddr4x-nvm/. No vendor model is used.

## What the standard is (and what it is not)

A dual-port non-volatile memory: a **read-only** LPDDR4X port (x16, one channel, 8 banks, BL16/BL32, four alternative read
transactions) and a **read-write QSPI port** (SPI_CS_n, SPI_CK, SPI_DQ[3:0]) that does all programming and erasing, plus INT_n
(open drain interrupt) and DEVRST_n (device reset), LP4RST_n (LPDDR4X interface reset), DIE_NUM (two-die packages) and a Bank
Allocation Register (BAR) that gives each of the 8 banks to exactly one port. There is no write path on the LPDDR4X port, hence no
write leveling, write-DQ training, write CRC, refresh, precharge, auto precharge, or DBI: the training is CBT (command bus training,
VREFCA), RD DQ calibration, read preamble training and ZQ calibration (JESD326-4A §3.2.3). "Program/erase/overlay or equivalent
operations with busy/status" are the SPI Program, Erase, Write Any Register (temperature sense) operations with the Status Register
Ready/Busy bit (§10.3, §10.6, §4.19). There is no overlay window in this standard.

## Decisions

**LD1. Crates.** `lpddr4x-nvm` (pure Rust device model, no dependencies, event-driven `Device::eval(t_ps, &PinsIn) -> PinsOut`) and
`lpddr4x-nvm-carc` (Carcilator foreign module + plusargs; `Cargo.toml` generated from `Cargo.toml.in`, not a workspace member).
Shell `tools/lpddr4x-nvm/gen_shell.py`, controller `rtl/lpddr4x_nvm_ref_ctrl`.

**LD2. Event-driven, one eval per input change** (DD2 of DDR4). The LPDDR4X side samples CS/CA at CK_t rising crossings, DQ[6:0] at
DQS_t[0] crossings in CBT (tDStrain/tDHtrain), CKE asynchronously. The SPI side samples SPI_DQ at SPI_CK rising edges (CPOL = CPHA =
0, §10.1) and drives on the falling edge. Output changes happen at evaluations. Read data/DQS are produced **on the CK lattice**
(beat k at the CK edge that is RL cycles after the end of CAS-2 plus k half-cycles); tDQSCK (1.5..3.5 ns, Table 59) and tDQSQ are applied
by the shell as non-blocking transport delays (`tDQSCK_PS`, `tDQSQ_PS`) exactly as ddr4-carc does. The model never assumes tDQSCK = 0;
every controller formula that includes tDQSCK(max) (MRR->MRW, tRTRRD, read -> CKE low) uses the 3.5 ns maximum whatever the shell delay is.

**LD3. Four-state.** X/Z on CS/CA at a sampled edge, on CKE, CK, DEVRST_n, LP4RST_n, SPI inputs during a transaction, on DQ[6:0] at a CBT
DQS edge: a reported violation (`X(...)` rules). Never-programmed array cells read X (configurable: zero, ones, pattern); cells of an
operation terminated by DEVRST_n become X; a read of a bank allocated to the SPI port returns X data (BAR violation).

**LD4. Timing resolution (no DDR4 §13.5 rounding).** JESD326-4A has no rounding clause; Table 95 note 1: "Delay time has to satisfy both
analog time(ns) and clock count(nCK)". Every `max(x ns, n nCK)` limit is therefore two independent conditions, **elapsed picoseconds
>= x and counted CK rising edges >= n**, both checked, and `RU(.)` in a formula is a ceiling. Clocks may stop or change during
power-down/CBT/FSP, so the two arms differ in practice. The CHK suite runs every such rule at a slow and a fast tCK so that each arm is the
binding one in one of them (`tests/chk.rs`).

**LD5. Speed grade.** The standard prints eight data-rate columns (533 1066 1600 2133 2667 3200 3733 4266) with identical limits in Table
53/58/65/72/75/80/86/94/95 (the columns exist because the standard was written per speed); the grade drives: tCK(avg)min (JESD209-4E
Table 218 where printed: 1600 1.25 ns, 3200 0.625 ns, 4266 0.468 ns; **defined here** as round(2e6/rate) ps elsewhere), the RL / frequency
band (Table 63, enforced as rule `RL(band)`), BL/2-based limits. `Config { rate, tck_ps }` (tCK >= grade minimum; a slower clock is
legal and is what the slow arm of the CHK suite uses).

**LD6. MSV values (Manufacturer Specific Values).** tRC/tRCN (>= 8 nCK), tRCD (Modified), tSPR, tINIT... come from the READ-ID table
(Table 135 bytes 8, 10, 11). `Config.msv { trcd_ns, trc_ns, tspr_us }` echoed in Read-ID and used by the checker. Defaults **defined
here**: tRCD 30 ns, tRC 40 ns (Legacy: tRC 40 ns, tRCD fixed 4 nCK), tSPR 100 us. tINIT3 (400 us) and every timing in Table 5/6/8 is the
printed value.

**LD7. Read protocol.** Exactly one of Legacy / Modified / Modified+PRE-ACTIVATE / NVR per device (§3, note 13 of Table 96; READ-ID byte 7
[7:5]). Decode of the second cycle of two-cycle commands (ACT-2, NVR-2, CAS-2, MRW-2) is **positional** (Table 96 notes 5, 6, 7, 10): ACT-2 and
NVR-2 carry row bits in CA0/CA1 of their first cycle, so they cannot be told from other encodings by pattern. Table 126 (Legacy IDD pattern)
prints ACT-1 at N+8 with CA1 = H although Table 96 says CA1 = L, and §4.1.6 says ACT-2 has CA0 = CA1 = H although Table 96 gives row bits:
Table 96 + positional decode is used, the other two are logged as spec inconsistencies (docs/ref/lpddr4x-nvm/README.md).

**LD8. Address translation.** Linear (SPI) byte address A -> (bank, row, column): bank = the three highest address bits of the density
(Tables 136/139 notes), row/column fields per Tables 136-139; `memory.rs` is keyed by the linear byte address, so a SPI program and an
LPDDR4X read of the same cells meet through the translation tables only (the round-trip test of every protocol). Row size 32 B (BL16) or 64 B
(BL32, or BL16/32 for Legacy).

**LD9. Row policy.** Legacy and NVR: the row is closed once the read data is retrieved (§4.1): a second RD-1 to the bank needs a new
ACT-1/ACT-2 (`STATE(row)`). Modified: the row stays open; further RD-1/CAS-2 to the bank read the same row (§4.1) until the next ACT to that
bank.

**LD10. Defined-here SPI details** (the standard leaves them to SFDP/READ-ID/manufacturer, §10.3, §10.6):
* Erase opcode 0xDC with a 4-byte address (format 0.e), sector 4 KiB (`Config.nvm.sector_bytes`), program buffer/page 256 B
  (`page_bytes`), erased state = all ones (§10.3.2.9: "transitioned to the 1 state"); Program (12h/34h) overwrites only the loaded bytes
  (§10.3.2.8), not AND-with-old; SFDP table: "SFDP" signature + a short parameter block (opcode, sizes) at SFDP address 0.
* Registers (Read Any / Write Any, 4-byte address, **0 latency clocks** for every register): STATUS 0xFFFF_0000, BAR 0xFFFF_0004,
  TEMP_SENSE 0xFFFF_0008, IOR (interleaved operation) 0xFFFF_000C, ICR 0xFFFF_0010, ISR 0xFFFF_0014, echoed in READ-ID bytes 32..51.
* STATUS: bit0 = BUSY (1 = busy), bit1 = WEL, bit2 = SPI error (sticky until the next WREN: an operation was refused). BAR reset value
  0x00 (every bank to the SPI port: the host writes BAR after programming; Table 3 gives no BAR default) -- **defined here**; IOR bit0 =
  interleaved operation enable; ICR bit0 = BAR-violation interrupt enable (the one mandatory source), bit1 = illegal SPI command, bit2 =
  illegal LPDDR4X command; ISR bits as ICR, sticky, **write 1 to clear** (the standard says "explicit Write Any Register").
* Program time 20 us, erase time 200 us, temperature sensing 100 us (tTEMP, §4.19; the first two are defined here, `Config.nvm`). tIOT
  (INT_n after the event) 50 ns (max printed 100 ns, Table 144).
* While BUSY only STATUS read (05h), READ-ID, SFDP and Read Any Register are accepted; a Program/Erase/Write Any/WREN/array read is refused
  (rule `SPI(busy)`, STATUS bit2, ISR bit1). DEVRST_n terminates the operation; the cells of an interrupted program/erase become X.
* DIE_NUM is tied low in a single-die package; the model does not implement the two-die compare (gap).

**LD11. Initialization.** The model starts at t = 0 with DEVRST_n and LP4RST_n expected low (supplies stable; the power ramp, VDD1 > VDDQ_SPI
> VDD2 > VDDQ ordering, tINIT0 and tPOFF are electrical, not simulated: gap). The checker enforces: DEVRST_n low >= tINIT1 before it rises, SPI
not used before tINIT3 after DEVRST_n high, LP4RST_n high >= tINIT3 + tLP4RP after DEVRST_n rose, CKE low >= tINIT2 before LP4RST_n high,
CK stable >= tINIT4 before CKE high, CS low when CKE rises, tINIT5 before the first MRW/MRR, tCKCKEH, tXP; stable-power resets: tPW_RST,
tCKE_DEVRST, tSPR; LP4RST_n: tLP4RP, tLP4RH. DEVRST_n resets every LPDDR4X and SPI register; LP4RST_n resets exactly Table 7 (MR1, 2, 3,
11, 12, 13, 22 of both FSPs).

**LD12. Scope not modelled (declared, not silent):** the electrical chapters 5-9 (levels, over/undershoot, capacitance, IDD, ODT resistances
are recorded, not simulated), VREFCA analog settling (the value/range are state, the step times are rules), DQS/DQ drive strengths,
two-die packages (CS[1]/CKE[1]/DIE_NUM), sub-bank architecture (READ-ID byte 7 [4]; the model keeps one bank-level state: gap), tDQSCK_temp/
volt/rank2rank (documented, device outputs), tCKb boot-clock enforcement, ECC correction (ECCO is host-checked, §10.7; the optional ECC
interrupt sources are not implemented).

**LD13. Decisions taken while writing the negative / at-limit cases** (each is a definition made here where the standard is silent):
* SPI duty (Table 133 tSPI_CKH / tSPI_CKL, 45 % .. 55 % of tCK): the high pulse is judged against the period it starts (rise to rise) and the low pulse
  against the period it starts (fall to fall). Judged on one period both would bound the same pair of numbers (high >= 45 % is low <= 55 %) and every
  violation would be reported under both ids. A pulse that precedes the first clock edge of a transaction is not a duty-cycle sample.
* `INIT(CS)` (CS high when CKE rises, §3.3.1 step 4) and `tCSCKEH` (a CS pulse that no clock edge sees ending less than 1.75 ns before CKE high) are separate
  events: CS still high at CKE high is only `INIT(CS)`.
* `CBT(sequence)`: a CA capture (CS high at a rising edge) in command bus training before at least one VREFCA setting (§4.14.1 step 3). The other
  reading of the rule, training entered with a read in flight, is always also a `RD_to_CKEL` violation and cannot be reported alone.
* `PD(operation)`: CKE low between the two cycles of a command. A pending second command (ACT-2, MRW-2, ...) at CKE low is not a separate event: it
  needs CKE low inside `tCMDCKE` of the first command, and the missing second command is `CMD(sequence)`.
* `tSDO` is both arms (max(12 nCK, 20 ns)) counted from the MRW that enables read preamble training.
* DEVRST_n low time is counted from the first evaluation of the model (the power ramp is not simulated), `tINIT1` is therefore 1 us from t = first eval.
* Interpreting the table row `tXP` / `tXCBT`: the clock count starts at the first clock edge that sees CKE high (that edge is count 0), the
  picosecond arm at the CKE rising edge itself.

## Rule catalogue

`docs/ref/lpddr4x-nvm/timing.toml` (generated by `tools/lpddr4x-nvm/gen_timing.py`) holds every timing parameter of the standard;
`crates/lpddr4x-nvm/src/rules.rs` classifies each (`classify_param`) as checked by a rule, a latency formula, a device output (produced, not
checked) or a clock statistic, and holds the rules that are not timing parameters (protocol, state, mode-register, SPI protocol, X). Every
rule has: a citation, an owner (core/feature), a negative test (violate by one step: exactly that rule reported) and an at-limit positive test
(clean), run at a slow and a fast clock (`tests/chk.rs`, gate `catalogue_gate`), a mutation target, and, if the controller owes it, a NEG id
of the reference controller (tools/lpddr4x-nvm/neg_list.tsv generates both the SV table and the run_all list; gate: every controller
obligation has a NEG id or a written reason).

## Gates

* KAT: Tables 16/17 (burst order), 38 (VREFCA), 53/58/65/67/72/75/86/94/95 (limits at two clocks), 63 (RL bands), 64 (MRR mapping), 70/71
  (CBT mapping), 77 (tFC), 79 (DQ calibration bit ordering), 82 (MPC), 84 (temperature code), 96 (decode incl. the IDD patterns of 124/126/128),
  136-139 (address), 141/142 (ECCO) and a **hand-typed header** run of the controller (tools/lpddr4x-nvm/hand_*.svh) against the generated one.
* CHK-LP4NVM: per rule negative and at-limit positive at two clocks; catalogue gate.
* E2E-LP4NVM: reference controller + SPI master under Carcilator: SPI program/erase -> BAR -> LPDDR4X reads of every protocol, scoreboard,
  `LPDDR4X-NVM VIOLATIONS: 0`, one-step negative runs per controller rule (each reported by exactly its rule id).
* MUT-LP4NVM: every limit +-1 nCK/ps mutated, killed or explained.
