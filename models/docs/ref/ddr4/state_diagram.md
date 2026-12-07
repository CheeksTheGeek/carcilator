<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD79-4C for internal use; the specification itself is not reproduced. -->

# DDR4 simplified state diagram, basic functionality, reset/initialization

Source: JESD79-4C chapter 3 (sections 3.1 to 3.3.3), printed pp. 10-15.
Page citation convention: printed page N (PDF page = N + 8).

## 1. Simplified state diagram (JESD79-4C §3.1 Figure 6, p.10; Table 11, p.11)

The spec states the diagram is only an overview: multi-bank situations, ODT enable/disable and some other events are not captured in full detail (§3.1, p.10).
The figure is graphical; the transitions below were read from the page image. Where the arrow endpoints in the cluttered upper-middle region are ambiguous it is flagged "(ambiguous)".

### 1.1 Command abbreviations (Table 11, p.11)

| Abbrev | Function |
|---|---|
| ACT | Activate |
| PRE | Precharge |
| PREA | Precharge all |
| MRS | Mode register set |
| REF | Refresh (fine granularity refresh included) |
| TEN | Boundary scan (connectivity test) mode enable |
| Read | RD, RDS4, RDS8 |
| Read A | RDA, RDAS4, RDAS8 |
| Write | WR, WRS4, WRS8, with or without CRC |
| Write A | WRA, WRAS4, WRAS8, with or without CRC |
| RESET_n | Start RESET procedure |
| PDE | Enter power-down |
| PDX | Exit power-down |
| SRE | Self-refresh entry |
| SRX | Self-refresh exit |
| MPR | Multi purpose register |

Diagram legend: thin arrow = command sequence (externally commanded transition); bold dashed arrow = automatic sequence (taken without a command when the operation completes).

### 1.2 States (23 nodes drawn in Figure 6)

| # | State (label in figure) | Notes |
|---|---|---|
| 1 | Power Applied | Entry point (arrow from outside). |
| 2 | Power On | |
| 3 | Reset Procedure | Target of RESET from any state. |
| 4 | Connectivity Test | Boundary scan / connectivity test mode. |
| 5 | Initialization | Mode-register initialization phase. |
| 6 | ZQ Calibration | |
| 7 | MPSM (left instance) | Maximum power saving mode. |
| 8 | MPSM (right instance) | Second drawn MPSM circle; same label. Treated as the same state drawn twice (ambiguous). |
| 9 | IVREFDQ, RTT, Etc | MRS-programmed items reachable from PDA mode. |
| 10 | PDA mode | Per-DRAM addressability. |
| 11 | MRS, MPR, Write Leveling, VrefDQ training | One circle; the training/MPR modes entered from Idle. |
| 12 | Self Refreshing | |
| 13 | Refreshing | |
| 14 | Idle | Central hub. |
| 15 | Precharge Power Down | |
| 16 | Activating | |
| 17 | Active Power Down | |
| 18 | Bank Active | |
| 19 | Writing (no auto-precharge) | |
| 20 | Reading (no auto-precharge) | |
| 21 | Writing (with auto-precharge, reached by WriteA) | Second "Writing" circle, lower row. |
| 22 | Reading (with auto-precharge, reached by ReadA) | Second "Reading" circle, lower row. |
| 23 | Precharging | |

### 1.3 Transitions (Figure 6, p.10)

Legend for column "Kind": C = command sequence (thin arrow), A = automatic sequence (bold dashed arrow).

| # | From | To | Trigger | Kind |
|---|---|---|---|---|
| 1 | Power Applied | Power On | none labelled (power applied) | C |
| 2 | Power On | Reset Procedure | none labelled | C |
| 3 | Power On | Connectivity Test | TEN | C |
| 4 | Reset Procedure | Connectivity Test | no label printed on this arrow (arrowhead at Connectivity Test; presumably TEN, not stated) | C |
| 5 | Connectivity Test | Reset Procedure | RESET (RESET_n) | A (bold arrow) |
| 6 | any state | Reset Procedure | RESET (RESET_n) | C |
| 7 | Initialization | ZQ Calibration | ZQCL | C |
| 8 | ZQ Calibration | Idle | none (completion of calibration) | A |
| 9 | Idle | ZQ Calibration | ZQCS or ZQCL (bidirectional thin line labelled "ZQCS,ZQCL" between Idle and ZQ Calibration) | C |
| 10 | Idle | Refreshing | REF | C |
| 11 | Refreshing | Idle | none (refresh completion) | A |
| 12 | Idle | Self Refreshing | SRE | C |
| 13 | Self Refreshing | Idle | SRX | C |
| 14 | Self Refreshing | Self Refreshing | CKE_L (CKE held low, self loop) | C |
| 15 | Idle | Precharge Power Down | PDE | C |
| 16 | Precharge Power Down | Idle | PDX | C |
| 17 | Precharge Power Down | Precharge Power Down | CKE_L (self loop) | C |
| 18 | Idle | Activating | ACT | C |
| 19 | Activating | Bank Active | none (automatic) | A |
| 20 | Bank Active | Active Power Down | PDE | C |
| 21 | Active Power Down | Bank Active | PDX | C |
| 22 | Active Power Down | Active Power Down | CKE_L (self loop) | C |
| 23 | Bank Active | Writing | Write | C |
| 24 | Writing | Writing | Write (self loop, back-to-back writes) | C |
| 25 | Writing | Bank Active | none (automatic, burst completes) | A |
| 26 | Writing | Reading | Read | C |
| 27 | Reading | Writing | Write | C |
| 28 | Bank Active | Reading | Read | C |
| 29 | Reading | Reading | Read (self loop) | C |
| 30 | Reading | Bank Active | none (automatic, burst completes) | A |
| 31 | Bank Active | Writing (auto-precharge) | WriteA | C |
| 32 | Bank Active | Reading (auto-precharge) | ReadA | C |
| 33 | Writing | Writing (auto-precharge) | WriteA | C |
| 34 | Writing | Reading (auto-precharge) | ReadA | C |
| 35 | Reading | Reading (auto-precharge) | ReadA | C |
| 36 | Reading | Writing (auto-precharge) | WriteA | C |
| 37 | Bank Active | Precharging | PRE, PREA | C |
| 38 | Writing | Precharging | PRE, PREA | C |
| 39 | Reading | Precharging | PRE, PREA | C |
| 40 | Writing (auto-precharge) | Precharging | none (automatic) | A |
| 41 | Reading (auto-precharge) | Precharging | none (automatic) | A |
| 42 | Precharging | Idle | none (automatic, long dashed arrow along bottom/left) | A |
| 43 | Idle | MPSM | MRS (entry into maximum power saving mode) | C |
| 44 | MPSM | Idle | SRX w/ NOP (exit) | C |
| 45 | Idle (via PDA mode circle region) | MPSM (right instance) | MRS (ambiguous endpoint) | C |
| 46 | MPSM (right instance) | Idle / PDA region | SRX w/ NOP (ambiguous endpoint) | C |
| 47 | Idle | PDA mode | MRS with DQ0 = Low (bidirectional thin line between Idle and PDA mode, label "MRS w/ DQ0=Low") | C |
| 48 | PDA mode | IVREFDQ, RTT, Etc | MRS with DQ low (label printed "MRS w/ Q=Low", i.e. DQ0 low as in PDA) | C |
| 49 | IVREFDQ, RTT, Etc | PDA mode | none (dashed vertical arrow, automatic) | A |
| 50 | Idle | MRS, MPR, Write Leveling, VrefDQ training | MRS (entry; no separate labelled arrow, the bold dashed arrow shows automatic return) | C |
| 51 | MRS, MPR, Write Leveling, VrefDQ training | Idle | none (automatic, bold dashed arrow into Idle) | A |

Counts: 23 states, 51 transitions (including 6 self-loops/any-state edges as listed). The Initialization state has no incoming arrow drawn in Figure 6 (Reset Procedure -> Initialization is not drawn). Rows 43-51 are the least certain because the labels in the upper cluster overlap; the normative detail is in the MRS/MPSM/PDA sections of the spec.

## 2. Basic functionality summary (§3.2, p.11)

- Organisation: x4/x8 = 16 banks = 4 bank groups x 4 banks; x16 = 8 banks = 2 bank groups x 4 banks.
- 8n prefetch architecture: one read or write = one 8n-bit-wide, four-clock data transfer at the internal core = eight n-bit-wide, half-clock transfers at the I/O pins (two data words per clock).
- Accesses are burst oriented: start at a selected location and continue for BL8 or a chopped burst of 4 (BC4) in a programmed sequence.
- Operation starts with ACTIVATE. Address bits sampled with ACT select bank group (BG0-BG1 in x4/x8, BG0 only in x16), bank (BA0-BA1) and row (A0-A17; see §2.8 Addressing, summarised in pinout.md).
- Address bits sampled with Read/Write select the starting column, auto-precharge (A10), and BC4 vs BL8 on the fly (A12) if enabled in the mode register.
- The device must be powered up and initialised in the predefined manner (§3.3) before normal operation.

## 3. RESET and initialization (§3.3, pp.11-14)

### 3.1 Required default MR values (§3.3, p.11)

To prevent improper functioning during power-up/reset, these MR settings are to be at the stated defaults:

| Function | Location | Required value |
|---|---|---|
| Gear down mode | MR3 A[3] | 0 = 1/2 rate |
| Per-DRAM addressability | MR3 A[4] | 0 = disable |
| Max power saving mode | MR4 A[1] | 0 = disable |
| CS to command/address latency | MR4 A[8:6] | 000 = disable |
| CA parity latency mode | MR5 A[2:0] | 000 = disable |
| Hard post package repair | MR4 A[13] | 0 = disable |
| Soft post package repair | MR4 A[5] | 0 = disable |

### 3.2 Power-up initialization sequence (§3.3.1, pp.11-12; Figure 7, p.13)

Step 1 (power application, p.11-12):
- Apply power. RESET_n and TEN are recommended to be kept below 0.2 x VDD; all other inputs may be undefined.
- RESET_n must be held below 0.2 x VDD for at least 200 us with stable power.
- TEN must be held below 0.2 x VDD for at least 700 us with stable power.
- CKE must be pulled Low at any time before RESET_n is de-asserted, with minimum 10 ns (before de-assertion).
- Power voltage ramp from 300 mV to VDD min must take no more than 200 ms (see §3.3.2). During the ramp VDD >= VDDQ and (VDD - VDDQ) < 0.3 V.
- VPP must ramp at the same time as or earlier than VDD, and VPP must be >= VDD at all times.
- Condition set A (all must hold): VDD and VDDQ driven from a single power converter output; voltage on all pins other than VDD, VDDQ, VSS, VSSQ is <= VDDQ and VDD on the high side and >= VSSQ and VSS on the low side; VTT is limited to 0.76 V max once the power ramp is finished; VrefCA tracks VDD/2.
- Alternative condition set B (the text joins A and B with "or"): apply VDD without slope reversal before or at the same time as VDDQ; apply VDDQ without slope reversal before or at the same time as VTT and VrefCA; apply VPP without slope reversal before or at the same time as VDD; voltage on all pins other than VDD, VDDQ, VSS, VSSQ is <= VDDQ and VDD on the high side and >= VSSQ and VSS on the low side.

Remaining steps (p.12):

| Step | Action and conditions |
|---|---|
| 2 | After RESET_n is de-asserted, wait a further 500 us until CKE becomes active. The DRAM performs internal initialization during this time, independent of external clocks. |
| 3 | Clocks (CK_t, CK_c) must be started and stable for at least 10 ns or 5 tCK, whichever is larger, before CKE goes active. CKE is synchronous, so setup time tIS to the clock must be met. A Deselect command must be registered (with tIS setup) at clock edge Td. Once CKE is registered High after reset it must stay High continuously until initialization finishes, including expiry of tDLLK and tZQinit. |
| 4 | The on-die termination is kept high-impedance while RESET_n is asserted and after RESET_n de-assertion until CKE is registered High. The ODT input may be undefined until tIS before CKE is registered High. When CKE is registered High, ODT may be statically held Low or High; if RTT_NOM is to be enabled in MR1, ODT must be statically Low. In all cases ODT stays static until initialization finishes, including expiry of tDLLK and tZQinit. |
| 5 | After CKE is registered High, wait at least tXPR before the first MRS. tXPR = max(tXS, 5 nCK). |
| 6 | MRS to MR3 (BG0 = Low, BA1 = High, BA0 = High), all application settings. |
| 7 | MRS to MR6 (BA0 = Low, BG0 = High, BA1 = High). |
| 8 | MRS to MR5 (BA1 = Low, BG0 = High, BA0 = High). |
| 9 | MRS to MR4 (BA1 = Low, BA0 = Low, BG0 = High). |
| 10 | MRS to MR2 (BG0 = Low, BA0 = Low, BA1 = High). |
| 11 | MRS to MR1 (BG0 = Low, BA1 = Low, BA0 = High). |
| 12 | MRS to MR0 (BG0 = Low, BA1 = Low, BA0 = Low). |
| 13 | Issue ZQCL to start ZQ calibration. |
| 14 | Wait for both tDLLK and tZQinit to complete. |
| 15 | The device is now ready for read/write training (including VrefDQ training and write leveling). |

MR load order is therefore MR3, MR6, MR5, MR4, MR2, MR1, MR0, then ZQCL.

Figure 7 timing relations (p.13, text-extracted only; waveform not transcribed): 200 us (RESET_n low with stable VDD/VDDQ), 500 us (after RESET_n de-assertion), 10 ns (CKE low before RESET_n high), tIS around CKE/ODT/CMD at Td, then tXPR, then MRS commands separated by tMRD (three tMRD gaps between four MRS drawn), then tMOD before ZQCL, then tZQinit and tDLLK running to Tk. Note 1: from Td until Tk, DES commands must be applied between the MRS and ZQCL commands. Note 2: MRS commands must be issued to all mode registers that have defined settings. ODT is static Low if RTT_NOM is enabled at time Tg, otherwise static High or Low. The figure draws four MRS boxes as examples ("MRx"); the step list above is the full sequence of seven MRS commands.

### 3.3 VDD slew rate at power-up (§3.3.2, Table 12, p.14)

| Symbol | Min | Max | Unit | Note |
|---|---|---|---|---|
| VDD_sl | 0.004 | 600 | V/ms | measured between 300 mV and 80 % of VDD minimum; 20 MHz band-limited measurement |
| VDD_on | (none) | 200 | ms | maximum time to ramp VDD from 300 mV to VDD minimum |

### 3.4 Reset initialization with stable power (§3.3.3, p.14; Figure 8, p.14)

1. Assert RESET_n below 0.2 x VDD whenever a reset is needed (all other inputs may be undefined). RESET_n must be held for at least tPW_RESET. CKE is pulled Low before RESET_n is de-asserted (minimum 10 ns).
2. Follow steps 2 to 10 of the power-up sequence (§3.3.1): 500 us wait after RESET_n high, clocks stable (10 ns or 5 tCK) and tIS-qualified CKE/DES, ODT static, wait tXPR, then MRS to MR3, MR6, MR5, MR4, MR2 (step 10 of the list above ends at MR2).
3. The reset sequence is then complete and the device is ready for read/write training (including VrefDQ training and write leveling).

Note the spec text for reset with stable power says "steps 2 to 10" only. Figure 8 nevertheless draws the same trailing sequence as Figure 7 (MRS x4, tMOD, ZQCL, tZQinit, tDLLK). Whether the intent is to also issue MR1, MR0 and ZQCL after a reset is not stated in the text; see UNRESOLVED. Figure 8 shows tPW_RESET in place of the 200 us of Figure 7, and 500 us after RESET_n de-assertion.

## UNRESOLVED

- §3.1 Figure 6 rows 43-51 (MPSM, PDA mode, IVREFDQ/RTT, MRS/MPR training entry arrows): overlapping labels make exact from/to endpoints ambiguous; second MPSM instance purpose unclear.
- §3.1 Figure 6 row 4 (Reset Procedure -> Connectivity Test): arrow has no label.
- §3.1 Figure 6: no arrow from Reset Procedure to Initialization is drawn.
- §3.3.3 step 2 says steps 2 to 10 only (stops at MR2), yet Figure 8 shows the full MRS/ZQCL sequence; the numeric limits for tPW_RESET, tMRD, tMOD, tZQinit, tXS, tDLLK are not in these sections (they are in the AC timing tables; not extracted here).
- Figure 7 / Figure 8 waveforms are not transcribed; only the stated labels and notes.
