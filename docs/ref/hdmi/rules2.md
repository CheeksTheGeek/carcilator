<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# HDMI 2.0 / 2.1 rule catalogue

Generated from the rule enums by `tests/catalogue2.rs` (`HDMI_WRITE_CATALOGUE=1`); the test fails if this file and the enums disagree.
`ID` is stable; `Since` is the specification revision that introduced the rule (`HDMI2-*`: 2.0, `HDMI21-*`: 2.1); `Source` is a section of the HDMI Specification Version 2.1 (which contains the 2.0 text; the 2.0 document is cited as `H20`) or `defined here`; `History` is how the rule's text or limit differs between revisions (`all`: identical).

## ALLM / HF-VSIF (HDMI21-L)

Auto Low-Latency Mode and the HDMI Forum Vendor Specific InfoFrame (2.1 only).

| ID | Name | Since | Source | Rule | History |
|----|------|-------|--------|------|---------|
| HDMI21-L1 | AllmCapability | 2.1 | 10.11, 10.3.2 | a Source does not set ALLM_Mode in the HF-VSIF unless the sink's HF-VSDB has the ALLM bit set | all |
| HDMI2-L2 | HfVsifFormat | 2.0 | 10.2 Tables 10-3, 10-4 (H20 10.2, PB5 changed in 2.1) | an HF-VSIF (vendor InfoFrame with the OUI C4-5D-D8) has version 1, version 1 in PB4, Length at most 27, the reserved bits of PB5 clear (2.0: bits 7:1, 2.1: bits 3:2) and, with 3D_Valid clear, PB6..PB(Length) zero | 1.4: (1.4 has no HF-VSIF; the H14b-VSIF is HDMI-K7); 2.0: HF-VSIF PB5 = Rsvd(0) in bits 7:1 and 3D_Valid in bit 0 (H20 10.2 Table 10-4); 2.1: PB5 = CCBPC (7:4), Rsvd (3:2), ALLM_Mode (1), 3D_Valid (0): only bits 3:2 stay reserved (10.2 Table 10-4) |
| HDMI2-L3 | HfVsifChecksum | 2.0 | 10.2 Table 10-4 (H20 10.2) | the byte-wide sum of the header and the HF-VSIF contents (determined by Length) plus the checksum is zero | all |
| HDMI21-L4 | AllmSinkResponse | 2.1 | 10.11 (should) | a sink enables its low-latency mode within 1 s of an HF-VSIF with ALLM_Mode set and reverts within 1 s of one with ALLM_Mode cleared (when the user does not request it) | all |

## Extended Metadata Packet transport (HDMI21-M)

EMP framing, data set fields, MTW / FAPA transport (2.1 only).

| ID | Name | Since | Source | Rule | History |
|----|------|-------|--------|------|---------|
| HDMI21-M1 | Header | 2.1 | 8.8 Table 8-17 | an EMP has HB0 = 0x7F and the reserved bits 5:0 of HB1 clear | all |
| HDMI21-M2 | Sequence | 2.1 | 8.8 Table 8-17 | the first EMP of a data set has First = 1 and Sequence_Index 0, every following EMP First = 0 and the index incremented by one (255 wraps to 0); no EMP continues a data set that was never started or already ended | all |
| HDMI21-M3 | LastFlag | 2.1 | 8.8 Tables 8-18, 8-19 | Last is set exactly on the EMP that carries the final byte of the data set: 21 bytes in the first EMP, 28 in each further one, counted from Data_Set_Length | all |
| HDMI21-M4 | Fields | 2.1 | 8.8 Table 8-18 | PB0 bit 0 and PB1 are clear, DS_Type is not 3, Organization_ID is at most 3 and a vendor specific data set (Organization_ID 0) has a non-zero IEEE OUI in MD0..MD2 | all |
| HDMI21-M5 | UniqueSet | 2.1 | 8.8 (DS_Type 2) | a data set with DS_Type 2 has End = 1 and New = 1 | all |
| HDMI21-M6 | Mlds | 2.1 | 8.8 (Data_Set_Length, End, New) | a vendor specific data set has Data_Set_Length of at least 3; a Minimum Length Data Set (0 bytes, or 3 for Organization_ID 0) has End = 1 and New = 0 | all |
| HDMI21-M7 | New | 2.1 | 8.8 (New) | New is set on the first transmission of a data set and whenever its payload differs from the last one; DS_Type 0 repeats of an identical payload and DS_Type 1 duplicates clear it | all |
| HDMI21-M8 | DsTypeStable | 2.1 | 8.8 (DS_Type) | DS_Type of an EM Data Set ID does not change while its contents update | all |
| HDMI21-M9 | OncePerMtw | 2.1 | 10.10.1.2 | an Indicated EM Data Set is not transmitted more than once per MTW (the MTW is defined here: from the end of an active video region to the start of the next) | all |
| HDMI21-M10 | WholeMtw | 2.1 | 10.10.1.2 | all EMPs of an Indicated EM Data Set lie within a single MTW | all |
| HDMI21-M11 | NoInterleave | 2.1 | 10.10.1.2 | a data set is transmitted completely before the next data set is started: no EMP of another data set between its first and last EMP | all |
| HDMI21-M12 | Period | 2.1 | 8.8 (DS_Type 0 and 1), 10.10.2.1 | an EM Data Set with DS_Type 0 or 1 is transmitted at least once every 9 MTWs | all |
| HDMI21-M13 | Fapa | 2.1 | 10.10.1.1, 10.10.1.2 | an EMP of a data set with Sync = 1 is transmitted only inside the FAPA: from the first blank pixel after the last (or, with FAPA_start_location, after the first) active pixel until FAPA_End lines before the next active region | all |
| HDMI21-M14 | Support | 2.1 | 10.10.1.2, 10.10.2.1 | an EM Data Set is transmitted only if the sink's E-EDID indicates support (the Video Timing data set needs VRR or FVA; a vendor set needs its OUI) | all |
| HDMI21-M15 | VtemParams | 2.1 | 10.10.2.4 | a Video Timing EMP has DS_Type 0, Sync 0, VFR 1, AFR 0, Organization_ID 1, Data_Set_Tag 1 and Data_Set_Length 4 (0 for a Minimum Length Data Set) | all |

## eARC Common Mode Data Channel (HDMI21-A1..A37)

eARC discovery, heartbeat, transactions, registers and the Capabilities Data Structure (2.1 only).

| ID | Name | Since | Source | Rule | History |
|----|------|-------|--------|------|---------|
| HDMI21-A1 | CommaOn | 2.1 | 9.5.3.2.6 Table 9-31 (TeARC_RX_CONN_COMMA_ON) | a COMMA ON interval sent by the eARC RX lasts 9 .. 11 ms | all |
| HDMI21-A2 | CommaOff | 2.1 | 9.5.3.2.6 Table 9-31 (TeARC_RX_CONN_COMMA_OFF) | a COMMA OFF interval of the eARC RX lasts 9 .. 11 ms | all |
| HDMI21-A3 | CommaCount | 2.1 | 9.5.3.2.6 Table 9-31 (NeARC_RX_CONN_COMMA_COUNT) | an eARC RX that gets no heartbeat sends 9 .. 11 COMMA ON / OFF intervals in one discovery attempt (fewer only when the heartbeat came first) | all |
| HDMI21-A4 | CommaPattern | 2.1 | 9.5.3.2.6 Figures 9-24, 9-25 | a COMMA ON interval is the biphase-mark coding of the alternating bits 1 0 1 0 ... | all |
| HDMI21-A5 | RxConnStart | 2.1 | 9.5.3.2 Table 9-31 (TeARC_RX_CONN_START) | the eARC RX starts its first COMMA ON at most 200 ms after HPD goes high | all |
| HDMI21-A7 | HbWindow | 2.1 | 9.5.3.2.3 Table 9-31 (TeARC_TX_CONN_EARC_VALID) | the eARC TX answers a COMMA with its first heartbeat 1 .. 7 ms after the start of the COMMA OFF interval | all |
| HDMI21-A8 | TxCommaCount | 2.1 | 9.5.3.2 Table 9-31 (NeARC_TX_CONN_COMMA_COUNT) | the eARC TX starts its heartbeat only after at least 3 consecutive valid COMMA ON periods separated by valid COMMA OFF periods | all |
| HDMI21-A9 | HpdLow | 2.1 | 9.5.3.2 | the eARC TX keeps physical HPD low for at least 100 ms | all |
| HDMI21-A10 | RxDisconn | 2.1 | 9.5.3.2 Table 9-31 (TeARC_RX_DISCONN) | 50 ms after HPD goes low the eARC RX has returned to idle: it neither drives the line nor sends COMMA | all |
| HDMI21-A11 | TxDisconn | 2.1 | 9.5.3.2 Table 9-31 (TeARC_TX_DISCONN) | 50 ms after HPD goes low the eARC TX has returned to idle: it no longer drives the line | all |
| HDMI21-A12 | Heartbeat | 2.1 | 9.5.3.4 Table 9-31 (TeARC_HEARTBEAT) | in the eARC state the eARC TX starts a heartbeat sequence at least every 55 ms (the 45 ms minimum is a recommendation) | all |
| HDMI21-A13 | LostHeartbeat | 2.1 | 9.5.3.4, 9.5.3.2.2 Table 9-31 (TeARC_LOST_HEARTBEAT) | an eARC RX that gets no heartbeat starts a new COMMA sequence 120 .. 130 ms after the last one | all |
| HDMI21-A14 | CmBitTime | 2.1 | 9.5.3.1 Table 9-30 (TeARC_BIT_CM) | a Common Mode Data Channel bit time (a logical 0 between two level changes) is 0.95 .. 1.05 us | all |
| HDMI21-A15 | CmToggle | 2.1 | 9.5.3.1 Table 9-30 (TeARC_TGL_CM) | the level of a logical 1 toggles 0.475 .. 0.525 us after the start of its bit interval | all |
| HDMI21-A16 | PktFraming | 2.1 | 9.5.3.3.1 Figure 9-26 | a packet is 26 biphase-mark bits: preamble 111111, sync 0000, C/D, Rsvd = 0, 8 payload bits, 5 ECC bits and a parity bit | all |
| HDMI21-A17 | PktEcc | 2.1 | 9.5.3.3.1 Figure 9-27 | the 5 ECC bits are the BCH(15,10) code G(x) = x5 + x4 + x2 + 1 of C/D, Rsvd and the payload | all |
| HDMI21-A18 | PktParity | 2.1 | 9.5.3.3.1 | PARITY is the parity (0 for an even number of ones) of C/D, Rsvd, payload and ECC | all |
| HDMI21-A19 | CmdOpcode | 2.1 | 9.5.3.3.2 Table 9-33 | a command packet (C/D = 1) has one of the op codes 0x01, 0x02, 0x04, 0x08, 0x10, 0x20, 0x40 | all |
| HDMI21-A20 | CmdIssuer | 2.1 | 9.5.3.3.2 Table 9-33 | <eARC_READ>, <eARC_WRITE>, <CONT>, <STOP> and <RETRY> are issued by the eARC TX (Master), <ACK> and <NACK> by the eARC RX (Slave) | all |
| HDMI21-A21 | Sequence | 2.1 | 9.5.3.3.4 Table 9-36, Figures 9-30 .. 9-33 | packets follow the read and write transaction sequences of Table 9-36 (command, device ID, offset, data, CONT / STOP / RETRY, each answered by ACK, NACK or data) | all |
| HDMI21-A22 | NackUnsupported | 2.1 | 9.5.3.3.4, Table 9-35 | an eARC Slave answers a <Device ID> other than 0x74 and 0xA0 with <NACK> | all |
| HDMI21-A23 | Turnover | 2.1 | 9.5.3.3.1 Table 9-32 (TeARC_CM_TURNOVER) | the Slave starts its response at least 7 us after the parity bit of the Master packet | all |
| HDMI21-A24 | Response | 2.1 | 9.5.3.3.1 Table 9-32 (TeARC_CM_RESPONSE) | the Slave starts a required response at most 27 us after the parity bit | all |
| HDMI21-A25 | DriveStop | 2.1 | 9.5.3.3.1 Table 9-32 (TeARC_CM_DRIVE_STOP) | the Sender stops driving the line at most 2 us after the parity bit (the 1 us is read as typical) | all |
| HDMI21-A26 | MasterQuiet | 2.1 | 9.5.3.3.1 | the Master sends no packet during the Slave response window or while the Slave responds | all |
| HDMI21-A27 | StatReserved | 2.1 | 9.5.3.4 Table 9-37 | the reserved bits of EARC_RX_STAT (7:5, 2:1) and EARC_TX_STAT (6:5, 2:1) are 0 | all |
| HDMI21-A28 | EarcValid | 2.1 | 9.5.3.4 (EARC_VALID) | every eARC Write to EARC_TX_STAT in [TX DISC2] and [TX eARC] sets EARC_VALID | all |
| HDMI21-A29 | EarcHpdLow | 2.1 | 9.5.3.4 Table 9-38 (TEARC_HPD_LOW_MIN) | after the eARC RX clears EARC_HPD it does not set it again for 100 ms | all |
| HDMI21-A30 | HdmiHpdLow | 2.1 | 9.5.3.4 Table 9-38 (THDMI_HPD_LOW_MIN) | after the eARC TX clears HDMI_HPD it does not set it again for 100 ms + TeARC_HEARTBEAT,MAX (155 ms), measured between the ends of the two eARC Writes | all |
| HDMI21-A31 | ConfCopy | 2.1 | 9.5.3.4 (CAP_CHNG_CONF, STAT_CHNG_CONF) | the eARC TX copies CAP_CHNG and STAT_CHNG to CAP_CHNG_CONF and STAT_CHNG_CONF within 200 ms of the change | all |
| HDMI21-A32 | StatUpdate | 2.1 | 9.5.3.4 Table 9-38 (TEARC_CAP_CHNG_UPD, TEARC_STAT_CHNG_UPD) | the eARC RX sets CAP_CHNG (STAT_CHNG) within 100 ms of updating the Capabilities Data Structure (ERX_LATENCY) | all |
| HDMI21-A33 | CdsRead | 2.1 | 9.5.3.4 Table 9-38 (TEARC_CDS_RD_MAX), 9.5.3.6 | an eARC TX that sends more than Basic Audio starts reading the Capabilities Data Structure within 2 s after changing CAP_CHNG_CONF from 1 to 0 | all |
| HDMI21-A34 | LatencyReq | 2.1 | 9.5.3.5 Table 9-39 | ERX_LATENCY_REQ is written with 0 .. 250, 254 or 255 (251 .. 253 are reserved) | all |
| HDMI21-A35 | CdsStructure | 2.1 | 9.5.3.6 Table 9-41 | the Capabilities Data Structure starts with version 0x01, has at most 256 bytes and ends with an End Marker (0) when the last block does not end at offset 255 | all |
| HDMI21-A36 | CdsBlocks | 2.1 | 9.5.3.6 Tables 9-42, 9-43 | a Capabilities Block has reserved bits 7:5 clear, a BLOCK_ID of 1 .. 3 used once and a PAYLOAD_LENGTH of at least 1 that fits the structure | all |
| HDMI21-A37 | CdsLayout | 2.1 | 9.5.3.6 Table 9-44 | the Audio Stream Layout block has PAYLOAD_LENGTH 1, reserved bits clear, ONE_BIT_AUDIO_LAYOUT 0 .. 1 and MULTI_CH_LPCM_LAYOUT 0 .. 2 | all |

## eARC Differential Mode Audio Channel (HDMI21-A38..A50)

eARC audio transport: falling-edge-modulated biphase-mark, IEC 60958 framing, channel status, ECC and U-bit messages (2.1 only).

| ID | Name | Since | Source | Rule | History |
|----|------|-------|--------|------|---------|
| HDMI21-A38 | DmRate | 2.1 | 9.5.2.1 Table 9-21 (ReARC_BIT_AUDIO); outward rounding defined here | a falling-edge-modulated cell lasts between 1/98.304 MHz and 1/4.096 MHz (10172 .. 244141 ps, rounded outward) | all |
| HDMI21-A39 | DmAccuracy | 2.1 | 9.5.2.1 Table 9-21 (VarianceeARC_TX_BitRate); averaging over a sub-frame defined here | the bit rate of the eARC TX stays within 1000 ppm of the nominal rate, measured over each sub-frame (64 cells) | all |
| HDMI21-A40 | DmDuty | 2.1 | 9.5.2.1 Table 9-21 (DeARC_DM1); Figure 9-13 geometry defined here | the falling edge of a cell lies 35 .. 65 % of the cell after its rising edge (0.4 for a 0 cell, 0.6 for a 1 cell nominally) | all |
| HDMI21-A41 | DmBmc | 2.1 | 9.5.2.1 Figure 9-11 | in time slots 4 to 31 the biphase-mark code changes level at every bit boundary | all |
| HDMI21-A42 | DmParity | 2.1 | 9.5.2.1 (IEC 60958-1 parity bit); defined here | the parity bit (slot 31) makes the number of ones in slots 4 to 31 even | all |
| HDMI21-A43 | DmPreamble | 2.1 | 9.5.2.1, 9.5.2.2 (IEC 60958-1 preambles B, M, W; codes defined here) | sub-frames start with the preambles B (block start), W and M in the order B W M W M W ... with 192 frames per block | all |
| HDMI21-A44 | CsCombo | 2.1 | 9.5.2.2 Table 9-23 | channel status bits 0, 1, 3, 4, 5 of sub-frame 1 are one of the combinations of Table 9-23 | all |
| HDMI21-A45 | CsLayout | 2.1 | 9.5.2.2 Tables 9-24 .. 9-27 | channel status bits 44 .. 47 (and 32 .. 35 for One Bit Audio) carry a layout code defined for the audio type signalled in bits 0, 1, 3, 4, 5 | all |
| HDMI21-A46 | MuteLead | 2.1 | 9.5.2.5 Table 9-28 | the MUTE channel status bit is set for at least two IEC 60958-1 blocks before the audio format (any other channel status change) changes | all |
| HDMI21-A47 | FormatGap | 2.1 | 9.5.2.5 Table 9-31 (TeARC_TX_FORMAT_CHG) | the eARC TX holds the differential signal for at least 100 ms before it starts a new audio format | all |
| HDMI21-A48 | EccSyndrome | 2.1 | 9.5.2.4 Figure 9-19 | IEC 61937 audio carries the BCH(32,24) syndrome p0..p7 of each 24-bit word in bits 16..23 of the 27-bit payload, even bits of the two sub-frames interleaved | all |
| HDMI21-A49 | UbitCrc | 2.1 | 9.5.2.3 Figure 9-18 | the CRC of an ACP / ISRC1 / ISRC2 U-bit message is the CRC-8 G(x) = 1 + x2 + x3 + x4 + x8 (all ones initial) of CH7 .. PB27.0 | all |
| HDMI21-A50 | UbitFraming | 2.1 | 9.5.2.3 Table 9-29 | a U-bit message has the IU 1 constant, Count = 45, start bits 1 and the Common Header CH = 0 | all |

## VRR / FVA / Video Timing EMP (HDMI21-V)

Variable Refresh Rate, Fast Vactive and the Video Timing data set (2.1 only).

| ID | Name | Since | Source | Rule | History |
|----|------|-------|--------|------|---------|
| HDMI21-V1 | VtemReserved | 2.1 | 10.10.2.4 Table 10-31 | the reserved bits of MD0 (bits 3:2) and MD2 (bits 7:3) are clear | all |
| HDMI21-V2 | VtemDisabled | 2.1 | 10.10.2.4 | with VRR_EN = 0 the Source clears M_CONST, Base_Vfront, Base_Refresh_Rate and RB | all |
| HDMI21-V3 | VtemVic | 2.1 | 10.10.2.4 | with a non-zero VIC in the AVI InfoFrame the Source clears Base_Vfront, Base_Refresh_Rate and RB | all |
| HDMI21-V4 | VtemBaseRate | 2.1 | 10.10.2.4 (Base_Refresh_Rate) | with VIC = 0 and VRR_EN = 1 Base_Refresh_Rate is 50 Hz to 1023 Hz | all |
| HDMI21-V5 | VtemAccurate | 2.1 | 10.10.2.4 | with VIC = 0 and VRR_EN = 1 Base_Vfront, Base_Refresh_Rate (rounded to the nearest integer) and RB equal the base video timing | all |
| HDMI21-V6 | FvaFactorMax | 2.1 | 7.6.1 Table 7-13 | FVA_Factor does not exceed FVA_FactorMAX computed from the pixel clock, bits per pixel and the sink's maximum TMDS or FRL rate | all |
| HDMI21-V7 | FvaConstant | 2.1 | 7.6.1 | FVA_Factor stays constant until a context or configuration change | all |
| HDMI21-V8 | FvaAccurate | 2.1 | 7.6, 10.10.2.4 (FVA_Factor_M1), Table 7-12 | FVA_Factor_M1 + 1 equals the factor by which the transmitted Vsync and Vback exceed the base timing | all |
| HDMI21-V9 | VrrCapability | 2.1 | 10.3.2 (VRRMIN, FVA), 7.6 | VRR_EN is set only for a sink with a non-zero VRRMIN and FVA_Factor_M1 non-zero only for a sink with the FVA bit | all |
| HDMI21-V10 | MvrrMax | 2.1 | 7.6.3 | MVRR does not exceed MMAX = CEILING(fPixelClock / (Htotal x VRRMIN x 0.994) - Vtotal x FVA_Factor) | all |
| HDMI21-V11 | MvrrMin | 2.1 | 7.6.3 Table 7-15 | MVRR is not below MMIN of Table 7-15 (VRRMAX, CNMVRR and FVA dependent) | all |
| HDMI21-V12 | MvrrNegative | 2.1 | 7.6.3 | MVRR is not negative unless CNMVRR = 1 and both VRR and FVA are active | all |
| HDMI21-V13 | MDelta | 2.1 | 7.6.3 (should) | with MDelta = 1 the frame to frame change of MVRR stays within FLOOR(fPixelClock / Htotal x 0.5 / MIN(BRR, 120)) | all |
| HDMI21-V14 | MConstPair | 2.1 | 10.10.2.4, 7.6.3.4 | while M_CONST = 1 MVRR takes at most two values and they are sequential; M_CONST is cleared before MVRR leaves the pair | all |
| HDMI21-V15 | MConstError | 2.1 | 10.10.2.4 (+-0.1 %) | while M_CONST = 1 the accumulated frame period error against the target stays within 0.1 % of a frame period for no more than one frame in a row | all |
| HDMI21-V16 | CinemaVrr | 2.1 | 7.6.3.3 | with CinemaVRR and M_CONST = 1 the frame rate does not fall below 24/1.001 Hz | all |
| HDMI21-V17 | VrrBaseRate | 2.1 | 7.6 | VRR is used only with a base video timing of 50 Hz or more | all |
| HDMI21-V18 | VtemMissing | 2.1 | 10.10.2.4 | while VRR or FVA is active (the frame timing differs from the base timing) a Video Timing EMP that enables it is transmitted every MTW | all |
| HDMI21-V19 | VrrEdid | 2.1 | 10.3.2 (VRRMIN, VRRMAX, CNMVRR) | an HF-VSDB has VRRMIN at most 48, VRRMAX 0 or at least 100 (and 0 when VRRMIN is 0) and CNMVRR clear unless FVA is set and VRRMIN is non-zero | all |
