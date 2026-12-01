<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# E2E-GDDR7 gate result (tools/gddr7/run_all.sh, Carcilator, last run)

Controller: rtl/gddr7_ref_ctrl/tb_gddr7.sv (reference LFSR generator: lfsr_ref.svh; its own RCK pin monitor: tb `mon_*`); model: crates/gddr7-carc. Each line is one built model run with 1500 random transactions after init, FIFO training,
the Info Read table, LFSR data training (PRBS15 / PRBS11, lane shift / invert / mask, eye masks, 12-bit and dual 6-bit error counters, RDWTEC), the limit and RCK sequences, the RCK waveform sequences (CATE and sleep round trips with
the RCK always on and disabled) and the DCC / tDQE_POST sequences (PAM3); the NRZ model runs the same init, training, Info Read and random traffic with 32 beat bursts at tWCK 500 ps. Negatives 1-16, 21-35 shorten one wait by
one nCK4 (or leave CA unknown inside tDQE_POST); 17-20 break one LFSR rule. The "RCK defect" lines run the channel with its RCK waveform one nCK4 beyond one limit (`+GDDR7_RCK_DEFECT=<n>`): both the channel's host-side
checks and the controller's own pin monitor must report exactly that rule.

```
16 Gb tWCK 143 ps: GDDR7: PASS (651 reads checked, 849 writes, 17 REFab, 11 REFpb sets, 5 power-down, 3 self refresh, 393 auto precharge, 1 CRC / 1 parity injected, 15 Info Read registers     ); GDDR7
12 Gb tWCK 167 ps: GDDR7: PASS (651 reads checked, 849 writes, 20 REFab, 9 REFpb sets, 5 power-down, 3 self refresh, 393 auto precharge, 1 CRC / 1 parity injected, 15 Info Read registers     ); GDDR7 
8 Gb tWCK 200 ps: GDDR7: PASS (651 reads checked, 849 writes, 12 REFab, 16 REFpb sets, 5 power-down, 3 self refresh, 393 auto precharge, 1 CRC / 1 parity injected, 15 Info Read registers     ); GDDR7 
32 Gb tWCK 250 ps: GDDR7: PASS (651 reads checked, 849 writes, 15 REFab, 15 REFpb sets, 6 power-down, 2 self refresh, 393 auto precharge, 1 CRC / 1 parity injected, 15 Info Read registers     ); GDDR7
NRZ 16 Gb tWCK 500 ps: GDDR7: PASS (651 reads checked, 849 writes, 21 REFab, 18 REFpb sets, 6 power-down, 3 self refresh, 393 auto precharge, 1 CRC / 1 parity injected, 15 Info Read registers, NRZ); G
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
negative controller NEG=17 LFSR(seed): reported exactly LFSR(seed) 
negative controller NEG=18 LFSR(mode): reported exactly LFSR(mode) 
negative controller NEG=19 LFSR(mode): reported exactly LFSR(mode) 
negative controller NEG=20 LFSR(eyemask): reported exactly LFSR(eyemask) 
negative controller NEG=21 tRCKST2SP: reported exactly tRCKST2SP 
negative controller NEG=22 tRD2RCKSTOP: reported exactly tRD2RCKSTOP 
negative controller NEG=23 tRCKSP2ST: reported exactly tRCKSP2ST 
negative controller NEG=24 tRCKSTOP2MRS: reported exactly tRCKSTOP2MRS 
negative controller NEG=25 tRCKSTRT2MRS: reported exactly tRCKSTRT2MRS 
negative controller NEG=26 tRCKSTOP2PDE: reported exactly tRCKSTOP2PDE 
negative controller NEG=27 tRCKSTRT2PDE: reported exactly tRCKSTRT2PDE 
negative controller NEG=28 tRCKSTOP2MR9_12: reported exactly tRCKSTOP2MR9_12 
negative controller NEG=29 tRCK_ST: reported exactly tRCK_ST 
negative controller NEG=30 tRCK_HS: reported exactly tRCK_HS 
negative controller NEG=31 tMODRCK: reported exactly tMODRCK 
negative controller NEG=32 tMOD15: reported exactly tMOD15 
negative controller NEG=33 tRPD: reported exactly tRPD 
negative controller NEG=34 tDCC: reported exactly tDCC 
negative controller NEG=35 tDQE_POST: reported exactly tDQE_POST 
RCK defect device #1 tRCK2LZ: the channel's checks and the controller's pin monitor both report exactly tRCK2LZ 
RCK defect device #2 tRCK_ST: the channel's checks and the controller's pin monitor both report exactly tRCK_ST 
RCK defect device #3 RCK(ls): the channel's checks and the controller's pin monitor both report exactly RCK(ls) 
RCK defect device #4 tRCK_HS: the channel's checks and the controller's pin monitor both report exactly tRCK_HS 
RCK defect device #5 tRCKPST: the channel's checks and the controller's pin monitor both report exactly tRCKPST 
RCK defect device #6 tRCK2HZ: the channel's checks and the controller's pin monitor both report exactly tRCK2HZ 
RCK defect device #7 tRCK_AON_CATX: the channel's checks and the controller's pin monitor both report exactly tRCK_AON_CATX 
RCK defect device #8 tRCK_AON_SLX: the channel's checks and the controller's pin monitor both report exactly tRCK_AON_SLX 
RCK defect device #9 tCATE2RCK: the channel's checks and the controller's pin monitor both report exactly tCATE2RCK 
RCK defect device #10 tSLXCAT2RCK: the channel's checks and the controller's pin monitor both report exactly tSLXCAT2RCK 
RCK defect device #11 RCK(catx_stop): the channel's checks and the controller's pin monitor both report exactly RCK(catx_stop) 
RCK defect device #12 RCK(sleep): the channel's checks and the controller's pin monitor both report exactly RCK(sleep) 
```

Not drivable one nCK4 early through the pins (the limit equals the CA bus occupancy of an 8-cycle command): tCCD, tIRD2IRDSA, tRCKSTRT2RD. Their positive runs execute (Info Read sequence, RCK sequence).
