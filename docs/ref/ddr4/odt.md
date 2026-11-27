<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD79-4C for internal use; the specification itself is not reproduced. -->

# DDR4 On-Die Termination (ODT)

Source: JESD79-4C chapter 5 (§5 to §5.6.2), printed pp.166-179. Page citation convention: printed page N (PDF page = N + 8).
Analog/test-load electrical details are not recorded except where they define a digital parameter.

## 1. Overview (§5, p.166)

- ODT lets the DRAM change termination resistance per pin through the ODT pin, a Write command, or the default parking value set by MR.
- Pins terminated: DQ, DQS_t, DQS_c, DM_n for x4/x8; TDQS_t, TDQS_c for x8 when enabled via MR1 A11 = 1. For x16: DQU, DQL, DQSU_t/c, DQSL_t/c, DMU_n, DML_n.
- ODT is turned off and not supported in self-refresh (DRAM automatically disables termination and presents Hi-Z in self-refresh regardless of MR settings, §5.1 p.166).
- The ODT pin is ignored when MR1 RTT_NOM is disabled (MR1 {A10,A9,A8} = {0,0,0}) and in self-refresh (§5 p.166).
- Sub-sections: 5.1 control modes and state table, 5.2 synchronous ODT, 5.3 dynamic ODT, 5.4 asynchronous ODT, 5.5 ODT buffer disabled mode for power-down, 5.6 timing definitions.

## 2. ODT mode registers and state table (§5.1, pp.166-168)

### 2.1 States and controlling bits

The ODT mode has four states: data termination disable, RTT_WR, RTT_NOM, RTT_PARK. ODT mode is enabled if any of MR1 {A10,A9,A8}, MR2 {A10:A9} or MR5 {A8:A6} is non-zero; RTT is determined by those bits (§5.1 p.166).

| Resistance | Mode register bits | Where defined |
|---|---|---|
| RTT_NOM | MR1 A[10:8] | §5.3.1 p.172 (encodings in §3.5 MR1 table) |
| RTT_PARK | MR5 A[8:6] | §5.3.1 p.172 (encodings in §3.5 MR5 table) |
| RTT_WR | MR2 A[11:9] (dynamic ODT enabled when A11:A9 != 000) | Table 20 p.21 (§5.3.1 p.172 prints "A[9] or A[10]", a misprint) |

Supported effective RTT values: 240, 120, 80, 60, 48, 40, 34 ohm (§5.1 Table 107 text, p.168). Table 107 gives each as RZQ divided by 1 (240), 2 (120), 3 (80), 4 (60), 5 (48), 6 (40), 7 (34), with RZQ = 240 ohm +/-1 %, after ZQ calibration (Table 107, p.168). Voltage-point tolerance numbers (min/max in RZQ units at VOLdc/VOMdc/VOHdc) and the DQ-DQ mismatch limit (0 to 10 %, formula (RTTmax - RTTmin) / RTTnom x 100) are analog; not transcribed. The encoding of MR bits to resistance values is in the MR1/MR2/MR5 tables of §3.5 (not duplicated here).

### 2.2 Behaviour per state (p.166)

- RTT_WR: the rank being written provides termination regardless of the ODT pin level (when dynamic ODT/RTT_WR is enabled).
- RTT_NOM: the DRAM turns RTT_NOM on when it sees ODT asserted (unless disabled by MR1).
- RTT_PARK: default parked value from MR5, effective when the ODT pin is driven Low.
- Data termination disable: a DRAM that is driving read data after a READ command disables its termination at RL - X and keeps it off for BL/2 + X clocks. X = 2 for 1tCK preamble, 3 for 2tCK preamble.
- Priority (highest first): 1 data termination disable, 2 RTT_WR, 3 RTT_NOM, 4 RTT_PARK. Example: WRITE with ODT High gives RTT_WR, not RTT_NOM; a READ disables termination (driving mode) regardless of the ODT pin.

### 2.3 Table 106 - Termination state table (p.167)

| RTT_PARK (MR5 A8:A6) | RTT_NOM (MR1 A10:A9:A8) | ODT pin | DRAM termination state | Notes |
|---|---|---|---|---|
| Enabled | Enabled | High | RTT_NOM | 1,2 |
| Enabled | Enabled | Low | RTT_PARK | 1,2 |
| Enabled | Disabled | don't care (note 3) | RTT_PARK | 1,2 |
| Disabled | Enabled | High | RTT_NOM | 1,2 |
| Disabled | Enabled | Low | Hi-Z | 1,2 |
| Disabled | Disabled | don't care (note 3) | Hi-Z | 1,2 |

Notes (p.167):
1. During a read command the termination state is Hi-Z for a defined period, independent of the ODT pin and of the RTT_PARK/RTT_NOM MR settings (see ODT during read, §2.6 below).
2. If RTT_WR is enabled, RTT_WR is activated by a Write command for a defined period independent of the ODT pin and of the RTT_PARK/RTT_NOM settings (see dynamic ODT, §4 below).
3. If RTT_NOM is disabled via MRS, the ODT receiver power is turned off to save power.

Rows: 6.

## 3. Synchronous ODT mode (§5.2, pp.168-171)

Selected whenever the DLL is on and locked. It applies in these states (power-down definition): any bank active with CKE high, refresh with CKE high, idle with CKE high, active power-down, precharge power-down (§5.2 p.168).

Behaviour: RTT_NOM turns on DODTLon clocks after ODT is sampled High on a rising clock edge, and turns off DODTLoff clocks after ODT is registered Low on a rising edge.

Latency formulas (WL = CWL + AL + PL):
- 1tCK preamble: DODTLon = WL - 2; DODTLoff = WL - 2 (§5.2 p.168; Table 108 p.169: "CWL + AL + PL - 2.0", valid for DDR4-1600/1866/2133/2400/2666/3200).
- 2tCK preamble: DODTLon = WL - 3; DODTLoff = WL - 3 (§5.2 p.168): the ODT latency is one clock smaller than in 1tCK mode.
- AL and PL (parity latency) from the mode registers apply to ODT latencies (§5.2.1 p.169, "posted ODT").

### Table 108 - ODT latency symbols (p.169)

| Symbol | Meaning | Value |
|---|---|---|
| DODTLon | direct ODT turn-on latency | CWL + AL + PL - 2.0 (tCK) |
| DODTLoff | direct ODT turn-off latency | CWL + AL + PL - 2.0 (tCK) |
| RODTLoff | read command to internal ODT turn-off latency | see Table 109 |
| RODTLon4 | read command to RTT_PARK turn-on latency, BC4 | see Table 109 |
| RODTLon8 | read command to RTT_PARK turn-on latency, BC8/BL8 | see Table 109 |

### Table 109 - Read-command ODT off/on latency by preamble (p.169), unit tCK

| Symbol | 1tCK preamble | 2tCK preamble |
|---|---|---|
| RODTLoff | CL + AL + PL - 2.0 | CL + AL + PL - 3.0 |
| RODTLon4 | RODTLoff + 4 | RODTLoff + 5 |
| RODTLon8 | RODTLoff + 6 | RODTLoff + 7 |
| ODTH4 | 4 | 5 |
| ODTH8 | 6 | 7 |

### Timing parameters (§5.2.2, p.169)

- Parameters that apply in synchronous mode: DODTLon, DODTLoff, RODTLoff, RODTLon4, RODTLon8, tADC min and max.
- tADC min/max are the minimum and maximum skew of the RTT change between different termination values; they apply to both synchronous ODT mode and data termination disable mode.
- Minimum ODT-high width: once asserted, ODT must stay High until ODTH4 (BL = 4/BC4) or ODTH8 (BL = 8) is met. ODTH must be adjusted for CRC or 2tCK preamble per the MR settings (Table 109 gives the 1tCK/2tCK values; CRC adjustment not stated numerically in this section). ODTH is measured from the first registration of ODT High to the first registration of ODT Low, or from registration of the Write command (§5.2.2 p.170).
- Figure 190 (p.169): example CWL = 9, AL = 0, PL = 0 gives DODTLon = DODTLoff = 7; RTT goes RTT_PARK to RTT_NOM within tADCmin..tADCmax after DODTLon and back after DODTLoff. Figure 191 (p.170): BL4 example CWL = 9, AL = 10, PL = 0: DODTLon/off = WL - 2 = 17, ODTLcnw = 17, ODTLcwn4 = ODTLcnw + 4. Waveforms not transcribed.

### 3.1 ODT during reads (§5.2.3, p.171)

- DRAM cannot terminate and drive at the same time; RTT may nominally not be on until the end of the postamble. RTT turns on when the DRAM stops driving, which is determined by tHZ. If the DRAM stops driving early, tADC min may apply; if late, the DRAM complies with tADC max.
- Direct (pin) controlled behaviour on read: RTT turns off at RODTLoff = RL - 2 = CL + AL - 2 (1tCK preamble; Figure 192: CL = 11, AL = 10, RL = 21, CWL = 9, DODTLon = DODTLoff = 17). For the 2tCK preamble the read-off latency is one clock earlier (Table 109: CL + AL + PL - 3; Figure 193 caption text shows "RL - 2 = CL + AL - 3", an internal inconsistency in the figure label; Table 109 is the normative-looking value).
- DQ termination follows DQS with an extra skew: in Figure 192 the DQ ODT trails the DQS ODT by 1 nCK of tADCmax (tADCmax + 1nCK, 1tCK preamble), and in Figure 193 by 2 nCK (tADCmax + 2nCK, 2tCK preamble). Waveforms not transcribed.

## 4. Dynamic ODT (§5.3, pp.172-174)

### 4.1 Functional description (§5.3.1, p.172)

- Enabled when MR2 A11:A9 != 000 (RTT_WR non-zero; Table 20 p.21). §5.3.1 p.172 prints "A[9] or A[10]", a misprint: MR2 A11 = 1 alone selects RZQ/3.
- Without commands, termination is RTT_NOM or RTT_PARK: RTT_NOM on/off is governed by the ODT pin and DODTLon/DODTLoff; RTT_PARK is on when ODT is Low.
- When a write command (WR, WRA, WRS4, WRS8, WRAS4, WRAS8) is registered and dynamic ODT is enabled:
  - a latency ODTLcnw after the write command, RTT_WR is selected;
  - a latency ODTLcwn8 (BL8, fixed or OTF) or ODTLcwn4 (BC4, fixed or OTF) after the write command, RTT_WR is deselected;
  - 1 or 2 clocks are added to or subtracted from ODTLcwn8/ODTLcwn4 depending on CRC and/or 2tCK preamble setting.
- Dynamic ODT is not supported in DLL-off mode; the user must set RTT_WR off through MRS (MR2 {A11,A10,A9} = {0,0,0}, Table 20 p.21; the printed "{A10,A9}" is a misprint).

### 4.2 Table 110 - Dynamic ODT latencies, 1tCK preamble, CRC off (p.173)

| Name | Abbr. | Defined from | Defined to | Value (all speed bins) | Unit |
|---|---|---|---|---|---|
| ODT latency, RTT_PARK/RTT_NOM to RTT_WR | ODTLcnw | registering external write command | RTT changes from RTT_PARK/RTT_NOM to RTT_WR | WL - 2 | tCK |
| ODT latency, RTT_WR to RTT_PARK/RTT_NOM (BL = 4) | ODTLcwn4 | registering write command | RTT changes from RTT_WR to RTT_PARK/RTT_NOM | 4 + ODTLcnw | tCK |
| ODT latency, RTT_WR to RTT_PARK/RTT_NOM (BL = 8) | ODTLcwn8 | registering write command | same | 6 + ODTLcnw | tCK(avg) |
| RTT change skew | tADC | ODTLcnw / ODTLcwn | RTT valid | see below | tCK(avg) |

tADC by speed bin (Table 110, p.173):

| Speed bins | tADC min | tADC max |
|---|---|---|
| 1600/1866/2133/2400 | 0.3 | 0.7 |
| 2666 | 0.28 | 0.72 |
| 2933/3200 | 0.26 | 0.74 |

### 4.3 Table 111 - ODTLcnw / ODTLcwn by preamble and CRC (p.173), unit tCK

| Symbol | 1tCK, CRC off | 1tCK, CRC on | 2tCK, CRC off | 2tCK, CRC on |
|---|---|---|---|---|
| ODTLcnw | WL - 2 | WL - 2 | WL - 3 | WL - 3 |
| ODTLcwn4 | ODTLcnw + 4 | ODTLcnw + 7 | ODTLcnw + 5 | ODTLcnw + 8 |
| ODTLcwn8 | ODTLcnw + 6 | ODTLcnw + 7 | ODTLcnw + 7 | ODTLcnw + 8 |

### 4.4 Timing diagram notes (§5.3.2, p.174)

- Figure 194 (1tCK preamble, CL = 14, CWL = 11, BL = 8, AL = 0, CRC off): ODTLcnw = WL - 2 (1tCK) or WL - 3 (2tCK). ODTLcwn = WL + 2 (BC4), WL + 4 (BL8) without CRC; WL + 5 for both BC4 and BL8 with CRC enabled (text "WL+5,5").
- Figure 195 (dynamic ODT overlapped with RTT_NOM; CL = 14, CWL = 11, BL = 8, AL = 0, CRC off): a WR command issued while ODT is registered High. RTT goes RTT_NOM, then RTT_WR (after ODTLcnw), then back to RTT_NOM, then RTT_PARK after ODT goes Low (DODTLoff = CWL - 2 as labelled in the figure). The write-driven RTT_WR window takes priority over RTT_NOM. Waveforms not transcribed.

## 5. Asynchronous ODT mode (§5.4, p.175)

- Selected when the DLL is disabled by MR1 A0 = 0.
- The internal ODT command is not delayed by AL and is not delayed relative to the external ODT signal (RTT_NOM).
- Parameters: tAONAS min/max, tAOFAS min/max.
  - tAONAS min: time (from ODT sampled High) when the termination leaves RTT_PARK and resistance starts to change. tAONAS max: time when RTT_NOM resistance is reached. Both measured from ODT sampled High.
  - tAOFAS min: time (from ODT sampled Low) when the termination starts to leave RTT_NOM. tAOFAS max: time when RTT_PARK is reached. Both measured from ODT sampled Low.
- Figure 196: CKE and ODT with tIH/tIS setup/hold around the sampling edge; waveform not transcribed.

### Table 112 - Asynchronous ODT timing, all speed bins (p.175)

| Parameter | Symbol | Min | Max | Unit |
|---|---|---|---|---|
| Asynchronous RTT turn-on delay | tAONAS | 1.0 | 9.0 | ns |
| Asynchronous RTT turn-off delay | tAOFAS | 1.0 | 9.0 | ns |

## 6. ODT buffer disabled mode for power-down (§5.5, p.176)

- When ODT input buffer deactivation mode is enabled in MR5 bit A5, the DRAM provides no RTT_NOM termination during power-down.
- To account for the internal delay of disabling the ODT buffer and blocking the sampled output, the controller must drive ODT continuously (Low or High) when entering power-down: from tDODToff + 1 before CKE goes Low until tCPDED after CKE Low. ODT may float after tCPDEDmin has elapsed.
- The RTT state taken, corresponding to ODT sampled at the input when CKE is registered Low (and tANPD before that), may be either RTT_NOM or RTT_PARK. tANPD = WL - 1, counted backwards from PDE.
- Figure 197 (entry): sync (DLL on) timing shows RTT_NOM changing to RTT_PARK relative to DODTLoff and tCPDEDmin + tADCmax; async (DLL off) shows tAONASmin and tCPDEDmin + tAOFASmax. Waveform not transcribed.
- On power-down exit, along with CKE registered High, ODT must be re-driven and held Low until tXP is met (Figure 198: after tXP the RTT can go RTT_PARK to RTT_NOM, DLL on via DODTLon with tADC min/max; DLL off via tAONASmin/tAOFASmax).

## 7. ODT timing definitions (§5.6, pp.177-179)

Reference load for ODT timings is a different load from the other timing measurements (Figure 199, 50 ohm to VTT = VSSQ at the DUT output; analog, not recorded further).

### Table 113 - Definition of ODT timing parameters (p.177)

| Symbol | Begin point | End point | Figure |
|---|---|---|---|
| tADC (direct control, turn-off) | rising CK_t/CK_c edge defined by the end of DODTLoff | extrapolated point at VRTT_NOM | 200 |
| tADC (direct control, turn-on) | rising CK_t/CK_c edge defined by the end of DODTLon | extrapolated point at VSSQ | 200 |
| tADC (dynamic, to RTT_WR) | rising CK_t - CK_c edge defined by the end of ODTLcnw | extrapolated point at VRTT_NOM | 201 |
| tADC (dynamic, from RTT_WR) | rising CK_t - CK_c edge defined by the end of ODTLcwn4 or ODTLcwn8 | extrapolated point at VSSQ | 201 |
| tAONAS | rising CK_t/CK_c edge with ODT first registered High | extrapolated point at VSSQ | 202 |
| tAOFAS | rising CK_t/CK_c edge with ODT first registered Low | extrapolated point at VRTT_NOM | 202 |

Note: the tADC of the dynamic-ODT case and of the read-disable-ODT case are represented by the tADC of the direct ODT control case (§5.6.2 p.177). The text maps the first two tADC rows to Figure 200 and the last two to Figure 201; the table layout in the text extraction is garbled, so the pairing of begin/end points (turn-on to VSSQ versus VRTT_NOM) follows the figures' labels as read, see UNRESOLVED.

### Table 114 - Reference settings for ODT timing measurements (p.177)

| Measured parameter | RTT_PARK | RTT_NOM | RTT_WR | Vsw1 | Vsw2 | Figure | Notes |
|---|---|---|---|---|---|---|---|
| tADC (direct) | Disable | RZQ/7 | - | 0.20 V | 0.40 V | 200 | 1,2 |
| tADC (dynamic) | - | RZQ/7 | Hi-Z | 0.20 V | 0.40 V | 201 | 1,3 |
| tAONAS | Disable | RZQ/7 | - | 0.20 V | 0.40 V | 202 | 1,2 |
| tAOFAS | Disable | RZQ/7 | - | 0.20 V | 0.40 V | 202 | 1,2 |

Notes: (1) MR settings: MR1 A10=A9=A8=1 (RTT_NOM setting), MR5 A8=A7=A6=0 (RTT_PARK setting), MR2 A11=0, A10=1, A9=1 (RTT_WR setting). (2) ODT state change controlled by the ODT pin. (3) ODT state change controlled by a Write command.

## UNRESOLVED

- Table 113 (p.177): text layout garbled; which of the two tADC (direct) rows ends at VRTT_NOM vs VSSQ is inferred from Figure 200 (turn-off to the VRTT_NOM extrapolation, turn-on to VSSQ is as printed row order); not verified on the page image.
- §5.2.2 ODTH CRC adjustment: the spec says ODTH should be adjusted for CRC or 2tCK preamble but gives numbers only for the 2tCK preamble (Table 109). CRC numbers for ODTH4/ODTH8 not given in this chapter.
- §5.2.3 Figure 193 label "RODTLoff = RL - 2 = CL + AL - 3" is inconsistent with its own expression; Table 109 (CL + AL + PL - 3.0 for 2tCK) is used here.
- Figure 195 label "DODTLoff = CWL - 2" differs from the WL-based formula (equal when AL = PL = 0).
- tCPDED, tDODToff, tANPD, tXP numeric values are defined elsewhere (AC timing tables), not in chapter 5.
- Waveform figures 190-198, 200-202 not transcribed.
