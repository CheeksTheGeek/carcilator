<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# HDMI 2.0 / 2.1 rule catalogue

Generated from the rule enums by `tests/catalogue2.rs` (`HDMI_WRITE_CATALOGUE=1`); the test fails if this file and the enums disagree.
`ID` is stable; `Since` is the specification revision that introduced the rule (`HDMI2-*`: 2.0, `HDMI21-*`: 2.1); `Source` is a section of the HDMI Specification Version 2.1 (which contains the 2.0 text; the 2.0 document is cited as `H20`) or `defined here`; `History` is how the rule's text or limit differs between revisions (`all`: identical).

## ALLM / HF-VSIF (HDMI21-L)

Auto Low-Latency Mode and the HDMI Forum Vendor Specific InfoFrame (2.1 only).

| ID | Name | Since | Source | Rule | History |
|----|------|-------|--------|------|---------|
| HDMI21-L1 | AllmCapability | 2.1 | 10.11, 10.3.2 | a Source does not set ALLM_Mode in the HF-VSIF unless the sink's HF-VSDB has the ALLM bit set | all |
| HDMI21-L2 | HfVsifFormat | 2.1 | 10.2 Tables 10-3, 10-4 | an HF-VSIF has packet type 0x81, version 1, OUI C4-5D-D8, version 1 in PB4, Length at most 27, reserved bits of PB5 clear and, with 3D_Valid clear, PB6..PB(Length) zero | all |
| HDMI21-L3 | HfVsifChecksum | 2.1 | 10.2 Table 10-4 | the byte-wide sum of the header and the HF-VSIF contents (determined by Length) plus the checksum is zero | all |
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
