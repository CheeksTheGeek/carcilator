<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD239F for internal use; the specification itself is not reproduced. -->

# GDDR7 (JESD239F) machine-readable references

Source: JEDEC JESD239F, "Graphics Double Data Rate 7 (GDDR7) SGRAM Standard", August 2026 (revision of JESD239E, May 2026). Licensed; neither the PDF nor its text is in this repo
(extracted outside git at /mnt/ssd/carc-models-specs/gddr7/). Citations: `JESD239F §x.y Table n (p.N)` with N the printed page number (PDF page = printed + 22).
Tables whose text extraction was suspect (Table 75, Figure 7, Figure 122, Tables 150 and 151) were checked against the rendered pages.

## Files
| File | Covers | Generator |
|---|---|---|
| timing.toml | Table 150 (207 rows with min/max cells), Table 16 initialisation timings, the 25-row per-rate axis of Tables 151-154, the legal MR code ranges that bound every latency | tools/gddr7/gen_timing.py |
| commands.toml | Table 75 truth table (31 commands incl. CSP, CATX), Table 74 positions, Table 90 command-to-command delays | tools/gddr7/gen_cmd_mr.py |
| mode_registers.toml | MR0-MR31, every field with bit range, default (Table 55) and encoding | tools/gddr7/gen_cmd_mr.py |
| pam3.toml | PAM3 levels (Table 4), 3b2S (Table 5), 2b1S (Table 6), NRZ SEV/PSN (Table 7), 11b7S 2048-entry table (Table 8), 5b3S / check bit / 7b4S (Tables 9-11), burst data mapping (Figure 7), CRC, scrambler, ERR coding | tools/gddr7/gen_pam3.py |
| pinout.md | signals, channels, 4-/2-channel modes, DQ map mode, PAM3 level encoding used by the shell | hand written |
| features.md | the functional rules the model implements, with citations | hand written |

## The central finding: Table 150 values are vendor specific
Table 150 note 3 (p.304): "Values in fields that are left blank are vendor specific. The vendor datasheet shall be consulted for actual values." Every core
timing (tRCDRD/WR, tRP, tRAS, tRRD, tWR, tWTR, tRTPSB, tRFCab/pb, tMRD, tMOD, tXP, ...) is blank, and so is every cell of the latency tables 151-154 (RL, WL, RCKEN, RCKSTOP_LAT,
DQERL, WRCRC2ERR, RAS, WR, RTPSB, CAPAR2ERR, tSLX_CAT, tCSP_PRE at all 25 data rates). timing.toml therefore records each row with a cell kind:
`number` (spec value: tREFI 1.9 us, tRRF 60 ns, tINIT*, tPGM, tXSH, tECSint, ...), `formula` (spec expression, e.g. tCCD = BL/8, tRC = tRAS + tRP, tRTW, tCPDED),
`vendor` (blank) and `dash`. For vendor cells the model takes a **device profile defined here** (crates/gddr7 `profile`): a self-consistent set of ns and nCK4 values per MR12 rate code that stays
inside the legal MR code ranges of section 4. Profile numbers are NEVER spec values; every report that prints one says so. Rules derived from formulas (the bulk of Table 150) are exact once the profile is chosen.

## Resolved
- 11b7S encoder/decoder: the recommended implementation of Figure 8 (p.24) reproduces all 2048 rows of Table 8; the model implements that logic and the tests check it against the table (crates/gddr7 tests).
- Figure 7 (p.23) burst mapping: transcribed to pam3.toml and proven structural (each 11b7S encoder covers 11 bits / 7 symbols once, 256 data bits once, 176 pin-UI slots once). Cells hidden by the watermark were recovered by that constraint.
- DQE layout in PAM3: UI 0 = SEV/PSN symbol, UI 1-3 = three data-remainder symbols of encoder 12, UI 4-9 = CRC even (3 x 3b2S), UI 10-15 = CRC odd (Figure 122, p.222).
- CRC: CRC-9 (0x14B) over 164 even and 164 odd bits of the encoded burst plus the SEV/PSN symbol; the input index order is fixed by Figures 122, 123, 125.
- RDCRC / WRCRC bit positions: Table 21 (MR0 OP3 = RDCRC, OP4 = WRCRC). The prose of §7.1 (p.219) says "RDCRC bit in MR0 OP5"; Table 21 wins (OP5 is SLX2CAT).
- SLX2CAT / SRSLX2CAT: Table 21 (MR0 OP5 / OP6); the state diagram notes (p.31) print OP10 / OP11. Table 21 wins.
- DQ map mode register: MR29 OP[4:0] (Table 52); §3.1 step 12 says MR11 (an RFU register) and Table 157 says MR9: both misprints.
- MR12 OP[8:4] ranges: code n covers (n-1) x 0.5 GHz <= fWCK < n x 0.5 GHz; Tables 151-154 label the same code with the upper bound 0.5 x n GHz (n = 1..24) and code 0 with NRZ.

## UNRESOLVED (specification silence or vendor choice; the model documents its choice as "defined here")
1. All blank Table 150 cells and Tables 151-154 (above). The model's profile is defined here, rate-scaled, legal in every MR field.
2. The on-die ECC code (H-matrix, codeword layout, poison storage) is vendor specific (§7.2.1). The model keeps the array bits plus a per-burst ECC status; backdoor-injected bit errors: 1 bit is corrected (SEV = NE), 2 or more are uncorrectable (SEV = UE); defined here (the spec requires 100 % 1-bit correction and 100 % 2-bit detection and >= 99.3 % 3-bit detection).
3. The flat numbering of the 256-bit burst: the specification gives lane / beat positions (8 x 32); the flat index lane x 32 + beat is defined here.
4. The initial phase of CK4 relative to WCK after reset / CATX / sleep exit is arbitrary (CSP resolves it, §6.4); the model starts at a configurable phase (default 0).
5. Analog delays (tWCK2DQO, tWCK2DQI, tWCK2CA, tWCK2ERRO, tADR, tCAT_RCK2DQ, ...) are vendor values; the model produces outputs on WCK edges with a profile delay (default 0 ps) and checks input data/CA at nominal sampling points only.
6. Optional features (SEV2ERR, DQE_HZ, DCC, DPP, CSP feedback, command set B, 32-bit scramble code, per-receiver CTLE/DFE, ARFM levels, explicit CAPARBLK_LAT) are modelled as selectable device options (defaults documented in crates/gddr7).
7. Table 11 (7b4S) rows 1010000..1111111 are partly elided ("...") in the printed table; they are all X (invalid) as the visible rows show.
