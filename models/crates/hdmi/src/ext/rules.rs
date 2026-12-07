// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Rules of the HDMI 2.1 ALLM (`HDMI21-L*`), Extended Metadata Packet transport (`HDMI21-M*`) and VRR / FVA (`HDMI21-V*`) checkers. Sections are those of the HDMI
//! Specification 2.1 (h21). They are new in 2.1 (the 2.0 document has no ALLM, EMP, VRR or FVA text) except the HF-VSIF format and checksum rules `HDMI2-L2` / `HDMI2-L3`: the
//! HF-VSIF exists in 2.0 (H20 10.2) and 2.1 only redefines PB5 (ALLM_Mode, CCBPC), see `rev::HISTORY`. Sink-internal "shall"s that no signal shows
//! (no interruption of presentation, mode change within 1 s except as modelled by [`crate::ext::allm::AllmSink`]) are listed as gaps in docs/ref/hdmi/README-ext.md.

use periph::rule_enum;

rule_enum! {
    /// ALLM and HF-VSIF rules.
    pub enum AllmRule {
        AllmCapability => ("HDMI21-L1", "10.11, 10.3.2", "a Source does not set ALLM_Mode in the HF-VSIF unless the sink's HF-VSDB has the ALLM bit set"),
        HfVsifFormat => ("HDMI2-L2", "10.2 Tables 10-3, 10-4 (H20 10.2, PB5 changed in 2.1)", "an HF-VSIF (vendor InfoFrame with the OUI C4-5D-D8) has version 1, version 1 in PB4, Length at most 27, the reserved bits of PB5 clear (2.0: bits 7:1, 2.1: bits 3:2) and, with 3D_Valid clear, PB6..PB(Length) zero"),
        HfVsifChecksum => ("HDMI2-L3", "10.2 Table 10-4 (H20 10.2)", "the byte-wide sum of the header and the HF-VSIF contents (determined by Length) plus the checksum is zero"),
        AllmSinkResponse => ("HDMI21-L4", "10.11 (should)", "a sink enables its low-latency mode within 1 s of an HF-VSIF with ALLM_Mode set and reverts within 1 s of one with ALLM_Mode cleared (when the user does not request it)"),
    }
}

rule_enum! {
    /// Extended Metadata Packet transport rules.
    pub enum EmpRule {
        Header => ("HDMI21-M1", "8.8 Table 8-17", "an EMP has HB0 = 0x7F and the reserved bits 5:0 of HB1 clear"),
        Sequence => ("HDMI21-M2", "8.8 Table 8-17", "the first EMP of a data set has First = 1 and Sequence_Index 0, every following EMP First = 0 and the index incremented by one (255 wraps to 0); no EMP continues a data set that was never started or already ended"),
        LastFlag => ("HDMI21-M3", "8.8 Tables 8-18, 8-19", "Last is set exactly on the EMP that carries the final byte of the data set: 21 bytes in the first EMP, 28 in each further one, counted from Data_Set_Length"),
        Fields => ("HDMI21-M4", "8.8 Table 8-18", "PB0 bit 0 and PB1 are clear, DS_Type is not 3, Organization_ID is at most 3 and a vendor specific data set (Organization_ID 0) has a non-zero IEEE OUI in MD0..MD2"),
        UniqueSet => ("HDMI21-M5", "8.8 (DS_Type 2)", "a data set with DS_Type 2 has End = 1 and New = 1"),
        Mlds => ("HDMI21-M6", "8.8 (Data_Set_Length, End, New)", "a vendor specific data set has Data_Set_Length of at least 3; a Minimum Length Data Set (0 bytes, or 3 for Organization_ID 0) has End = 1 and New = 0"),
        New => ("HDMI21-M7", "8.8 (New)", "New is set on the first transmission of a data set and whenever its payload differs from the last one; DS_Type 0 repeats of an identical payload and DS_Type 1 duplicates clear it"),
        DsTypeStable => ("HDMI21-M8", "8.8 (DS_Type)", "DS_Type of an EM Data Set ID does not change while its contents update"),
        OncePerMtw => ("HDMI21-M9", "10.10.1.2", "an Indicated EM Data Set is not transmitted more than once per MTW (the MTW is defined here: from the end of an active video region to the start of the next)"),
        WholeMtw => ("HDMI21-M10", "10.10.1.2", "all EMPs of an Indicated EM Data Set lie within a single MTW"),
        NoInterleave => ("HDMI21-M11", "10.10.1.2", "a data set is transmitted completely before the next data set is started: no EMP of another data set between its first and last EMP"),
        Period => ("HDMI21-M12", "8.8 (DS_Type 0 and 1), 10.10.2.1", "an EM Data Set with DS_Type 0 or 1 is transmitted at least once every 9 MTWs"),
        Fapa => ("HDMI21-M13", "10.10.1.1, 10.10.1.2", "an EMP of a data set with Sync = 1 is transmitted only inside the FAPA: from the first blank pixel after the last (or, with FAPA_start_location, after the first) active pixel until FAPA_End lines before the next active region"),
        Support => ("HDMI21-M14", "10.10.1.2, 10.10.2.1", "an EM Data Set is transmitted only if the sink's E-EDID indicates support (the Video Timing data set needs VRR or FVA; a vendor set needs its OUI)"),
        VtemParams => ("HDMI21-M15", "10.10.2.4", "a Video Timing EMP has DS_Type 0, Sync 0, VFR 1, AFR 0, Organization_ID 1, Data_Set_Tag 1 and Data_Set_Length 4 (0 for a Minimum Length Data Set)"),
    }
}

rule_enum! {
    /// Video Timing EMP, VRR and FVA rules.
    pub enum VrrRule {
        VtemReserved => ("HDMI21-V1", "10.10.2.4 Table 10-31", "the reserved bits of MD0 (bits 3:2) and MD2 (bits 7:3) are clear"),
        VtemDisabled => ("HDMI21-V2", "10.10.2.4", "with VRR_EN = 0 the Source clears M_CONST, Base_Vfront, Base_Refresh_Rate and RB"),
        VtemVic => ("HDMI21-V3", "10.10.2.4", "with a non-zero VIC in the AVI InfoFrame the Source clears Base_Vfront, Base_Refresh_Rate and RB"),
        VtemBaseRate => ("HDMI21-V4", "10.10.2.4 (Base_Refresh_Rate)", "with VIC = 0 and VRR_EN = 1 Base_Refresh_Rate is 50 Hz to 1023 Hz"),
        VtemAccurate => ("HDMI21-V5", "10.10.2.4", "with VIC = 0 and VRR_EN = 1 Base_Vfront, Base_Refresh_Rate (rounded to the nearest integer) and RB equal the base video timing"),
        FvaFactorMax => ("HDMI21-V6", "7.6.1 Table 7-13", "FVA_Factor does not exceed FVA_FactorMAX computed from the pixel clock, bits per pixel and the sink's maximum TMDS or FRL rate"),
        FvaConstant => ("HDMI21-V7", "7.6.1", "FVA_Factor stays constant until a context or configuration change"),
        FvaAccurate => ("HDMI21-V8", "7.6, 10.10.2.4 (FVA_Factor_M1), Table 7-12", "FVA_Factor_M1 + 1 equals the factor by which the transmitted Vsync and Vback exceed the base timing"),
        VrrCapability => ("HDMI21-V9", "10.3.2 (VRRMIN, FVA), 7.6", "VRR_EN is set only for a sink with a non-zero VRRMIN and FVA_Factor_M1 non-zero only for a sink with the FVA bit"),
        MvrrMax => ("HDMI21-V10", "7.6.3", "MVRR does not exceed MMAX = CEILING(fPixelClock / (Htotal x VRRMIN x 0.994) - Vtotal x FVA_Factor)"),
        MvrrMin => ("HDMI21-V11", "7.6.3 Table 7-15", "MVRR is not below MMIN of Table 7-15 (VRRMAX, CNMVRR and FVA dependent)"),
        MvrrNegative => ("HDMI21-V12", "7.6.3", "MVRR is not negative unless CNMVRR = 1 and both VRR and FVA are active"),
        MDelta => ("HDMI21-V13", "7.6.3 (should)", "with MDelta = 1 the frame to frame change of MVRR stays within FLOOR(fPixelClock / Htotal x 0.5 / MIN(BRR, 120))"),
        MConstPair => ("HDMI21-V14", "10.10.2.4, 7.6.3.4", "while M_CONST = 1 MVRR takes at most two values and they are sequential; M_CONST is cleared before MVRR leaves the pair"),
        MConstError => ("HDMI21-V15", "10.10.2.4 (+-0.1 %)", "while M_CONST = 1 the accumulated frame period error against the target stays within 0.1 % of a frame period for no more than one frame in a row"),
        CinemaVrr => ("HDMI21-V16", "7.6.3.3", "with CinemaVRR and M_CONST = 1 the frame rate does not fall below 24/1.001 Hz"),
        VrrBaseRate => ("HDMI21-V17", "7.6", "VRR is used only with a base video timing of 50 Hz or more"),
        VtemMissing => ("HDMI21-V18", "10.10.2.4", "while VRR or FVA is active (the frame timing differs from the base timing) a Video Timing EMP that enables it is transmitted every MTW"),
        VrrEdid => ("HDMI21-V19", "10.3.2 (VRRMIN, VRRMAX, CNMVRR)", "an HF-VSDB has VRRMIN at most 48, VRRMAX 0 or at least 100 (and 0 when VRRMIN is 0) and CNMVRR clear unless FVA is set and VRRMIN is non-zero"),
    }
}
