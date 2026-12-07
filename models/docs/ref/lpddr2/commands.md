<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD209-2F for internal use; the specification itself is not reproduced. -->

# LPDDR2 commands (JESD209-2F 5.x)

Machine-readable form: `commands.toml`. Bank / state rules below cite Tables 61-67 (printed p.150-157) and 5.x.

## Encoding (Table 60)
`CS_n` low at a rising CK edge selects a command; `CA0r..CA3r` (the first four rising-edge bits) pick it:

| CA0 CA1 CA2 CA3 | command | | CA0 CA1 CA2 CA3 | command |
|---|---|---|---|---|
| L L L L | MRW | | H L L X | WR |
| L L L H | MRR | | H L H X | RD |
| L L H L | REFpb (8-bank) | | H H L H | PRE (SDRAM) / PREACT (NVM) |
| L L H H | REFab | | H H L L | BST |
| L H X X | ACT | | H H H X | NOP |

With CKE falling (CKE(n-1)=H, CKE(n)=L): CS_n=L and CA0..CA2 = L L H is Self Refresh entry, H H L is Deep Power Down entry,
CS_n=H is Power Down entry (NVM: CS_n is a do-not-care). CKE rising exits. CS_n high is a NOP. The next cycle after a
PD / SRE / DPD entry must be a NOP.

## Per-command rules used by the model
* **ACT** (5.1): SDRAM bank BA, row R0..R14 (R13/R14 unused on small densities: Table 3 note 3); NVM selects a Row Buffer pair by
  BA and combines the RAB (loaded by PREACT) with a5..a19. An ACT of an 8 Gb x8 / 4 Gb S4 row with R13=R14=1 is ignored (Table 3 note 4).
* **RD / WR** (5.3): column C1..C11 (C0 implied 0), AP on CA0f (SDRAM; ignored by NVM, 5.8.3). Bursts BL4 / BL8 / BL16 (MR1).
* **PRE** (5.9): AB (CA4r) = all banks else BA; 4-bank devices ignore BA2 (Table 50). tRPab for all banks.
* **PREACT** (5.8): loads the RAB selected by BA (Table 47/49, 4-RB devices ignore BA2); the RB returns to idle after tRP (3 nCK).
* **BST** (5.6): only inside a burst; S4 / NVM: an even number of clocks after the RD/WR, effective BL = 2 x clocks; S2 any clock.
* **MRW/MRR** (5.12, 5.13): see `mode_registers.md`. MRR has BL4 and tMRR = 2; MRW tMRW = 5; MRW needs all banks idle on SDRAM,
  idle or active on NVM (active row buffers are invalidated).
* **REF** (5.10): REFab needs all banks idle; REFpb needs the round-robin bank idle; the bank counter resets on RESET, REFab and self refresh exit.
* **Illegal combinations** (Tables 62/63/65/66): any command not listed for the current state is illegal; after one "the device must be
  powered down and re-initialized" (5.18).

## State / CKE tables
Table 61 (SDRAM CKE), Table 64 (NVM CKE), Tables 62/63 (SDRAM command to bank n / bank m), Tables 65/66 (NVM row buffer n / m) are
implemented as the legality checks `bank_state`, `ap_busy`, `bst_state`, `power_state`, `mr_state` of the model (see `features.md`).
