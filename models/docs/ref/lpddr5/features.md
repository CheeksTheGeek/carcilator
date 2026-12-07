<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD209-5C for internal use; the specification itself is not reproduced. -->

# LPDDR5 / LPDDR5X behaviour rules implemented by `crates/lpddr5`

Each rule is cited; "defined here" marks a choice the specification does not make. Numbers live in timing.toml, not here.

## Initialization and reset (`§4.1`)
RESET_n low >= tINIT1 after the ramp; CS low >= tINIT2 before RESET_n high and >= tINIT3 after; clock stable tINIT4 before the first CS high; first MRW/MRR
after tINIT5 (Table 20). Reset with stable power: tPW_RESET (Table 21), steps 4-9 repeat. Power-up defaults: Table 18 (FSP-OP/WR = 0, WLS = A, WL = 4,
RL = 6, nWR = 5, DBI off, ODT off, VREF 50%, CKR = 2:1, ZQ background). Initial ZQ calibration is automatic; a ZQ latch (MPC) is required after tZQLAT.
The boot clock (tCKb, >= 18 ns) is below the operating range: the model accepts tCK >= tCKb(min) until the first training / FSP switch and checks the
operating range afterwards (defined here).

## Commands (`§7.1.1`)
One command = CS at R1, CA[6:0] at R1 and F1. DES (CS low), NOP, PDE (CS low at R2), ACT-1/ACT-2 (ACT-2 within 8 clocks, only CAS/WR/MWR/RD/PRE-to-other-bank
between them: note 4), PRE (per bank, all banks, address-sampled variants with MR75), REF (pb/ab), RFM (pb/ab), DRFMpb, MWR, WR/WR32, RD/RD32, CAS, MPC, SRE
(PD / DSM flags), SRX, MRW-1/MRW-2 (consecutive), MRR, WFF, RFF, RDC. Anything else is `CMD(illegal)`; RFU bits `CMD(RFU)`.

## WCK and WCK2CK synchronization (`§3`, `§7.2`)
Reads/writes/MRR/WFF/RFF/RDC need WCK synchronized to CK. CAS(WS_WR) immediately before a write, CAS(WS_RD) before a read (no command between), CAS(WS_FS)
standalone (valid for any following command), CAS(WS_OFF) ends the sync state, CAS(WS_WR|WS_FS) = WCK SUSPEND (`§7.7.10`, enhanced WCK always on):
legal only with `Options::wck_always_on_support` (MR0 OP[2], a vendor choice defined here) and MR18 OP[4] = 1 (`WCKSUS_mode`); after the sync of the previous command has expired (RL / WL + BL/n_max + RD(tWCKPST/tCK) + 1; after CAS(WS_FS) tWCKENL_FS + tWCKPRE_static + 2:
`WCKSUS_sync`); illegal directly after PDE, deep sleep entry, MRW-1, WFF and any CAS other than WS_FS (`WCKSUS_seq`, Table 370); the next RD / WR / MWR / MRR / WFF / RFF / RDC comes tWCKSUS = 4 nCK later (a CAS operand command 3 nCK, `tWCKSUS`) and
needs no CAS(WS_*) (the suspend ends by itself, Figure 289); a CAS(WS_WR / WS_RD / WS_FS) after it is a duplicated sync (`WCKSUS_seq`), CAS(WS_OFF) and SRE end it.
Latency terms by data-rate band: tWCKENL_WR/RD/FS, tWCKPRE_static/toggle (Tables 204-209). WCK must be toggling from tWCKENL + tWCKPRE_static before the DQ
burst and stay valid for tWCKPST afterwards (MR10 OP[3:2]); after the sync-off timing of `§7.2.2` the sync state is lost and the next access needs a CAS.
tWCKSTOP after CAS(WS_OFF) (Table 210).

## Bank architectures and bursts (`§2.2.3`, `§7.3`, `§7.4`, `§8.1`)
BG (4 x 4) / 8B / 16B from MR3 OP[4:3] (FSP-replicated). BL16 or BL32 (BG/16B: RD/WR vs RD32/WR32; 8B: BL32 only). BL/n by organization and CKR (Table 339).
RD/WR start column: C0..C5 plus B3 (BL16) / C0 (BL32) from the command, B3 non-zero for reads through CAS(B3) (Table 202). Writes: B3 = 0 and, for BL32,
C0 = 0 (Table 16 notes 3-4). Auto-precharge by CA6 (AP) at F1.

## Core timing (`§8.2`, `§9`)
tRCD from ACT-2; tRAS; tRPab / tRPpb; tRRD (ACT-ACT different banks); tFAW (four activates or per-bank refreshes in a rolling window, `§7.3.1.1`); tWR; tWTR_S/L
(or tWTR in 16B/8B); tRBTP/nRBTP; tPPD; tCCDMW; tRTW (Tables 347-352); BL/n column spacing. Exact command-to-command cells: Tables 340-346. Rules are
primitive timing parameters (tRCD, tWR, ...), not table cells, so one violated limit reports one rule.

## Refresh and RFM (`§7.5`, `§7.7.5`)
REFab / REFpb with the bank counter of Tables 235/236 (REFpb addresses the pair n, n + 8 in BG / 16B mode), tRFCab/tRFCpb/tpbR2pbR/tpbR2act, at most 8
postponed / pulled-in REFab (`tREFI_postpone`, counted in 1/8 REFab units; the ninth postponed one is the first violation). RFMab/RFMpb with
tRFMab/tRFMpb when MR27 OP[0] = 1 (otherwise CA3 at F1 is ignored and the command is a REF); the model counts RAA per bank (RAAIMT/RAAMULT in MR27),
REF and RFM decrement by RAAIMT (RAADEC = 1, defined here: MR57 is not modelled) and `RFM_RAAMMT` is reported for an ACT to a bank whose RAA counter has reached
RAAMMT (`§7.7.5.1`). DRFMpb is decoded and treated as an RFMpb of one bank (tRFMpb, defined here); the adaptive / directed refresh configuration (Tables
325/326) is not modelled.

## Self refresh, power down, deep sleep (`§7.5.4`, `§7.5.7`, `§7.5.8`)
SRE (flags PD, DSM), tSR (measured in time: the clock may be stopped), tXSR (the clock stop windows are checked when `Options::clock_stop` is on, below); SRX then the next SRE only after a refresh (`§7.5.3`); MRR/MRW/WFF/RFF/RDC/MPC allowed during tXSR
(Table 243). PDE (CS low at R2) after tCMDPD of a valid command, tCSPD, tCSLCK, tCKCSH, exit by CS pulse (tCSH, tCSL, tCSCAL), tXP. Deep sleep entry tPDN, exit
tXSR_DSM / tXDSM_XP, minimum duration tPDN_DSM (a shorter stay is reported as `tPDN_DSM`, defined here).

Clock stop windows (`Options::clock_stop`, off by default and on in the Carcilator module: a bench that moves time without clocking would otherwise be read as stopping the clock; defined here):
a gap of more than four clock periods between two CK_t rising edges after initialization is a stop of the clock. The last edge before a stop in self refresh must be at least
`tSRECK` = max(5 ns, 3 nCK) after the SRE edge (`§7.5.4.4 Table 242`); in power-down at least `tCSLCK` = max(5 ns, 3 nCK) after PDE (`§7.5.7.4 Table 245`; "clock stop is inhibited during
tCSLCK", `§7.5.7.1`). After the restart, the SRX command must be at least `tCKSSR` = 2 tCK + tXP after the first restarted edge (Table 242) and CS may go high at power-down exit only
`tCKCSH` = 2 nCK after it (Table 245); CS high while the clock is still stopped is a `tCKCSH` violation too. nCK terms use the last measured clock period. The inhibition of a stop during
tCMDPD, tESPD, tXP, tMRWPD, tZQPD, tOSCPD, tERQX, tFC and tWLWCKOFF is not checked as a separate rule (the stop in those windows is the stop right after PDE / SRE, covered by tCSLCK / tSRECK).

## On-die termination at the pins (`§7.6.4`, `§7.6.5`, `§7.5.7`; `crates/lpddr5/src/odt.rs`, `tests/odt.rs`)
Outputs `PinsOut::odt_dq` (DQ / DMI / RDQS_t), `odt_dq_nt` and `odt_cs` (`OdtState`: Hi-Z, turning on, on, turning off). They are device outputs, so their limits are probed
to the picosecond (a boundary instant belongs to the state that starts there, defined here) and are mutation targets (`lit:tODTon_min` ...), not host-violable rules.
* Target ODT (MR11 OP[2:0] != 0): Hi-Z; each WR / WR32 / MWR turns it on from ODTLon = WL - k to ODTLoff = WL + m (Tables 262 / 275 / 292; k by clock band and WCK:CK, m by
  organization and burst length), tODTon 1.5-3.5 ns, tODToff 1.5-3.5 ns after those references (Table 263 / 276; 3.9 ns maxima with E-DVFSC, MR19 OP[1:0] = 10B). Overlapping windows keep it on.
* Non-target ODT (MR11 OP[3] = 1): at rest terminated with the NT value (`odt_dq_nt`); a write moves it to the target value for the same window; a read takes it off from
  ODTLoff_RD = RL - k to ODTLon_RD = RL + m (Table 277, RDQS enabled Table 278, MR10 OP[5:4,1] = 110B Table 279; tODT_RDon / tODT_RDoff 1.5-3.5 ns, Table 284). Defined here: MR0 OP[0] = 1B
  (separate DQ and RDQS timing, Tables 280-283 / 294-296) and clock frequencies above 800 MHz (LPDDR5X 7500 / 8533 reads) are not reported (the NT read tables of this model end at 6400 Mbps).
* Data bus ODT is off in power-down, self refresh and deep sleep (§7.6.4.2).
* CS ODT (MR17 OP[4] = 0 and MR21 OP[3] = 1; `Options::optional_functions` bit 3): terminated except in the power-down states; turning off from the PDE / deep sleep entry for tPDECSODTOFF = 10 ns + 1 tCK
  (Tables 245 / 249, from the entry command's R1 edge), turning on from the exit (the CS fall completing the exit pulse) for tPDXCSODTON = 20 ns. Only the maxima are printed, so the transitions are reported
  as turning off / on up to them (defined here).
* MR21 OP[3:0] (the optional function support bits, read-only) are chosen by `Options::optional_functions` (vendor choice, 0 by default).

## Mode registers and FSP (`§6`, `§7.6`)
MRW-1 (MA) + MRW-2 (OP), tMRW / tMRD; MRR returns the register on DQ[7:0] UI 0-7 after RL + tWCK2DQO (BL16). FSP-WR selects which of the three physical copies an MRW writes;
FSP-OP selects the copy in use (Table 254); the switch takes tFC_Short / tFC_Long and needs a valid clock tCKFSPE / tCKFSPX (Table 256). Writing a read-only register is
ignored (Table 58 note 4); RFU bits written 1 are `MR(reserved)`.

## Training (`§4.2`)
ZQ: background (MR28 OP[5]=0) or command based (MPC start / latch, tZQCAL, tZQLAT, tZQRESET). CBT mode 1 (`§4.2.2.2`): MRW MR16 OP[5:4] != 0 with WCK static, DQ7 high
sampled by WCK enters; CA[6:0] is output on DQ[6:0] (CK rising or falling per MR16 OP[7]) asynchronously within tADR; DQ7 low exits. CBT mode 2 (MR13 OP[6], `§4.2.2.4`, Table 31,
`train.rs` `cbt2_pins`): DQ7 high, then each rising edge of DMI[0] latches DQ[6:0] into VREF(CA) (the WCK sampling of DMI[0] / DQ7 is treated as the edge itself, defined here). Rules: tDQ72DQ (strobe >= 250 ns
after DQ7 high), tDStrain / tDHtrain (DQ[6:0] stable max(5 ns, 12 nWCK) before the strobe and after it; DMI[0] high that long), tCBTRTW (next strobe max(20 ns, 12 nWCK) after DMI[0] low), tVREFCA (CA latched
>= 250 ns + 0.5 tCK after a strobe that moved the code by two or more steps, 200 ns + 0.5 tCK after a single step; the first update counts as long), tCA2DMIL (DMI[0] low >= 30 ns after the CBT command), CBT_mode (CA training before any
VREF(CA) setting), tCACD as in mode 1 (tCAENT is a mode 1 item). DQ[6:0] drive the captured CA only from a CS-high sample until DMI[0] goes low; DQ ODT and NT-ODT turn off within tCBTODTOFF (20 ns) of DQ7 high in both modes
(`odt_dq`). Not modelled: the WCK ODT 40 ohm of the training mode (no WCK termination output). WCK2CK leveling (`§4.2.5`), RDC (`§4.2.9`), WFF/RFF (`§4.2.10`).
VREF(CA)/VREF(DQ) codes are recorded (MR12/14/15); no analog behaviour.

## Data, DBI, DMI, link ECC (`§7.4.9`, `§7.4.10`, `§7.7.8`)
Masked write needs MWR; DMI = DM there (MR13 OP[5]=0, high = masked, defined here). DBI-DC for writes (MR3 OP[7]) and reads (MR3 OP[6]); DMI is DBI.
Link ECC (MR22 OP[5:4] write, OP[7:6] read) over the matrices of Tables 331/332 (`crates/lpddr5/src/ecc_tables.rs` is generated from the specification
numbers by `tools/lpddr5/gen_ecc.py`): the write parity stream on RDQS_t is decoded per BL16 and lane, a single-bit error is corrected, a double error is
counted (`Device::ecc_errors()`); the read parity stream is driven on DMI.

Data copy functions (`§7.7.2`, `§7.7.3`; MR21 OP[0..3] and OP[7] are the read-only support bits, `Options::optional_functions`, a vendor choice defined here; OP[4] / OP[5] / OP[6] enable; a function that is not supported is "don't care"):
* Write data copy (Tables 308 / 309): DC0-DC3 on the CAS (they ride on the CAS(WS_WR), Table 361 note 2, or are a standalone CAS while synchronized) flag the groups of eight UIs of the next plain WR / WR32 that carry only the
  reference byte S[7:0] (S_j on DQ0 / DQ8 in UI j); the die writes 0xFF / 0x00 on all eight DQs of the byte in UI j, DQ[7:1] / DQ[15:9] are don't care (no X check). The recovered data goes on to the link ECC and the memory;
  a hit group carries no write DBI (defined here). Rules: `WDC_mode` (operands while MR21 OP[4] = 0 or unsupported), `DC_seq` (the operands are followed by a masked write or a read, defined here).
* Write X (Table 311): CAS(WRX, WXSA, WXSB) and a WR write 0x00 / 0xFF to each byte lane (steered by WXSA / WXSB when MR21 OP[7] = 1; zero only when 0) with the timing of a write, no data, no WCK2CK synchronization needed and the
  synchronization state untouched. Rule `WRX_mode` (WRX while MR21 OP[6] = 0 or unsupported; WXSA / WXSB high while MR21 OP[7] = 0). The tWR2WCK WCK level requirement is not checked.
* Read data copy (Tables 308 / 310, §7.7.2.3): with MR21 OP[5] a group of eight UIs whose bytes are all 0x00 / 0xFF returns S on DQ0 / DQ8, DQ[7:1] / DQ[15:9] low, and the flag on DMI at the first UI of the group; with read DBI on, DQ[7:1] of that UI are
  all ones (more than four) and the DMI bit is the copy flag, else the DBI bit. The RL / read latency set is the one of read DBI (Table 65). Defined here: it is not combined with the read link ECC (which owns DMI).
