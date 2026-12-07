#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Generates docs/ref/gddr7/timing.toml from a transcription of JESD239F section 10 (Tables 150-154), kept inline here.
# Usage: python3 -I tools/gddr7/gen_timing.py docs/ref/gddr7/timing.toml
#
# Every AC parameter row carries a KIND:
#   number  : the specification prints a number (value and unit are authoritative)
#   formula : the specification prints an expression in other parameters / mode-register latencies
#   vendor  : the cell is blank. Table 150 note 3: "Values in fields that are left blank are vendor specific. The vendor
#             datasheet shall be consulted for actual values."  The spec gives NO number; the model takes it from a
#             device profile (crates/gddr7 `profile`, "defined here", docs/ref/gddr7/README.md)
#   dash    : the cell prints a dash (no limit on that side)
# Tables 151-154 (latency tables per data rate) are blank in every cell of every row: the per-rate axis (25 MR12
# OP[8:4] codes) is recorded, the values are vendor kind.
import sys

OUT = sys.argv[1]

ROWS = r"""
295|wck|tWCK|ns|?|5|87|WCK clock cycle time
295|wck|fWCK|MHz|200|?|87|WCK clock frequency
295|wck|tWCKH(avg)|tWCK(avg)|?|?|4|WCK clock High-level width (average)
295|wck|tWCKL(avg)|tWCK(avg)|?|?|4|WCK clock Low-level width (average)
295|wck|tWCKH(abs)|tWCK(avg)|?|?|5|WCK clock High-level width (absolute)
295|wck|tWCKL(abs)|tWCK(avg)|?|?|5|WCK clock Low-level width (absolute)
295|wck|tCK4|ns|=4 x tWCK|-|6,87|CK4 cycle time (internal quarter rate clock)
295|wck|fWCKNRZ|MHz|=fWCK(min)|2000|7,87|WCK frequency in NRZ mode
295|wck|fWCKSERCK|MHz|=fWCK(min)|?|8,87|WCK frequency with single-ended RCK
295|wck|fWCKHRCK|MHz|=fWCK(min)|?|9,87|WCK frequency with half swing RCK
295|wck|fWCKPGM|MHz|=fWCK(min)|2000|10,87|WCK frequency for post package repair
295|ca|tWCK2CA|ps|?|?|11|WCK to CA input offset
295|ca|tCA2CA|ps|?|?|12|CA to CA skew
295|ca|tCAPW|ps|?|-|13|CA input pulse width
295|ca|tWCK2CA_VOLT|ps/mV|-|?||WCK to CA input offset voltage variation
295|ca|tWCK2CA_TEMP|ps/C|-|?||WCK to CA input offset temperature variation
295|ca|tCAPAR_UNLOCK(DRFM off)|nCK4|-|=RU(tRFCab(min) / tCK4) + RU(tRP(min) / tCK4)||CA parity error to exit from command blocking waiting time, DRFM off
295|ca|tCAPAR_UNLOCK(DRFM on)|nCK4|-|=RU(tDRFM(min) / tCK4) + RU(tRP(min) / tCK4)||CA parity error to exit from command blocking waiting time, DRFM on
295|ca|tCAPAR_UNKNOWN|ns|?|?||Period before a CA parity error where commands except WR and WRA are not guaranteed to be executed
295|ca|tCAPAR_UNKNOWN_WR|ns|?|?||Period before a CA parity error where WR and WRA are not guaranteed to be executed
295|rck|tRCKHnD(avg)|tWCK(avg)|?|?|16,17|RCK High width without DCC (average)
295|rck|tRCKLnD(avg)|tWCK(avg)|?|?|16,17|RCK Low width without DCC (average)
296|rck|tRCKH(avg)|tWCK(avg)|?|?|16,17|RCK High width with DCC (average)
296|rck|tRCKL(avg)|tWCK(avg)|?|?|16,17|RCK Low width with DCC (average)
296|rck|tRCKH(abs)|tWCK(avg)|?|?|16|RCK High width (absolute)
296|rck|tRCKL(abs)|tWCK(avg)|?|?|16|RCK Low width (absolute)
296|rck|tWCK2RCK|ps|?|?|18|WCK to RCK offset
296|rck|tWCK2RCK_VOLT|ps/mV|-|?|19|WCK to RCK offset voltage variation
296|rck|tWCK2RCK_TEMP|ps/C|-|?|20|WCK to RCK offset temperature variation
296|rck|tRCK2LZ(CAPARBLK off)|ns|-|?|21|RCK High-Z to static preamble time, CAPARBLK disabled
296|rck|tRCK2LZ(CAPARBLK on)|ns|-|?|21|RCK High-Z to static preamble time, CAPARBLK enabled
296|rck|tRCK2HZ|ns|-|?|22|RCK static postamble to High-Z time
296|rck|tRCK_ST|nCK4|4|-|23|RCK static preamble
296|rck|tRCK_HS|nCK4|?|-|24|RCK high-speed preamble (note 24: RL - RCKEN - RCK_LS for RCKMODE 01B)
296|rck|tRCKPST|nCK4|2|?||RCK postamble
296|rck|tRCKST2SP|nCK4|=RCKEN + RCK_LS + tRCK_HS(min)|-|25|RCKSTRT to RCKSTOP command delay
296|rck|tRD2RCKSTOP|nCK4|=RL + DQERL + BL/8 + tRCKPST(min) - RCKSTOP_LAT|-|26|RD, RDA, RDTR, IRD, RDWTEC to RCKSTOP command delay
296|rck|tRCKSTRT2RD|nCK4|2|-|27|RCKSTRT to RD, RDA, RDTR, IRD, RDWTEC command delay
296|rck|tRCKSP2ST|ns|?|-|28|RCKSTOP to RCKSTRT or RD, RDA, RDTR, IRD, RDWTEC command delay
296|rck|tRCKSTOP2MR9_12|ns|=RCKSTOP_LAT x tCK4 + 4 x tCK4 + tRCK2HZ(max)|-|29|RCKSTOP to MR9 or MR12 MRS programming delay
296|rck|tRCKSTOP2PDE|nCK4|=RCKSTOP_LAT + 2|-||RCKSTOP to Power Down Entry command delay
296|rck|tRCKSTRT2PDE|nCK4|=RCKEN + RCK_LS + 2|-||RCKSTRT to Power Down Entry command delay
296|dqi|tWCK2DQI|ps|?|?|30|WCK to DQ/DQE offset for Write
296|dqi|tDQ2DQI|ps|?|?|31|DQ/DQE input skew
296|dqi|tWCK2DQI_VOLT|ps/mV|-|?|32|WCK to DQ/DQE offset voltage variation for Write
296|dqi|tWCK2DQI_TEMP|ps/C|-|?|33|WCK to DQ/DQE offset temperature variation for Write
297|dqo|tWCK2DQO|ps|?|?|34|WCK to DQ/DQE offset for Read
297|dqo|tDQ2DQO|ps|?|?|35|DQ/DQE output skew
297|dqo|tWCK2DQO_VOLT|ps/mV|-|?|36|WCK to DQ/DQE offset voltage variation for Read
297|dqo|tWCK2DQO_TEMP|ps/C|-|?|37|WCK to DQ/DQE offset temperature variation for Read
297|err|tSEV2ERR|nCK4|?|?|38|Read command to severity output delay
297|err|tWCK2ERRINT|ns|?|?|39|Internal ERR output delay with variable CAPARERR latency
297|err|tWCK2ERRO|ns|?|?|40|WCK to ERR output delay
297|err|tWCK2ERRO_VOLT|ps/mV|-|?|41|WCK to ERR output delay voltage variation
297|err|tWCK2ERRO_TEMP|ps/C|-|?|42|WCK to ERR output delay temperature variation
297|train|tCATE|ns|-|?||CA training entry to first valid sample delay
297|train|tCATE2RCK|ns|-|=tCATE(max) + tADR(max) - tCK4||CA training entry to RCK on delay
297|train|tADR|ns|?|?||CA sampling from CK4_0 (int) to data out delay
297|train|tCATX|ns|=MAX(10, 10 x tCK4)|-||CATX to CSP command delay
297|train|tDQE_POST|ns|=MAX(10, 10 x tCK4)|-||CA[4:0] valid following DQE transition
297|train|tCAT_RCK2DQ|ps|?|?||RCK rising to DQ valid window start delay
297|train|tCAT_DQ2DQ|ps|?|?|43|DQ to DQ output skew in CA training
297|train|tRCK_AON_CATX|ns|-|?|82|After CATX, RCK asynchronous restart when in RCK always on mode
297|train|tCSP_ACK_PRE|ns|?|-|89|Waiting time from CATX / Sleep exit with CA training to ERR output = 0 level
297|train|tCSP_ACK_POST|ns|?|-|89|Waiting time from successful CSP command to ERR output = +1 level
297|train|tPRECSP_NOP2|nCK4|?|-||Waiting time from last CA bus stress pattern until CSP command
297|train|tCAPAR2CSP|nCK4|=CAPAR2ERR + 2|-|44|Waiting time from a CA parity error to a CSP command that the DRAM requires to recognize it
297|train|tCSP_POST(CAPARBLK off)|ns|?|-|45|CSP command to valid command delay, CAPARBLK disabled
297|train|tCSP_POST(CAPARBLK on)|ns|?|-|45|CSP command to valid command delay, CAPARBLK enabled
297|train|tDCC|nCK4 or ns|?|-|46|Duty cycle corrector start to hold MRS command delay
298|train|tCAOSCO|ns|=MAX(40, 8 x tCK4)|-||Stop CAOSC MRS to CAOSC_COUNT_VALUE Info Read command delay
298|train|tCAOSCINT|ns|=MAX(40, 8 x tCK4)|-||Stop CAOSC MRS to Start CAOSC MRS command delay
298|info|tIRD2IRD|nCK4|?|-||Info Read to Info Read command delay, different info register address
298|info|tIRD2IRDSA|nCK4|=BL/8|-|47,48|Info Read to Info Read command delay, same info register address
298|row|tRC|ns|=tRAS(min) + tRP(min)|-|49|Activate to Activate or Refresh command period
298|row|tRAS|ns|?|=9 x tREFI(max)|50|Activate to Precharge command period
298|row|tRCDRD|ns|?|-||Activate to Read command delay
298|row|tRCDWR|ns|?|-||Activate to Write command delay
298|row|tRCDLTR|ns|?|-|51|Activate to LDFF command delay
298|row|tRCDRTR|ns|?|-|51|Activate to RDTR command delay
298|row|tRCDWTR|ns|?|-|51|Activate to WRTR command delay
298|row|tRRD|ns|?|-||Activate bank A to Activate bank B command delay
298|row|tRREFD|ns|?|-||Per-Bank Refresh to Activate, Per-Bank Refresh or LDFF command delay
298|row|tLTRR|ns|=tRREFD(min)|-||LDFF to Activate, PREab, PREpb, REFab (TR=H), REFpb command delay
298|row|tLTLTR|nCK4|4|-||LDFF to LDFF command delay
298|row|tLTRTR|nCK4|?|-|55|LDFF31 to RDTR command delay
298|row|tRPD|ns|=tPPD|-||PREpb to Activate (different bank), REFpb (different bank) or Mode Register Set command delay
298|row|tRTPSB|ns|?|-||Read to Precharge same bank command delay
298|row|tPPD|nCK4|2|-||Precharge to Precharge command delay
298|row|tRP|ns|?|-||Row precharge time
298|row|tWR|ns|?|-||Write recovery time
298|col|tCCD|nCK4|=BL/8|-|47,52,53|Read to Read or Write to Write different bank command delay
298|col|tCCDSB|nCK4|4|-|54|Read to Read or Write to Write same bank command delay
299|col|tRDTLT|nCK4|=RL + DQERL + BL/8 + 2|-|47,53|Read to LDFF command delay
299|col|tRTRTLT|nCK4|=RL + BL/8 + 2|-|47|RDTR or Info Read to LDFF command delay
299|col|tWRTLT|nCK4|=WL + BL/8 + RU(tWTR(min) / tCK4)|-|47,53|Write to LDFF command delay
299|col|tRDRTR|nCK4|=RL + DQERL + BL/8 + 2|-|47,53,56|Read to RDTR, RDWTEC or Info Read command delay
299|col|tRTRRD|nCK4|=RL + BL/8 + 2|-|47,53,56|RDTR, RDWTEC or Info Read to Read command delay
299|col|tRTRRTR|nCK4|=RL + BL/8 + 2|-|47,56|RDTR to RDWTEC or Info Read, RDWTEC to RDTR or Info Read, Info Read to RDTR or RDWTEC delay
299|col|tWTRTR|nCK4|=WL + BL/8 + 2|-|47,53,56|WRTR to RDTR, RDWTEC, Info Read or Read command delay
299|col|tWRWTR|nCK4|=WL + BL/8 + 2|-|47,53|Write to WRTR command delay
299|col|tWRRTR|nCK4|=WL + BL/8 + RU(tWTR(min) / tCK4)|-|47,53,56,57|Write to RDTR, RDWTEC or Info Read command delay
299|col|tWTRWR|nCK4|=WL + BL/8 + 2|-|47,53,58|WRTR to Write command delay
299|col|tWTR|ns|?|-|59|Internal Write to Read different bank command delay
299|col|tWTRSB|ns|?|-|60|Internal Write to Read same bank command delay
299|col|tRTW|nCK4|=RL + DQERL + BL/8 + 3 - WL + RU(tBTT / tCK4)|-|47,53,61|Read to Write or WRTR command delay
299|col|tRTRWR|nCK4|=RL + BL/8 + 3 - WL + RU(tBTT / tCK4)|-|47,53,61|RDTR, RDWTEC or Info Read to Write or WRTR command delay
299|col|tBTT|ns|=tWCK2DQO(max) - tWCK2DQI(min)|-|61|Bus turnaround time
299|col|tRDREFab|nCK4|=RL + DQERL + BL/8 + 2|-|47,53,56,62|Read, RDTR, RDWTEC or Info Read to REFab command delay
299|ref|tREFI|us|-|1.9||Average periodic refresh interval with REFab command
299|ref|tREFIPB|us|-|=tREFI(max) / 16||Average periodic refresh interval with REFpb command
299|ref|tRFCab|ns|?|-|63|REFab command period
299|ref|tRFCpb|ns|?|-||REFpb command period
299|ref|tRFMab|ns|?|-|64|RFMab command period
299|ref|tRFMpb|ns|?|-|64|RFMpb command period
299|ref|tRRF|ns|60|-||DRFM command cycle time per row
299|ref|tDRFM|ns|=2 x BRC x tRRF(min)|-|65|DRFM command duration
300|ref|tRAASRF|ns|?|-||Minimum time in Sleep Mode for per-bank RAA count to be reset to 0
300|ref|tABREF|ms|1|-|66|Minimum rate of REFab commands for impedance calibration updates
300|ref|tREFMRS|ns|=MAX(tKO, tMRD)|-|84|REFab (TR=H) to Mode Register Set command delay
300|ref|tREFLDFF|ns|=MAX(tKO, tRREFD)|-|84|REFab (TR=H) to LDFF command delay
300|ref|tKO|ns|?|-|67,84|REFab to next valid command delay
300|pd|tPD|ns|?|=9 x tREFI(max)||Power-Down entry to exit time
300|pd|tXP|nCK4|?|-||Power-Down exit time
300|pd|tACTPDE|nCK4|2|-||Activate to Power-Down Entry command delay
300|pd|tPREPDE|nCK4|2|-||Precharge to Power-Down Entry command delay
300|pd|tREFPDE|nCK4|2|-||REFpb, RFMab or RFMpb to Power-Down Entry command delay
300|pd|tREF_ECS_PDE|nCK4|?|-||REFab with TR = L to Power-Down Entry command delay and Auto ECS enabled (MR22 OP11 = 1B)
300|pd|tDRFMPDE|ns|=tDRFM(min)|-|65|DRFM to Power-Down Entry command delay
300|pd|tMRSPDE|nCK4|=tMOD(min)|-||MRS to Power-Down Entry command delay
300|pd|tRDPDE|nCK4|=RL + DQERL + BL/8 + 2|-|47|Read to Power-Down Entry command delay
300|pd|tRTRPDE|nCK4|=RL + BL/8 + 2|?|47|RDTR, RDWTEC or Info Read to Power-Down Entry command delay
300|pd|tWRPDE|nCK4|=WL + BL/8 + 2 + WRCRC2ERR|-|47|Write or WRTR to Power-Down Entry command delay
300|sr|tCPDED(CAPAR off or CAPAR2ERR 1-15)|nCK4|=MAX(10, CAPAR2ERR + 2)|-|68|RNOP2/CNOP2 commands required upon self refresh or sleep mode entry (CAPAR off or CAPAR on with CAPAR2ERR = 1-15)
300|sr|tCPDED(CAPAR2ERR = 0)|nCK4|=MAX(10, RU(tWCK2ERRINT(max) / tCK4) + 2)|-|68|RNOP2/CNOP2 commands required upon self refresh or sleep mode entry (CAPAR on with CAPAR2ERR = 0)
300|sr|tSR|ns|?|-||Self Refresh entry to exit time
300|sr|tXS|ns|=tRFCab(min)|-||Self Refresh exit to valid command delay
300|sr|tSRE2LDFF|ns|?|-||Self Refresh entry to LDFF command delay
300|sr|tSRE2RDTR|ns|?|-||Self Refresh entry to RDTR command delay
300|sr|tSRE2WRTR|ns|?|-||Self Refresh entry to WRTR command delay
301|sr|tSLEEP|ns|?|=9 x tREFI(max)||Sleep mode entry to exit time
301|sr|tHSLEEP|us|?|-||Hibernate Self Refresh sleep mode entry to exit time
301|sr|tSRFSLP|ns|?|-||Self Refresh sleep mode entry to exit time
301|sr|tSLX|ns|?|-||CA0 Low pulse width to exit from sleep mode
301|sr|tSLXFC|ns|?|-|69,70|Additional pause upon sleep mode exit after a WCK frequency change
301|sr|tSLX_ECS|ns|?|-||Self Refresh Sleep exit or CATX to CSP command delay when ECS operation is enabled (MR22 OP11 = 1B)
301|sr|tSLX_CAT|ns|see Table 154|see Table 154|70,71|Sleep mode exit (SLX2CAT = 1B or SRSLX2CAT = 1B) to CA training entry delay
301|sr|tSLXCAT2RCK|ns|-|=tSLX_CAT(max) + tADR(max) - tCK4||Sleep mode exit with CA training to RCK on delay
301|sr|tCSP_PRE|ns|see Table 154|see Table 154|70,71|Sleep mode exit to CSP command delay
301|sr|tRCK_AON_SLX(no frequency change)|ns|-|?|83|After SLX, RCK asynchronous restart when in RCK always on mode, no frequency change
301|sr|tRCK_AON_SLX(frequency change)|ns|-|?|83|After SLX, RCK asynchronous restart when in RCK always on mode, frequency change
301|sr|tPRESLE|nCK4|=RU(tRP(min) / tCK4) + 2|-||Precharge to Sleep Mode Entry command delay
301|sr|tREFabSLE(no sleep during refresh)|nCK4|=RU(tRFCab(min) / tCK4) + 2|-|88|REFab to Sleep Mode Entry command delay, Sleep during Refresh not supported
301|sr|tREFabSLE(sleep during refresh)|nCK4|=tKO|-|88|REFab to Sleep Mode Entry command delay, Sleep during Refresh supported
301|sr|tREFpbSLE(no sleep during refresh)|nCK4|=RU(tRFCpb(min) / tCK4) + 2|-|88|REFpb to Sleep Mode Entry command delay, Sleep during Refresh not supported
301|sr|tREFpbSLE(sleep during refresh)|nCK4|=tKO|-|88|REFpb to Sleep Mode Entry command delay, Sleep during Refresh supported
301|sr|tMRSSLE|nCK4|=tMOD(min)|-||MRS to Sleep Mode Entry command delay
301|sr|tRTRSLE|nCK4|=RL + BL/8 + 2|?|47|RDTR, RDWTEC or Info Read to Sleep Mode Entry command delay
301|sr|tRDASLE|nCK4|=MAX(RL + DQERL + BL/8 + 4, RTPSB + RU(tRP(min) / tCK4))|-|47|Read with Auto Precharge to Sleep Mode Entry command delay
301|sr|tWRASLE|nCK4|=WL + BL/8 + 2 + MAX(WRCRC2ERR, WR + RU(tRP(min) / tCK4))|-|47|Write with Auto Precharge to Sleep Mode Entry command delay
301|sr|tRDASRSE|nCK4|=MAX(RL + DQERL + BL/8 + 4, RTPSB + RU(tRP(min) / tCK4))|-|47|Read or Read with Auto Precharge to Self Refresh (TR=L) or Self Refresh Sleep Mode Entry command delay
301|sr|tWRASRSE|nCK4|=WL + BL/8 + 2 + MAX(WRCRC2ERR, WR + RU(tRP(min) / tCK4))|-|47|Write or Write with Auto Precharge to Self Refresh (TR=L) or Self Refresh Sleep Mode Entry command delay
302|sr|tWTRSLE|nCK4|=WL + BL/8 + 2 + WRCRC2ERR|-|47|WRTR to Sleep Mode Entry command delay
302|sr|tXHP|ns|10|-||CA0 Low pulse width to exit from Hibernate Self Refresh Sleep mode
302|sr|tXSH|us|500|-||Exit Hibernate Self Refresh Sleep mode to Self Refresh Sleep mode exit delay
302|mrs|tMRD|nCK4|?|-||Mode Register Set command period
302|mrs|tMOD|nCK4|?|-|72|Mode Register Set command update delay
302|mrs|tMOD15|nCK4|=2 x tMOD(min)|-|73|Mode Register 15 Set command update delay
302|mrs|tMODRCK|nCK4|?|-|74|Mode Register Set command update delay for RCK
302|mrs|tRDMRS|nCK4|=RL + DQERL + BL/8 + 2|-|47|Read to Mode Register Set command delay
302|mrs|tRTRMRS|nCK4|=RL + BL/8 + 2|-|47|RDTR, RDWTEC or Info Read to Mode Register Set command delay
302|mrs|tWRMRS|nCK4|=WL + BL/8 + WRCRC2ERR + 2|-|47|Write or WRTR to Mode Register Set command delay
302|mrs|tWRAMRS|nCK4|=WL + BL/8 + WRCRC2ERR + 2 + RU((tWR + tRP(min)) / tCK4)|-|47|Write with AutoPrecharge to Mode Register Set command delay
302|mrs|tACTMRS|nCK4|=tMRD(min)|-|75|Activate, REFpb or LDFF to Mode Register Set command delay
302|mrs|tRCKSTRT2MRS|nCK4|=RCKEN + 2|-|85|RCKSTRT to Mode Register Set command delay
302|mrs|tRCKSTOP2MRS|nCK4|=RCKSTOP_LAT + 2|-|86|RCKSTOP to Mode Register Set command delay (except MR9 and MR12)
302|mrs|tVREFCA|ns|?|-|76|VREFCA reference voltage change (MR14 OP[6:0]) settling time
302|mrs|tVREFCA2|ns|?|-|76|VREFCA settling time when changing Half VREFCA (MR14 OP11)
302|mrs|tVREFD|ns|?|-|77|VREFD change (MR16 OP[6:0]) settling time in PAM3 mode
302|mrs|tVREFD2|ns|?|-|77|VREFD change settling time in NRZ mode
302|mrs|tVREFD_mode|ns|?|-|77|VREFD settling time when switching between PAM3 and NRZ modes
303|ecs|tECSint(4Gb/channel)|ms|-|5.15|78|Average periodic interval of ECS events, 4 Gb per channel
303|ecs|tECSint(6Gb/channel)|ms|-|3.43|78|Average periodic interval of ECS events, 6 Gb per channel
303|ecs|tECSint(8Gb/channel)|ms|-|2.57|78|Average periodic interval of ECS events, 8 Gb per channel
303|ecs|tECSint(12Gb/channel)|ms|-|1.72|78|Average periodic interval of ECS events, 12 Gb per channel
303|ecs|tECSint(16Gb/channel)|ms|-|1.29|78|Average periodic interval of ECS events, 16 Gb per channel
303|ecs|tECSint(24Gb/channel)|ms|-|0.86|78|Average periodic interval of ECS events, 24 Gb per channel
303|ecs|tECSint(32Gb/channel)|ms|-|0.64|78|Average periodic interval of ECS events, 32 Gb per channel
303|ecs|tECSC|ns|=tRFCab(min)|-||Time to complete one ECS operation
303|ecs|tCSP2IRD_ECS|ns|?|-||CSP command following the Self Refresh intermediate state to IRD command delay for IRA[24:18] when ECS is enabled
303|ppr|tPGM|s|2|-||Post package repair (hPPR) programming time
303|ppr|tPGM_EXIT|ns|=tRP(min)|-||Post package repair (hPPR) exit time
303|ppr|tPGMPST|us|500|-||Post package repair (hPPR) address settling time
303|misc|tVS|us|?|-|79|DVS voltage stabilization time
303|misc|tDQMAPON|ns|?|?|80|DQ map mode on to stable output delay
303|misc|tDQMAPOFF|ns|-|?|80|DQ map mode off delay
303|misc|tODT_off|ns|?|?||ODT disable time before the start of the Read, RDTR, Info Read and RDWTEC DQ and DQE burst
303|misc|tODT_on|ns|?|?||ODT enable time after the end of the Read, RDTR, Info Read and RDWTEC DQ and DQE burst
216|init|tINIT0|ms|0.01|200||Power supply ramp time
216|init|tINIT1|us|200|-||RESET_n initial LOW time after power-up
216|init|tINIT2|ms|4|-||Time after RESET_n de-assertion before starting the WCK clock
216|init|tINIT3|nCK4|100|-||Stable CK4 (int.) clock cycles before CA Bus Training
216|init|tINIT4|ns|-|100||Time from RESET_n assertion to ERR and RCK High-Z and all DQ and DQE ODT off
216|init|tATS|ns|10|-||CA[4:0] setup time before RESET_n de-assertion
216|init|tATH|ns|10|-||CA[4:0] hold time after RESET_n de-assertion
216|init|tRES|ns|100|-||RESET_n LOW time with stable power
216|init|tVALTEMP|ms|4|?||Temperature sensing time after RESET_n deassertion
"""

# the Table 16 (initialisation) rows above carry page 216 as a placeholder replaced below by the real printed page
TABLE_PAGES = {"init": ("Table 16", 36)}

# The 25 rows of Tables 151-154: MR12 OP[8:4] code, fWCK upper bound (GHz) = 0.5 x code, data rate printed (Gbps).
RATE_ROWS = [(0, "NRZ", None)] + [(c, c * 0.5, 2 * c) for c in range(1, 25)]

LATENCY_TABLES = [
    ("Table 151", 307, "implicit CAPARBLK_LAT", ["RL", "WL", "RCKEN", "RCKSTOP_LAT"]),
    ("Table 152", 308, "explicit CAPARBLK_LAT", ["RL", "WL", "RCKEN", "RCKSTOP_LAT"]),
    ("Table 153", 309, "part 2", ["DQERL", "WRCRC2ERR", "RAS", "WR", "RTPSB", "CAPAR2ERR(fixed)", "CAPAR2ERR(variable)"]),
    ("Table 154", 310, "frequency dependent", ["tSLX_CAT", "tCSP_PRE"]),
]

# Legal mode-register code ranges (JESD239F section 4.1) used to bound the vendor profile.
MR_RANGES = [
    ("RL", "MR1 OP[5:0]", 10, 47, "Table 22", 1, "6-bit code, 001010B..101111B"),
    ("DQERL", "MR1 OP[11:8]", 0, 12, "Table 22", 1, "0000B..1100B"),
    ("WL", "MR2 OP[4:0]", 6, 31, "Table 23", 1, "5-bit code 00110B..11111B"),
    ("WRCRC2ERR(normal)", "MR2 OP[11:7]", 10, 31, "Table 23", 1, "IRA 43 DQ3 = 1; OP6 = 0"),
    ("WRCRC2ERR(extended)", "MR2 OP[11:6]", 10, 63, "Table 23", 1, "IRA 43 DQ3 = 0; codes 10..30 even-code form, 32..63"),
    ("RAS", "MR3 OP[6:0]", 4, 80, "Table 24", 1, "0000100B..1010000B"),
    ("WR", "MR4 OP[6:0]", 4, 80, "Table 25", 1, "0000100B..1010000B"),
    ("RTPSB(normal)", "MR4 OP[11:8]", 4, 15, "Table 25", 1, "IRA 43 DQ2 = 1"),
    ("RTPSB(extended)", "MR4 OP[11:7]", 4, 20, "Table 25", 1, "IRA 43 DQ2 = 0"),
    ("RCKEN", "MR9 OP[7:3]", 6, 37, "Table 30", 1, "5-bit code 00000B = 6 ... 11111B = 37"),
    ("RCKSTOP_LAT", "MR9 OP[11:9]", 10, 24, "Table 30", 1, "000B = 10 ... 111B = 24 in steps of 2"),
    ("CAPAR2ERR", "MR15 OP[11:8]", 0, 15, "Table 37", 1, "0000B = variable latency; 0001B..1111B = 1..15"),
    ("CAPARBLK_LAT", "MR15 OP[5:3]", 0, 7, "Table 37", 1, "000B = implicit; 001B..111B = 1..7"),
]


def q(s):
    return '"' + str(s).replace("\\", "\\\\").replace('"', '\\"') + '"'


def cell(tok):
    tok = tok.strip()
    if tok == "-":
        return "{ kind = \"dash\" }"
    if tok == "?":
        return "{ kind = \"vendor\" }"
    if tok.startswith("="):
        return "{ kind = \"formula\", expr = " + q(tok[1:].strip()) + " }"
    if tok.startswith("see "):
        return "{ kind = \"vendor\", see = " + q(tok[4:]) + " }"
    return "{ kind = \"number\", value = " + tok + " }"


def main():
    out = []
    out.append("# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD239F for internal use; the specification itself is not reproduced.")
    out.append("# GENERATED by tools/gddr7/gen_timing.py - do not edit.")
    out.append("")
    out.append("[meta]")
    out.append('source = "JEDEC JESD239F (GDDR7 SGRAM, August 2026), section 10 Tables 150-154; section 3.1 Table 16"')
    out.append('revision = "JESD239F, August 2026 (revision of JESD239E, May 2026)"')
    out.append('row_schema = "one [[param]] per printed row: id, group, name, desc, unit, min, max (cell objects), notes, src"')
    out.append('cell_kinds = ["number", "formula", "vendor", "dash"]')
    out.append('vendor_rule = "Table 150 note 3 (p.304): values in fields that are left blank are vendor specific; the vendor datasheet shall be consulted. The specification prints NO number for them; crates/gddr7 resolves them from a device profile that is DEFINED HERE, never presented as a spec value."')
    out.append('time_base = "tCK4 = 4 x tWCK (Table 150 note 6); nCK4 are CK4 cycles; RU() rounds up; formulas are as printed"')
    out.append('rate_axis = "Tables 151-154: 25 rows indexed by MR12 OP[8:4] (code 0 = NRZ default, fWCK <= fWCKNRZ; code n = 0.5 x n GHz upper bound)"')
    out.append("")
    n = 0
    counts = {"number": 0, "formula": 0, "vendor": 0, "dash": 0}
    kinds_seen = {}
    for line in ROWS.strip().split("\n"):
        page, group, name, unit, mn, mx, notes, desc = line.split("|", 7)
        n += 1
        pg = int(page)
        if group == "init":
            src = "JESD239F section 3.1 Table 16 (p.%d)" % 36
        else:
            src = "JESD239F section 10 Table 150 (p.%d)" % pg
        out.append("[[param]]")
        out.append("id = %d" % n)
        out.append("group = %s" % q(group))
        out.append("name = %s" % q(name))
        out.append("desc = %s" % q(desc))
        out.append("unit = %s" % q(unit))
        out.append("min = " + cell(mn))
        out.append("max = " + cell(mx))
        nl = [int(x) for x in notes.split(",") if x.strip()]
        out.append("notes = [" + ", ".join(str(x) for x in nl) + "]")
        out.append("src = %s" % q(src))
        out.append("")
        for t in (mn, mx):
            t = t.strip()
            k = "dash" if t == "-" else "vendor" if t == "?" or t.startswith("see ") else "formula" if t.startswith("=") else "number"
            counts[k] += 1
    out.append("# ---- per-rate latency tables (Tables 151-154): every printed cell is blank => vendor kind")
    out.append("")
    for tname, page, variant, cols in LATENCY_TABLES:
        out.append("[[latency_table]]")
        out.append("table = %s" % q(tname))
        out.append("variant = %s" % q(variant))
        out.append("columns = [" + ", ".join(q(c) for c in cols) + "]")
        out.append("cells = \"vendor\"")
        out.append('note = "all min/max cells are blank in the specification (verified on the rendered page); values come from the device profile"')
        out.append("src = %s" % q("JESD239F section 10 %s (p.%d)" % (tname, page)))
        out.append("")
    for code, f, rate in RATE_ROWS:
        out.append("[[rate]]")
        out.append("mr12_code = %d" % code)
        if f == "NRZ":
            out.append('fwck_ghz_upper = "NRZ default: fWCK <= fWCKNRZ(max) = 2 GHz"')
        else:
            out.append("fwck_ghz_upper = %s" % repr(f))
            out.append("data_rate_gbps = %d" % rate)
        out.append('src = "JESD239F section 10 Tables 151-154 row labels (p.307-310), MR12 OP[8:4] Table 33"')
        out.append("")
    out.append("# ---- legal mode-register code ranges bounding every profile value")
    out.append("")
    for name, field, lo, hi, tab, _, note in MR_RANGES:
        out.append("[[mr_range]]")
        out.append("name = %s" % q(name))
        out.append("field = %s" % q(field))
        out.append("min = %d" % lo)
        out.append("max = %d" % hi)
        out.append("note = %s" % q(note))
        out.append("src = %s" % q("JESD239F section 4.1 %s" % tab))
        out.append("")
    out.append("[counts]")
    out.append("params = %d" % n)
    for k, v in counts.items():
        out.append("cells_%s = %d" % (k, v))
    open(OUT, "w").write("\n".join(out) + "\n")
    print("rows", n, counts)


main()
