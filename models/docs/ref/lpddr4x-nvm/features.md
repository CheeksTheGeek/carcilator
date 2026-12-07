<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD326-4A for internal use; the specification itself is not reproduced. -->
# LPDDR4X-NVM behaviour, rule by rule (JESD326-4A)

Citations are `§clause Table/Figure (p.N)`; N is the printed page. "defined here" marks a value or reading the standard leaves open; each is
listed again in docs/design/lpddr4x-nvm.md (LD6, LD10) and implemented in `crates/lpddr4x-nvm`.

## 1. What the device is

Dual-port NVM: a **read-only** LPDDR4X port and a read-write QSPI port (§1 p.1, §3 p.8). The banks are split between the ports by the Bank
Allocation Register (§3.2.1 p.10: a 1 in BAR.x gives bank x to the LPDDR4X port, a 0 to the SPI port). 128 Mb .. 32 Gb, 8 banks, 32 B (BL16) or
64 B (BL32) rows (§3.1 Table 2 p.9). READ-ID byte 7 says which of four read transactions the part supports (Table 135 p.155); the specification
expects one per part (§3 p.9). Optional sub-bank architecture (§2.1 p.2): not modelled (one state per bank).

## 2. LPDDR4X port

### 2.1 Reads (§4.1-4.4)
* **Legacy JEDEC READ** ACT-1 ACT-2 RD-1 CAS-2 (8 clocks), tRCD = 4 nCK, row closed after the data is retrieved (§4.1.1 p.36). BL16 and BL32.
* **Non-Volatile READ** NVR-1 NVR-2 (4 clocks), burst always starts at column 0, closed row, tRCN same bank, tRRDN other bank (§4.1.2 p.36, Table 53).
* **Modified JEDEC READ** ACT-1 ACT-2 RD-1 CAS-2, tRCD = max(MSV, 4 nCK), the row stays open (§4.1.3 p.36); **with PRE-ACTIVATE** PRE ACT-1 ACT-2 RD-1 CAS-2,
  tRC 10 nCK, tRRD 6 (§4.1.4, Table 53). RD-1 / CAS-2 without a fresh ACT to the same open row is legal (Modified).
* Row/column/bank assembled from Table 96; SPI address translation Tables 136-139 (§10.5). Burst start orders: Tables 16, 17. RL from MR2 / Table 63; the
  first data is RL after the last rising edge of the read command (§4.4 p.43); preamble 2 tCK static or toggling (MR1 OP3), postamble 0.5 / 1.5 tCK (MR1 OP7)
  (§4.3 p.42); no burst interrupt, no auto-precharge, no precharge command, no refresh (the array is non-volatile).
* **ECCO** (§4.1.5, §10.7): with MR3 OP6 = 1 two ECC syndrome bits per beat follow the data (Tables 141/142): beat j of the burst drives
  ECCO[0] = ECC byte (j/4) bit 2(j mod 4), ECCO[1] = bit 2(j mod 4)+1 of the interleaved ECC stored by the SPI interleaved program. ECCO is Hi-Z with OP6 = 0.
* **MRR** (§4.10): BL16, DQ[7:0] = register on the first four UIs (Table 64), DQ[15:8] and ECCO valid; **MRW** (§4.11); tMRR, tMRW, tMRD, tMRRI (Table 65), MRR/MRW
  spacing (Table 67). Writes to read-only registers have no effect (§4.11 p.70).
* A read of a bank allocated to the SPI port (BAR bit 0) is a **BAR violation**: the data is invalid (model: X) and INT_n asserts within tIOT (§11 Table 143,
  Figure 115). Not a host timing violation: counted as a device-detected event.

### 2.2 Training (§3.2.3, §4.12-4.17, §4.20)
* **VRCG** MR13 OP3: only DES until tVRCG_ENABLE / tVRCG_DISABLE (Table 68). **VREFCA** MR12 (Table 38): the step times VREF_time-Short / Middle / Long (Table 69) are
  the minimum waits the host owes before the next VREF MRW and before CKE low; analog tolerances are not simulated.
* **CBT** (§4.14): MRW MR13 OP0 = 1, tMRD, CKE low (clock valid tCKELCK, tDQSCKE strobe level before, FSP-OP flips to the alternate set point), first DQS edge after tCAENT,
  DQ[6:0] sampled at DQS_t[0]/DQS_c[0] crossings sets the temporary VREFCA (Table 70; setup/hold tDStrain/tDHtrain 2 ns), tVREFCA_LONG/SHORT to settle, CA[5:0] captured
  when CS is high at a CK edge and reflected asynchronously on DQ[13:8] (Table 71, tADR), CKE high exits (FSP-OP flips back, training values are discarded, tXCBT_*), then MRW MR13 OP0 = 0.
* **FSP** (§4.15): MR1 OP3/OP7, MR2, MR3 OP0/OP6/OP[5:3], MR11, MR12, MR22 are pairs (Table 73); tFC_Short/Middle/Long after an MR13 OP7 change by VREFCA step class
  (Table 76), tCKFSPE / tCKFSPX clock validity.
* **RD DQ calibration** (§4.16): MPC OP[6:0] = 1000011 + CAS-2 returns MR32 then MR40 (little endian, low bit first) on every DQ, inverted per bit by MR15/MR20, ECCO[x]
  never inverted (Table 79); no ECC output function runs during calibration (MR15 note 3). tRTRRD / tCCD (Table 83).
* **Read preamble training** (§4.17): MR13 OP1 = 1: the device drives DQS_t low / DQS_c high within tSDO and holds it until an MPC RD DQ Cal; only MPC RD DQ Cal is legal until OP1 = 0.
* **ZQ** (§4.20): MPC ZQCal Start (OP 1001111) / Latch (1010001), tZQCAL >= 1 us between them, tZQLAT of DES after the latch, MR10 OP0 reset with tZQRESET; the pull-up / PDDS /
  CA ODT fields may not change while a calibration runs. **Temperature** MR4 (§4.19): BUSY for up to tTEMP after the SPI TEMP_SENSE write; MR4 invalid meanwhile.
* **ODT** MR11 / MR22 (§4.22, Table 90): CA/CK/CS termination state follows Table 90; the model records the state (resistances not simulated), tODTUP.

### 2.3 Power (§3.3, §4.24, §4.25)
Power-down by CKE low (not during MRR, MRW, a read burst, VREF changes, CBT entry/exit, VRCG changes), tCKE, tCMDCKE, tCKELCK, tCSCKE, tCKELCS, tCKCKEH, tXP, tCSCKEH, tCKEHCS,
tMRWCKEL, tZQCKE, read-to-CKE-low (Figures 72, 74). Clock stop / frequency change rules of §4.25 (conditions as rules `CK(change)`).
DEVRST_n resets everything and terminates embedded operations (§3.3.2); LP4RST_n resets the Table 7 registers only (§3.3.3); init sequence and Table 5 timings (§3.3.1).

## 3. SPI port (§10)

* Mode 0 only (CPOL = CPHA = 0): CK low when CS# falls, inputs latched on the rising edge, outputs after the falling edge (§10.1 Table 132). Timings Table 133 (rules tSPI_CK ... tIHD;
  tOV / tOHD / tOCSHD / tOCSHT are device outputs).
* Transactions: 8-bit command, 3- or 4-byte address, latency, data (§10.3.1). Mandatory commands (Table 134): Read SFDP 5Ah, Read Zero Latency 03h, Read ID 9Fh, Read Status 05h,
  Write Enable 06h, Write Disable 04h, Erase (code in SFDP; **0xDC defined here**), Read Any Register 65h, Write Any Register 71h, Program 12h (1S-1S-1S) and 34h (1S-1S-4S), Read Fast 6Ch (1S-1S-4S).
* Program fills the program buffer and copies it to the aligned page at CS# high; unspecified bytes keep their value (§10.3.2.8). Erase makes the whole sector ones (§10.3.2.9). Both need WEL (§10.3.2.4);
  status BUSY while they run; the Read-ID database (Table 135) and register map (Table 140, §10.6) as defined in LD10.
* Interleaved operations (§10.7, IOR bit0): 8 data bytes + 1 ECC byte per group in Program and Read; the ECC byte is what the LPDDR4X port outputs on ECCO.
* INT_n (§11): ICR enables, ISR sticky; mandatory source = BAR violation (an array access on a port that does not own the bank); tIOT <= 100 ns.

## 4. Spec silences and inconsistencies found (kept; the model follows the choice named)

1. Table 96 vs §4.1.6 vs Table 126: ACT-2 CA0/CA1 (row bits vs H/H); Table 126 ACT-1 CA1 = H at N+8. Table 96 + positional decode (LD7).
2. Table 3 prints ECCO at MR3 OP[7:6]; Table 21 OP6. OP6.
3. Table 1 prints SPI_CK_n; the figures and §10 say SPI_CK.
4. Table 135 byte 11 range text (tSPR = n x 10^m us) is unclear ("0 to 310 s"): decoded as (n) x 10^m us, m 0..7 (defined here); Config.msv.tspr_us carries the value in us.
5. The SPI Status Register bit positions, SFDP content, register addresses, BAR reset value, program/erase times: manufacturer / SFDP specific (LD10).
6. tCKEHDQS (Table 72) is printed as a bare 10 ns "minimum delay from CKE high to strobe high impedance"; kept as a host minimum before DQS edges.
7. §4.2 Table 53 gives no tCCD / tRCN for combinations across protocols; per protocol only (one protocol per part).
8. "tCKb" boot clock: the model does not enforce it (gap); the standard bounds it only by the 18 ns tester minimum.
10. ECCO during RD DQ calibration: §4.16.1 says the pattern is driven on ECCO "even if ECCO is enabled", §4.17 says "even if ECCO is enabled in the device mode register", MR40 note 3
    says it is not transmitted on ECCO when MR3 OP6 = 0. The explicit note (MR40 note 3) is followed: pattern on ECCO only with MR3 OP6 = 1, never inverted (defined here).
11. MR3-OP6 = 0 and MRR: ECCO is Hi-Z (Figures 11-14 notes), "driven to a valid level" during MRR (Table 64 note 3): defined here as Hi-Z when OP6 = 0, 0 when OP6 = 1.
9. Table 3 default CA ODT etc. are "MR11 OP[6:4] = 000, VREFCA = 011101 range 1" (consistent with Tables 35, 37).
