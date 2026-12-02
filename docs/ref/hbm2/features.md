<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data transcribed from JEDEC JESD235D / JESD235 for internal use; the specification itself is not reproduced. -->

# HBM2 behavioural rules the model implements

Each line states a rule with its citation (JESD235D unless marked HBM1 = JESD235) and, where it applies, the model rule id of `rules.toml`.
Anything the specification leaves open is marked **defined here** with the choice made.

## Clocking and sampling (§6.1, §6.3)
- Row and column buses are DDR: each is sampled on the CK rising and the falling edge; a command cycle = rising + falling sample (Tables 30/31).
  CKE is sampled on the rising edge only. All latencies count from the rising edge of the command cycle (§6.3.3.2). ACT is two cycles and
  its timings refer to the second (§6.3.2.2).
- Rising and falling edges are the crossings of CK_t/CK_c (§6.1). The model detects them itself in `eval(t_ps, pins)`.
- Parity per cycle per bus: PAR (R2 / C2 falling edge) makes the number of H over the other bits of both edges even (Table 36); AERR is high
  for 1 tCK, tPARAC after the erroneous cycle; consecutive errors keep it high; the command still executes (§6.4.1). Not evaluated for PDX/SRX;
  suspended (AERR LOW) in power-down / self refresh (§6.3.4.1, §6.3.4.2). Detection, not a violation (rule `ca_parity_error`).

## Channels, pseudo channels (§3.1.2)
- Legacy mode: one 128-bit channel, BL2 (or BL4 = two BL2 accesses with CA0 giving the order 0123 / 2301, legacy only, Table 14).
- PC mode: BL4 only (`pc_bl4`); BA4 selects PC0 / PC1; the other PC sees RNOP / CNOP. Table 3 timings are tracked per PC; MRS, PDE, PDX, SRE, SRX
  are common (both PCs must satisfy their conditions). Mode registers are shared.
- imPRE (PC mode only, §6.3.2.3): ACT to a bank with an open row precharges it internally after the second ACT cycle (tRP = MR6), then activates;
  RD/WR to that row are allowed after tRP + tRCD; at most four concurrent imPRE (`imPRE_conc`); explicit PRE to another bank is allowed, PREALL is
  not (`prea_impre`); ACT -> ACT between a bank with and one without open row obeys tRRD + tRP / MAX(tRRD - tRP, 4 tCK).

## Commands and state (§6.3)
- Bank states idle / active; ACT to an active bank is illegal in legacy mode (`act_open`); PRE to a precharged bank is a NOP; PREA is a NOP for
  idle banks (Table 33 note 3). REF needs all banks precharged with tRP satisfied (`ref_not_idle`), REFSB its bank (`refsb_not_idle`).
- Auto precharge: read AP starts tRTP after RD (or after tRAS met, MR3 RAS), write AP WL + BL/2 + WR after WR (or tRAS); HBM1: RL + BL/2 (HBM1 §6.3.2.3.1).
  The earliest ACT to the bank is that point + tRP (`tAPRP`). Table 33 gives every command-pair minimum delay.
- MRS only with all banks idle and no burst in progress (`mrs_state`); tMRD between MRS, tMOD before the next non-MRS command (Fig 55). MRS needs
  RNOP on the row bus; REF/REFSB/SRE/PDE need CNOP on the column bus (`bus_pairing`). Reserved registers/encodings/bits (`mrs_reserved`).
- Refresh: at most 8 REF postponed (REF to REF <= 9 x tREFI), at most 8 pulled in, at most 16 REF in 2 x tREFI (`tREFI_postpone`, `tREFI_burst`);
  postponement counts survive self refresh. REFSB: bank sequence free but every bank must be refreshed once before any is refreshed again; REF / SRE
  / reset restart the count (Table 34, `refsb_cycle`); tRREFD between REFSBs and REFSB -> ACT to another bank, tRFCSB to the same bank (Table 35).
  HBM1: REFSB spacing is tRC and the device does not track banks (HBM1 §6.3.2.5).
- Power-down (PDE: CKE H->L with RNOP/CNOP): not during a burst (`pde_busy`); RNOP/CNOP for tCPDED; min tPD, max 9 x tREFI; exit: first command tXP
  after CKE H, parity checking resumes within tXP; entry-to-command delays tACTPDE, tIMPREPDE, tPRPDE, tREFPDE, tREFSBPDE, tMRSPDE, tRDPDE, tWRPDE, tWRAPDE;
  DBI state and RDQS static levels survive. Self refresh (SRE: REF with CKE LOW): all banks idle, tRDSRE after reads, tMOD after MRS, min tCKESR, exit
  tXS (MRS after tXSMRS), one extra REF before the next SRE (`srx_extra_ref`); clock may stop after tCKSRE and must be stable tCKSRX before exit.
- Target Row Refresh (MR5 OP7, §6.6): three ACT/PRE pairs on the target bank with 1.5 x tRAS then tRAS spacing; no refresh and no imPRE inside
  (`trr_seq`, `trr_ref`); self-clearing after the third PRE + tRP + tMOD.

## Data path (§6.2, §6.3.3, §6.4.2)
- Read: RDQS static LOW/HIGH, one-cycle preamble (first edge (RL-1) tCK after the command), data edge-aligned with the second RDQS rising edge,
  one-cycle postamble; DQ driven from the preamble. DBIac (MR0 OP0): per byte, invert and DBI = H when more than 4 bits toggle against the previous
  beat, or exactly 4 with DBI previously H (Fig 8, §6.2.4.1). DBI state resets to LOW on RESET_n, MRS, first READ after WRITE, self refresh exit;
  the bus is preconditioned to LOW over 2 tCK before the first read after a reset of the DBI state, otherwise to the previous last beat (§6.2.5.1).
  **Spec contradiction**: §6.2.5.1 and §6.3.3.2 say the odd bytes are driven 2 tCK and the even bytes 1 tCK before the first data, §6.3.3.3.3 (write to
  read) says the opposite. The model follows §6.2.5.1 / §6.3.3.2 (odd 2, even 1; three statements against one) and marks the choice here.
  With RDBI disabled the bus is not preconditioned (**defined here**: drivers enable with the first data beat).
- Write: one-cycle WDQS preamble, no postamble, data centred on the second WDQS rising edge, first data WL x tCK + tDQSS after the command. Write
  DBI inverts back when DBI is sampled H; DM H masks the byte (MR4 OP1 = 0) and the DQ are don't care; with parity enabled the masked data still count.
- DM / ECC (MR4): ECC adds one bit per byte carried on the DM pins, stored with the data, not part of the DQ parity; DM and ECC cannot both be enabled.
- DQ parity (MR0 OP5 write, OP4 read): PAR per DWORD, parity over DQ[31:0], DBI[3:0] and DM[3:0] (DM only for writes with DM enabled) must be even
  with PAR (Table 37); PAR follows its data by PL clocks (MR4) with extra strobe cycles; DERR high for 1 tCK tPARDQ after the error cycle; the write
  completes regardless. Reads: the device generates PAR.
- Four-state: unknown on a sampled command pin, or inside an unmasked write beat, is reported; reads of never-written cells return X; accesses that
  violated a timing rule store / return X (the defined-here rule of the model, as in the DDR4 model).

## Temperature (§6.7)
TEMP[2:0] Gray code: 000 4x, 001 2x, 011 1x, 010 0.5x, 110 0.25x tREFI (Table 38; 111/101/100 vendor specific). Absolute trip points are vendor
specific: **defined here** (<= 35 C: 000, <= 55: 001, <= 85: 011, <= 95: 010, <= 105: 110, above: 111). CATTRIP is sticky, set by an over-temperature
(**defined here**: > 120 C) or forced by MR7 OP7 (cleared by MR7 OP7 = 0 for the forced case; the sensor trip only by power removal). IEEE 1500
TEMPERATURE returns VALID (0 = valid) and the 7-bit temperature in C.

## Initialization and reset (§4, Table 7)
RESET_n LOW >= tINIT1 at power-up (tPW_RESET stable power); CKE LOW tINIT2 before RESET_n HIGH and tINIT3 after; stable clock tINIT4 before CKE HIGH;
first MRS tINIT5 after CKE HIGH; the device resets into precharge power-down; RDQS driven LOW/HIGH from tINIT6, AERR/DERR LOW; WRST_n LOW before or
with RESET_n. The Rust model takes shortened power-up waits through `Options::fast_init` (as DDR4); the spec values are the defaults.

## IEEE 1500 test port (§13.2)
WSP: WRCK, WRST_n, WSI, SelectWIR, CaptureWR, ShiftWR, UpdateWR, WSO per channel. 12-bit WIR: [11:8] channel (0-7 = a-h, F = all), [7:0] instruction.
Capture on the WRCK rising edge, shift LSB first on the rising edge, update on the falling edge (Fig 95). Instruction set (Table 84), behaviour of this
model: BYPASS (1), DEVICE_ID (82: GEN2_TEST[81], ECC[80], DENSITY[79:76], MANUFACTURER[75:72], LOCATION, YEAR, WEEK, SERIAL[51:18], ADDRESSING_MODE[17:16],
CHANNEL_AVAILABLE[15:8], STACK_HEIGHT[7], PART[6:0]), TEMPERATURE (8), MODE_REGISTER_DUMP_SET (128: MR15..MR0, capture/update), HBM_RESET (1: reset on
update of a 1), SOFT_LANE_REPAIR / HARD_LANE_REPAIR (72: lane repair vectors; soft takes effect at update, hard is stored and copied to the shadow
register on RESET_n LOW; every field 0xF = none), MISR_MASK (72, cleared to all ones by WRST_n), AWORD_MISR_CONFIG (8), DWORD_MISR (320) / AWORD_MISR
(30/34) read-back, READ_LFSR_COMPARE_STICKY (175/177), CHANNEL_ID (1), EXTEST_RX / EXTEST_TX (215 / 217: the full boundary scan register of Table 86 (`crates/hbm2/src/bscan.rs`, generated by `tools/hbm2/gen_bscan.py`): RX captures the micro bump levels and puts every functional pin in High-Z, TX applies the shifted vector at the update), CHANNEL_ID (every TX IO high), and the vendor registers MBIST, SOFT_REPAIR, HARD_REPAIR, INTEST_RX, INTEST_TX with a 32-bit (215 / 217 for INTEST) layout **defined here** (Tables 87-93 say "vendor specific"). The MISR read-back registers are driven by the loopback engines (`crates/hbm2/src/loopback.rs`, section "Loopback" below).
Unimplemented encodings behave as BYPASS (§13.2.3). WRST_n LOW: WIR = BYPASS, MISR_MASK all ones, AWORD_MISR_CONFIG Enable off, lane repair retained.

## Items the specification leaves undefined (checked line by line against JESD235D)
Every remaining gap names the text that makes it unspecifiable, so none of them can be modelled beyond the stubs without inventing behaviour:
- DA[59:0] direct access port (§12, "A DRAM direct access port is available via DA[59:0] for vendor specific test implementations"; pins "Vendor specific").
- MBIST, SOFT_REPAIR, HARD_REPAIR, INTEST_RX / INTEST_TX WDR contents (Tables 87-93: "Each vendor is required to provide some type of description language", "OPTIONS and STATUS: Vendor specific registers", "REPAIR_VECTOR: Vendor specific failing address from MBIST WDR"). Length and function are vendor defined: the stubs use a defined-here 32-bit register.
- MR test mode bit ("1 - Test mode (vendor specific)"), TEMP encoding 101 ("Vendor Specific"), absolute temperature of each encoding and trip point (vendor specific), DEVICE_ID MANUFACTURING_ID bits [71:68] (vendor specific).
- TRR (§6.6.1): the command sequence, the bank rules (steps 4, 5, 7), the REF / SRE ban (step 9) and the incomplete-sequence recovery (step 8) are modelled and tested (`trr_seq`, `trr_ref`); the refresh of the adjacent rows is an internal array effect with no pin-visible or register-visible result, and the model has no cell retention, so there is nothing to observe.

## Training (what HBM2 has)
There is no write-leveling or MPR mechanism. Link training uses the loopback / MISR modes (§6.9): MR7 DWORD loopback (preset, LFSR read, register,
MISR, LFSR compare) and the AWORD_MISR_CONFIG modes, read back through the functional read mux or the 1500 port.

## Loopback (§6.9, §13.2.3.10 - .18, Tables 94-105)
Implemented in `crates/hbm2/src/loopback.rs`, exercised by `tests/loopback.rs`, the CHK cases `tests/chk_cases/lb.rs` and the E2E testbench `rtl/hbm2_ref_ctrl/tb_hbm2_lb.sv`.
* DWORD: one 20-bit Galois register per byte lane (f(x) = X^20 + X^17 + 1, Figure 84) stepped once per DDR cycle (2 UI), input order DBI, DQ7..DQ0, DM; MR7 OP[5:3]
  Preset / LFSR read / Register / MISR / LFSR compare; MR7 read mux 01 MISR registers, 10 Rx path sampler, 11 sticky bits (READ_LFSR_COMPARE_STICKY,
  cleared by Preset). DWORD_MISR (320 bits) and READ_LFSR_COMPARE_STICKY (175 / 177 bits) read the live registers through the port.
* AWORD: one 30-bit (34-bit with R6/C8) register stepped per CK cycle, signal order R, C, with CKE as an SDR signal feeding both of its bits; enabled through
  AWORD_MISR_CONFIG (ENABLE, MODE) only in power-down / self refresh / initialisation with CK stopped; the first CK cycle after the enable is filtered (preamble).
* MISR_MASK (72 bits) forces the masked signal's MISR / Register input to 0. Applies to MISR and Register modes only: **defined here** (the text names no other mode).
* Rules: tSMISR (MISR read 100 ns after the last data capture, Table 105 note 11, **defined here**: blank in the table), tCMISR (first CK edge after the AWORD config
  update, note 16, **defined here**), LB(command) (only RD, WR, CNOP and the MR7 MRS in a DWORD loopback mode; §6.9.2 c), LB(both) (AWORD and DWORD modes not together; §6.9.2 a),
  AWORD(entry) (§6.9.2 b), LB(PL) (Register mode needs PL = 0, §6.9.4.2). The HBM1 variant keeps its previous behaviour (no loopback engine).

## Interpretations and dominated limits (checked by CHK-HBM2)
- tCKTPH / tCKTPL are specified in units of tCKTP (Table 105), the parameter (20 ns MIN); the model applies 0.45 x tCKTP (9 ns), not 0.45 x the
  instantaneous WRCK period, so that a gated or stretched WRCK is accepted (defined here: the table does not say which).
- tCH / tCL (0.47-0.53 tCK) are measured against the period of the clock cycle that contains the pulse.
- A WDQS edge is matched to the nearest strobe edge of its own polarity (tDQSS applies to rising and falling edges, Fig. 45); beyond +-0.5 tCK of the
  nominal edge it counts as missing (`wdqs_missing`).
- tDSS / tDSH (0.2 tCK) are dominated in HBM2 (tDQSS +-0.2 tCK with pulse widths >= 0.45 tCK keeps a falling edge >= 0.25 tCK from every CK rising
  edge): the HBM2 negative cases name them next to the pulse width rule, and a clean at-the-limit positive exists only for HBM1 (tDQSS +-0.25 tCK).
