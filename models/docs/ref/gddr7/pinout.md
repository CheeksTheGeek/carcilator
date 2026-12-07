<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD239F for internal use; the specification itself is not reproduced. -->

# GDDR7 pins, channels and modes (JESD239F section 11, 2.4, 3.1)

## Per-channel signals (§11.1 Table 155, p.311)
| Signal (per channel A..D) | Dir | Signalling | Role |
|---|---|---|---|
| WCK_t, WCK_c | in | NRZ, differential | clock for CA capture, write data capture, read data drive (rising WCK edge = WCK_t / WCK_c crossing, p.5) |
| RCK_t, RCK_c | out | NRZ | read strobe, differential or single ended (RCK_t only) or off (MR9, MR12) |
| CA[4:0] | in | NRZ | command / address, SDR to WCK; CA0 doubles as the asynchronous sleep-exit pin |
| DQ[9:0] | I/O | PAM3 or NRZ | PAM3: DQ[9:0] + DQE; NRZ: DQ[7:0] + DQE only; outputs in DQ map and CA training modes whatever the signalling |
| DQE | I/O | PAM3 or NRZ | data remainder, CRC, poison, severity, DPP parity; input during CA training |
| ERR | out | PAM3 | CA parity / write CRC / DPP parity errors (and severity in SEV2ERR mode) in both NRZ and PAM3 mode |

Common: RESET_n (all channels), ZQ_AB / ZQ_CD (120 ohm reference), VDD, VDDQ, VSS, VPP. 266-ball BGA, 0.73 x 0.75 mm pitch (§11.2-11.4).

## Channels and modes
- 4 channels A-D, each 8 bits + DQE; 4-channel mode: CA0_A, CA0_B, CA0_C, CA0_D driven high while RESET_n rises; 2-channel mode: CA0_A and CA0_C low (CA0_B, CA0_D don't care,
  channels B and D unused and High-Z) (§3.1 Table 19 p.36, §11.5 p.317). The mode cannot change in operation. Channel density doubles in 2-channel mode (Table 2).
- At the same RESET_n edge: CA1 selects the CA termination (low = off, high = 48 ohm; Table 18), CA2 the WCK termination (Table 17), CA[4:3] high, WCK_t low / WCK_c high (§3.1 step 4).
- DQ map mode (§11.3 p.314): MR29 OP4 = 1 with MR29 OP[3:0] selecting a logical DQ; that DQ drives static Low (-1 in PAM3), all other DQ static High (+1); Table 157 (its printed header says MR9, a misprint for MR29).
  The logical-to-physical mapping of DQ is vendor specific (Table 156 is an example: DQp0 = DQ9, DQp1 = DQ8, DQp2 = DQ7, DQp3 = DQ6, DQp4 = DQ5, DQp5 = DQ0, DQp6 = DQ1, DQp7 = DQ2, DQp8 = DQ3, DQp9 = DQ4).

## PAM3 pin levels (defined here: the simulation-level encoding; spec §2.9.1 Table 4)
Each PAM3 pin (DQ[9:0], DQE, ERR) carries one of +1, 0, -1 per UI, plus unknown (X) and not driven (Z). The shell encodes a pin as the 2-bit value of Table 4
(11 = +1, 01 = 0, 00 = -1) plus an output enable for Z; the specification's invalid code 10 is used for X. NRZ pins use +1 (H) and -1 (L) only (CA training returns H as +1 and L as -1; DQ map mode likewise).
