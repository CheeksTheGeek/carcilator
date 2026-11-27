<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD79-4C for internal use; the specification itself is not reproduced. -->
# DDR4 command truth table and CKE truth table

Sources: JESD79-4C §4.1 Table 35 (p.29), §4.2 Table 36 (p.30). Page convention: the "Page N" line in the pdftotext output is the page header (it precedes that page's content); PDF page index = printed page + 8. Machine-readable form: `commands.toml`.

Legend: H/L = logic level; X = don't care (may float); V = any defined level (H or L); BG/BA = bank group/bank address; RA/CA = row/column address; OP = mode register opcode; BC_n = burst chop. Global notes 1-4 apply to the whole table; note 5 applies to all Read/Write commands.

## How to decode

1. Sample CKE (previous and current edge), CS_n, ACT_n, RAS_n/A16, CAS_n/A15, WE_n/A14 at each rising CK edge.
2. CS_n = H means DES (nothing registered); everything else is X.
3. CS_n = L and ACT_n = L means ACTIVATE. Then RAS_n/A16, CAS_n/A15, WE_n/A14 are NOT command pins; they carry row address bits A16, A15, A14. (Note 1)
4. CS_n = L and ACT_n = H: the three pins are RAS_n, CAS_n, WE_n and select the command:

| RAS_n | CAS_n | WE_n | Command |
|---|---|---|---|
| L | L | L | MRS (BG/BA select MR0-MR6; the opcode is on A-pins) |
| L | L | H | REF (or SRE if CKE falls H->L at the same edge) |
| L | H | L | PRE / PREA (A10 = L single bank, H all banks) |
| L | H | H | RFU |
| H | L | L | WR family (A10 = AP, A12/BC_n picks BL, see below) |
| H | L | H | RD family |
| H | H | L | ZQCL / ZQCS (A10 = H long, L short) |
| H | H | H | NOP |

5. Read/Write variants: A10/AP = H adds auto precharge. A12/BC_n distinguishes on-the-fly burst length: L = BC4 (S4 variants), H = BL8 (S8 variants), V = the fixed-burst forms (WR/WRA/RD/RDA, where MR0 A1:A0 already fixes BL8 or BC4). Column address is on A9-A0 (CA); BG/BA select the bank.
6. MRS: BG1 must be 0 and BG0,BA1,BA0 select the register (see mode_registers.md); A17 is reserved (note 12).
7. CKE transitions (SRE, SRX, PDE, PDX) use CS_n = H deselect or REF; see the CKE table.

## Table 35 - Command truth table

Columns: CKE prev/cur; CS_n; ACT_n; RAS_n/A16; CAS_n/A15; WE_n/A14; BG0-1; BA0-1; C2-C0; A12/BC_n; A17,A13,A11; A10/AP; A9-A0; NOTE.

| Function | Abbr | CKE prev | CKE cur | CS_n | ACT_n | RAS_n/A16 | CAS_n/A15 | WE_n/A14 | BG | BA | C2-C0 | A12/BC_n | A17,A13,A11 | A10/AP | A9-A0 | NOTE |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| Mode Register Set | MRS | H | H | L | H | L | L | L | BG | BA | V | OP | OP | OP | OP | 12 |
| Refresh | REF | H | H | L | H | L | L | H | V | V | V | V | V | V | V | |
| Self Refresh Entry | SRE | H | L | L | H | L | L | H | V | V | V | V | V | V | V | 7,9 |
| Self Refresh Exit (a) | SRX | L | H | H | X | X | X | X | X | X | X | X | X | X | X | 7,8,9,10 |
| Self Refresh Exit (b) | SRX | L | H | L | H | H | H | H | V | V | V | V | V | V | V | 7,8,9,10 |
| Single Bank Precharge | PRE | H | H | L | H | L | H | L | BG | BA | V | V | V | L | V | |
| Precharge all Banks | PREA | H | H | L | H | L | H | L | V | V | V | V | V | H | V | |
| RFU | RFU | H | H | L | H | L | H | H | RFU | RFU | RFU | RFU | RFU | RFU | RFU | |
| Bank Activate | ACT | H | H | L | L | RA(A16) | RA(A15) | RA(A14) | BG | BA | V | RA(A12) | RA(A17,A13,A11) | RA(A10) | RA(A9-A0) | |
| Write (fixed BL8 or BC4) | WR | H | H | L | H | H | L | L | BG | BA | V | V | V | L | CA | 5 |
| Write (BC4, OTF) | WRS4 | H | H | L | H | H | L | L | BG | BA | V | L | V | L | CA | 5 |
| Write (BL8, OTF) | WRS8 | H | H | L | H | H | L | L | BG | BA | V | H | V | L | CA | 5 |
| Write + auto precharge (fixed) | WRA | H | H | L | H | H | L | L | BG | BA | V | V | V | H | CA | 5 |
| Write + AP (BC4, OTF) | WRAS4 | H | H | L | H | H | L | L | BG | BA | V | L | V | H | CA | 5 |
| Write + AP (BL8, OTF) | WRAS8 | H | H | L | H | H | L | L | BG | BA | V | H | V | H | CA | 5 |
| Read (fixed BL8 or BC4) | RD | H | H | L | H | H | L | H | BG | BA | V | V | V | L | CA | 5 |
| Read (BC4, OTF) | RDS4 | H | H | L | H | H | L | H | BG | BA | V | L | V | L | CA | 5 |
| Read (BL8, OTF) | RDS8 | H | H | L | H | H | L | H | BG | BA | V | H | V | L | CA | 5 |
| Read + auto precharge (fixed) | RDA | H | H | L | H | H | L | H | BG | BA | V | V | V | H | CA | 5 |
| Read + AP (BC4, OTF) | RDAS4 | H | H | L | H | H | L | H | BG | BA | V | L | V | H | CA | 5 |
| Read + AP (BL8, OTF) | RDAS8 | H | H | L | H | H | L | H | BG | BA | V | H | V | H | CA | 5 |
| No Operation | NOP | H | H | L | H | H | H | H | V | V | V | V | V | V | V | 10 |
| Device Deselected | DES | H | H | H | X | X | X | X | X | X | X | X | X | X | X | |
| Power Down Entry | PDE | H | L | H | X | X | X | X | X | X | X | X | X | X | X | 6 |
| Power Down Exit | PDX | L | H | H | X | X | X | X | X | X | X | X | X | X | X | 6 |
| ZQ Calibration Long | ZQCL | H | H | L | H | H | H | L | V | V | V | V | V | H | V | |
| ZQ Calibration Short | ZQCS | H | H | L | H | H | H | L | V | V | V | V | V | L | V | |

Counts: 26 distinct commands (SRX printed as two sub-rows, so 27 table rows).

Remarks:
- In the RFU row only CS_n, ACT_n, RAS_n, CAS_n, WE_n are given (L,H,L,H,H); all remaining columns print "RFU". The RAS/CAS/WE = L,H,H encoding is reserved.
- The "5" under RD/WR rows is implied by header item (b), not printed per row.
- Rows have no explicit A-pin requirement for NOP/REF/ZQ besides what is shown; A10 is the only discriminator between PRE/PREA and ZQCL/ZQCS.
- Decode summary for the MPR-relevant A-pins in RD/WR: A12/BC_n and A10/AP as above; MPR reads additionally ignore A10 and other pins (see mode_registers.md).

### Table 35 notes (paraphrased)

1. Commands are defined by CS_n, ACT_n, RAS_n/A16, CAS_n/A15, WE_n/A14 and CKE at the rising CK edge. MSBs of BG/BA/RA/CA are density/configuration dependent. ACT_n=H: the three pins are RAS_n/CAS_n/WE_n; ACT_n=L: they are address bits A16/A15/A14.
2. RESET_n is an asynchronous active-low reset only and must be H during any function.
3. BG and BA select the bank in a bank group; for MRS they select the mode register.
4. V = H or L (a defined level); X = any level including undefined/floating.
5. Burst reads/writes cannot be terminated or interrupted; fixed vs on-the-fly BL is defined by MRS.
6. Power-down does not perform refresh.
7. ODT state does not affect this table; ODT is unavailable in self refresh.
8. The controller must guarantee a synchronous self refresh exit.
9. VPP and VREF (VrefCA) must be maintained during self refresh.
10. NOP should be used when the DRAM is in Gear Down mode and when exiting Max Power Saving mode.
11. See the CKE truth table for CKE transitions.
12. During MRS, A17 is reserved for future use and depends on device density/configuration.

(JESD79-4C §4.1 Table 35 (p.29).)

## Table 36 - CKE truth table (§4.2, p.30)

Command(N) = RAS_n, CAS_n, WE_n, CS_n registered at edge N; Action(N) is the result. CKE(N-1) = previous, CKE(N) = current.

| Current state | CKE(N-1) | CKE(N) | Command (N) | Action (N) | Notes |
|---|---|---|---|---|---|
| Power Down | L | L | X | Maintain Power-Down | 14,15 |
| Power Down | L | H | DESELECT | Power Down Exit | 11,14 |
| Self Refresh | L | L | X | Maintain Self Refresh | 15,16 |
| Self Refresh | L | H | DESELECT | Self Refresh Exit | 8,12,16 |
| Bank(s) Active | H | L | DESELECT | Active Power Down Entry | 11,13,14 |
| Reading | H | L | DESELECT | Power Down Entry | 11,13,14,17 |
| Writing | H | L | DESELECT | Power Down Entry | 11,13,14,17 |
| Precharging | H | L | DESELECT | Power Down Entry | 11,13,14,17 |
| Refreshing | H | L | DESELECT | Precharge Power Down Entry | 11 |
| All Banks Idle | H | L | DESELECT | Precharge Power Down Entry | 11,13,14,18 |
| All Banks Idle | H | L | REFRESH | Self Refresh Entry | 9,13,18 |

Footer line of the table: "For more details with all signals see the Command Truth Table" (note 10). Count: 11 rows.

### Table 36 notes (paraphrased)

1. CKE(N) = CKE at edge N; CKE(N-1) = previous edge.
2. Current state = state immediately prior to edge N.
3. Command(N) is the command at edge N, Action(N) its result; ODT not included.
4. States/sequences not shown are illegal or reserved unless described elsewhere.
5. ODT state does not affect the table; ODT unavailable in self refresh.
6. At any CKE transition (H->L or L->H) the CKE level must be held until 1 nCK before tCKEmin is satisfied, at which time CKE may change again.
7. DESELECT and NOP are as defined in the Command Truth Table.
8. On self refresh exit, DESELECT must be issued on every clock edge during tXS; Read or ODT commands only after tXSDLL is satisfied.
9. Self refresh can be entered only from the All Banks Idle state.
10. Must be a legal command per the Command Truth Table.
11. Only DESELECT is valid for power-down entry and exit.
12. Only DESELECT is valid for self refresh exit, except Gear Down mode and Max Power Saving exit where NOP is also allowed.
13. Self refresh cannot be entered during Read or Write operations; see §4.27 (Self-Refresh) and §4.28 (Power-Down) for restrictions.
14. Power-down does no refresh.
15. X means don't care (including floating around VREF) in self refresh and power-down, and applies to address pins.
16. VPP and VREF (VrefCA) must be maintained during self refresh.
17. If all banks are closed at the end of the read/write/precharge, Precharge Power-Down is entered; otherwise Active Power-Down.
18. Idle = all banks closed (tRP, tDAL etc. satisfied), no data bursts, CKE high, all earlier timings met (tMRD, tMOD, tRFC, tZQinit, tZQoper, tZQCS...) and self refresh/power-down exit parameters met (tXS, tXP...).

## UNRESOLVED

- Table 36 notes 4-7 and 10 (as footer only) are not referenced by any row; kept as printed.
- Nothing in Table 35 was ambiguous; verified against the PDF image (PDF p.37 = printed p.29).
