# GDDR6 SGRAM device model at the pins

Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.

Source of truth: JEDEC JESD250D (licensed, kept outside git at /mnt/ssd/carc-models-specs/gddr6/; never committed). Extracted, cited data: docs/ref/gddr6/.
Everything is written from the specification; no vendor model is used. Built the same way as DDR4 (docs/design/ddr4.md).

## Decisions

**G1. Crates.** `gddr6` (pure Rust pin-event model: state, checks, no simulator) and `gddr6-carc` (Carcilator foreign module and SV shell generator).

**G2. Evaluation contract.** `Device::eval(t_ps, &PinsIn) -> PinsOut` is called on every input change (CK, WCK, CA, DQ...). Commands are
sampled at CK rising / falling edges (one command = one CK cycle, Table 30); write data at the WCK crossings (+ `wck2dqi`); read data, EDC and the
CA-training / WCK2CK-training / Vendor ID outputs are a pure function of the evaluation time. Because WCK is 4 x CK (DDR) or 2 x CK plus a
simulation-only quarter-phase WCK90 (QDR), the device is evaluated at least once per UI (tCK/8).

**G3. Pins.** Two independent channels (CK, RESET_n common). Per channel: CKE_n, CABI_n, CA[10:0], WCK0/1 (+ WCK90 simulation pins), DQ[15:0], DBI_n[1:0], EDC[1:0].
Bidirectional pins are split by the shell (`*_out`, `*_oe`). x16 / x8 (clamshell) and 2-channel / pseudo-channel are latched from the straps at RESET_n rising.

**G4. Four-state.** X/Z on RESET_n, CK, CKE_n, CA at a command, or on DQ in a write burst is a named violation; a DQ bit that changes inside the tDIVW window around its
sample point is stored X.

**G5. Rules.** Every check is a named `Rule` (rules.rs) with its JESD250D citation and the origin of its number (`Spec` printed, `Formula`, `Defined` here,
`Protocol`). Table 73 leaves almost every number to the vendor datasheet, so the five speed grades G12..G20 and all `Defined` numbers are placeholders
(timing.toml, `Options`); nothing defined here is presented as JEDEC's. Violations are reported (default), fatal (`Strict`) or panic (`Panic`).

**G6. Functionality.** Initialization and straps, MR0-MR12/15, command decode with CABI, banks and bank groups, BL16 reads/writes with DBI, WOM/WDM/WSM masks,
EDC with CRC-8 (full and half rate, hold pattern), REFab / REFpb / REFp2b, power-down, self refresh, CA training (MR15), WCK2CK training (phase detector on EDC,
inversion / quad shift, WCK stop reset, PLL reset, drift), LDFF / RDTR / WRTR FIFO training, Vendor ID1/ID2 and temperature readout.
Not modelled (stated in docs/ref/gddr6/README.md): hibernate with VDDQ off, DVS, DCC, RDQS data, PRBS, DFE / TX EQ, boundary scan, electrical chapters.

**G7. Memory.** Sparse store of 16-beat bursts per (bank, row, column); uninitialised cells read X (configurable).

## Gates

* KAT-GDDR6: CRC against an independent bit-serial LFSR, timing rounding per grade, table sanity (tests/func.rs, unit tests).
* CHK-GDDR6: tests/rules.rs: per rule a negative scenario (one clock below the limit) reported with exactly that rule and a positive scenario at exactly the limit;
  the catalogue gate fails when a registered rule is neither covered nor declared unchecked with a reason.
* E2E-GDDR6: reference SV controller under Carcilator (crate gddr6-carc, tools/gddr6, rtl/gddr6_ref_ctrl; `tools/gddr6/run_all.sh`). One built model per grade;
  modes and negatives are run time plusargs. Positive runs (`GDDR6: PASS` and `GDDR6 VIOLATIONS: 0`, data beat by beat, EDC against the CRC computed in the
  testbench): random closed-page traffic with auto precharge and, in the same run, directed scenarios issued exactly at the limit (bank groups: tRRDS / tRRDL /
  tFAW, tCCDS / tCCDL, tWTRS / tWTRL, tPPD, RDA / WRA, masked WDM / WSM at tCCDMW, REFpb / tRREFD, tMRD / tMOD, MRS inside tKO, power-down, PDE after REFab,
  REFab right after the end of an auto precharge, self refresh with WCK2CK retraining); every grade, plus x8 (`+X8=1`), pseudo-channel (`+PC=1`, CE = L moves no
  data) and WCK QDR (`+QDR=1`) on the first grade. Control runs with a wrong strap or a wrong MR10 OP9 must not pass cleanly (QDR-rate WCK with OP9 = 0 must be
  reported as tWCK(ratio)). Negative runs: `+NEG=n` one clock early on one rule, reported by exactly that rule and no other (tRCDRD, tRCDWR, tRAS, tRP, tWR, tRTP,
  tRFC, WCK2CK, tRRDS, tRRDL, tFAW, tPPD, tCCD S and L, tWTR S and L, tMRD, tMOD, tKO, tRREFD, tCCDMW, tACTPDE, tPREPDE, tCPDED, tXP, tXS, tREFPDE after REFpb
  and after REFab, tRP of REFab after WRA). Not isolatable by a controller command: tRC (44 ns = tRAS 32 ns + tRP 12 ns, so tRAS + tRP >= tRC at every tCK).

**Model defects found by the E2E extension and fixed (regressions in tests/rules.rs `model_regressions`):** (a) an auto precharge never cleared `Bank.open`, so a later
REFab / MRS / SRE / WCK2CK entry reported STATE (now settled at the start of every cycle once the precharge has started); (b) PDE / SRE are NOP encodings with CKE_n
pulled low, but `common_checks` treated them as commands inside tKO / tRFC (now limited by tREFPDE only); (c) the model was blind to the WCK rate: tWCK(ratio) is
raised when the WCK period disagrees with MR10 OP9 once MR10 is in force; (d) a command inside the tKO window was reported as tRFC as well, so tKO could only be
isolated through the MRS-to-MR3 exemption (now a command in the window is reported once, as tKO, and the training commands, which the standard allows at tREFTR,
are governed by tREFTR).
* Mutation: `--features mutation` + tools/gddr6/mutate.sh; every survivor explained in docs/ref/gddr6/mutation-report.md.
