<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# E2E-GDDR7 gate result (tools/gddr7/run_all.sh, Carcilator, last run)

Controller: rtl/gddr7_ref_ctrl/tb_gddr7.sv; model: crates/gddr7-carc. Each line is one built model run with 1500 random transactions after init, training and the 16 limit sequences.

```
16 Gb tWCK 143 ps: GDDR7: PASS (651 reads checked, 849 writes, 17 REFab, 11 REFpb sets, 5 power-down, 3 self refresh, 393 auto precharge, 1 CRC / 1 parity injected); GDDR7 VIOLATIONS: 0; detected errors == injected (CRC(error) 1 PARITY(error) 1)
12 Gb tWCK 167 ps: GDDR7: PASS (651 reads checked, 849 writes, 20 REFab, 9 REFpb sets, 5 power-down, 3 self refresh, 393 auto precharge, 1 CRC / 1 parity injected); GDDR7 VIOLATIONS: 0; detected errors == injected (CRC(error) 1 PARITY(error) 1)
8 Gb tWCK 200 ps: GDDR7: PASS (651 reads checked, 849 writes, 12 REFab, 16 REFpb sets, 5 power-down, 3 self refresh, 393 auto precharge, 1 CRC / 1 parity injected); GDDR7 VIOLATIONS: 0; detected errors == injected (CRC(error) 1 PARITY(error) 1)
32 Gb tWCK 250 ps: GDDR7: PASS (651 reads checked, 849 writes, 15 REFab, 15 REFpb sets, 6 power-down, 2 self refresh, 393 auto precharge, 1 CRC / 1 parity injected); GDDR7 VIOLATIONS: 0; detected errors == injected (CRC(error) 1 PARITY(error) 1)
negative controller NEG=1 tRCDRD: reported exactly tRCDRD
negative controller NEG=2 tRCDWR: reported exactly tRCDWR
negative controller NEG=3 tRAS: reported exactly tRAS
negative controller NEG=4 tRP: reported exactly tRP
negative controller NEG=5 tRRD: reported exactly tRRD
negative controller NEG=6 tRTPSB: reported exactly tRTPSB
negative controller NEG=7 tWR: reported exactly tWR
negative controller NEG=8 tWTRSB: reported exactly tWTRSB
negative controller NEG=9 tRTW: reported exactly tRTW
negative controller NEG=10 tRFCab: reported exactly tRFCab
negative controller NEG=11 tRFCpb: reported exactly tRFCpb
negative controller NEG=12 tCCDSB: reported exactly tCCDSB
negative controller NEG=13 tMRD: reported exactly tMRD
negative controller NEG=14 tXP: reported exactly tXP
negative controller NEG=15 tXS: reported exactly tXS
negative controller NEG=16 tRREFD: reported exactly tRREFD
```
