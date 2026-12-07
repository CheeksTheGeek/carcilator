// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Serial ATA rule catalogue. Every Source names a clause, table or figure of Serial ATA Revision 3.2 (Gold, 7 August 2013), written
//! "SATA 3.2 <clause>"; `defined here` marks a number or a reading the specification leaves open (and ACS-3 / AHCI, which are not on disk).
//! "(should)" marks a recommendation. Groups: O = OOB and Phy initialization, E = encoding and frame shape, L = Link layer handshakes,
//! P = power states, T = transport (FIS), C = command protocols, D = device identification and SET FEATURES.

use periph::rule_enum;

rule_enum! {
    pub enum Rule {
        // ---- O: OOB signalling and the power-on sequence (7.7.1, 8.4) ------------------------------------------------------------------
        BurstLength => ("SATA-O1", "SATA 3.2 Table 59 (COMINIT/COMRESET and COMWAKE transmit burst length), 7.7.1.1", "every OOB burst lasts 103.5 ns to 109.9 ns"),
        ResetGap => ("SATA-O2", "SATA 3.2 Table 59 (COMINIT/COMRESET transmit gap length), 7.7.1.3", "the gaps of a COMRESET / COMINIT signal last 310.4 ns to 329.6 ns"),
        WakeGap => ("SATA-O3", "SATA 3.2 Table 59 (COMWAKE transmit gap length), 7.7.1.5", "the gaps of a COMWAKE signal last 103.5 ns to 109.9 ns"),
        SignalBursts => ("SATA-O4", "SATA 3.2 7.7.1.3, 7.7.1.5; 8.4.2 HP1 b", "every OOB signal has at least six bursts (a COMRESET a multiple of six)"),
        IdleAfterReset => ("SATA-O5", "SATA 3.2 7.7.1.3", "the interface is held inactive at least 525 ns after the last burst of a COMRESET / COMINIT"),
        IdleAfterWake => ("SATA-O6", "SATA 3.2 7.7.1.5", "the interface is held inactive at least 175 ns after the last burst of a COMWAKE"),
        DeviceWakeIdle => ("SATA-O7", "SATA 3.2 7.7.1.5; 8.4.3 DP6 e", "the device holds the interface inactive no more than 228.3 ns (175 ns + two Gen1 Dwords) after a COMWAKE"),
        ComInitResponse => ("SATA-O8", "SATA 3.2 8.4.3 DP2 b; 13.1", "the device sends COMINIT within 10 ms of the de-qualification of a received COMRESET"),
        HostD102Start => ("SATA-O9", "SATA 3.2 8.4.2 HP6 b", "the host starts transmitting D10.2 within 533 ns (20 Gen1 Dwords) after COMWAKE is negated"),
        AlignDwell => ("SATA-O10", "SATA 3.2 8.4.3 DP6; 7.7.1.3 step 6", "the device sends ALIGNP at each speed for 54.6 us (2 048 Gen1 Dword times) before it steps down"),
        HostAlignWait => ("SATA-O11", "SATA 3.2 8.4.2 HP6 2; 7.7.1.3 step 7", "the host waits 873.8 us (32 768 Gen1 Dwords) for the first ALIGNP before it restarts the power-on sequence (without reset speed negotiation)"),
        SpeedOrder => ("SATA-O12", "SATA 3.2 8.4.3 DP6, DP10", "the device starts at its highest speed and only steps down, one speed at a time"),
        WakeSpeed => ("SATA-O13", "SATA 3.2 8.4.3 DP6 a; 8.4.4.3", "after Partial / Slumber the device sends ALIGNP at the speed negotiated at power-on"),
        // ---- E: encoding, primitives, frame shape (9.2 - 9.5) ----------------------------------------------------------------------------
        CodeValid => ("SATA-E1", "SATA 3.2 9.2.3.6.1 (Tables 87, 88), 9.2.5.2", "every transmitted character is a valid 8b/10b code for the running disparity"),
        ControlPlacement => ("SATA-E2", "SATA 3.2 9.2.3.6.3 (Table 88), 9.6.1 d C, D", "K28.3 / K28.5 occur only in byte 0 of a Dword and the Dword is a primitive of Table 92"),
        FrameCrc => ("SATA-E3", "SATA 3.2 9.5.1, 9.5.3, Appendix A.1", "the CRC Dword of a frame is the CRC (initial value 52325032h) of the FIS Dwords before scrambling"),
        FrameLength => ("SATA-E4", "SATA 3.2 9.5.1", "a frame holds no more than 2 064 Dwords between SOFP and EOFP, including the FIS type and the CRC"),
        AlignPair => ("SATA-E5", "SATA 3.2 Table 91 (ALIGNP), 9.4.8", "ALIGNP primitives are sent in pairs: an even number of consecutive ALIGNP"),
        AlignInterval => ("SATA-E6", "SATA 3.2 9.4.7.3 (interval of at most 256 Dwords); defined here: 254 other Dwords between pairs", "two ALIGNP are sent at an interval of at most 256 Dwords"),
        ContRepeat => ("SATA-E7", "SATA 3.2 9.4.7.1", "a primitive is transmitted at least twice before CONTP follows it"),
        ContPrimitive => ("SATA-E8", "SATA 3.2 9.4.7.1 a - k", "CONTP follows only HOLDP, HOLDAP, PMREQ_PP, PMREQ_SP, R_ERRP, R_IPP, R_OKP, R_RDYP, SYNCP, WTRMP or X_RDYP"),
        ContStartup => ("SATA-E9", "SATA 3.2 9.4.7.1; 9.6.2 L1 d", "no CONTP is used until 10 non-ALIGNP primitives have been transmitted after the link came up"),
        // ---- L: Link layer handshakes (9.6) -----------------------------------------------------------------------------------------------
        SofAfterRdy => ("SATA-L1", "SATA 3.2 9.6.3 LT1:1, LT2:1, LT3", "SOFP is sent only after R_RDYP answered the X_RDYP"),
        XrdyFirst => ("SATA-L2", "SATA 3.2 9.6.3 LT1, LT2", "a frame is announced with X_RDYP before SOFP"),
        DataInFrame => ("SATA-L3", "SATA 3.2 9.1.1, 9.6.3 LT3 - LT8", "data Dwords are sent only between SOFP and EOFP (and as CONTP filler)"),
        HoldaLatency => ("SATA-L4", "SATA 3.2 9.4.9.1", "HOLDAP answers HOLDP within 20 Dword times at Gen1 / Gen2 and 24 at Gen3"),
        FrameShape => ("SATA-L5", "SATA 3.2 9.1.1, 9.5.1", "a frame holds at least the FIS type Dword and the CRC Dword"),
        WtrmAfterEof => ("SATA-L6", "SATA 3.2 9.6.3 LT8, LT9", "after EOFP the sender transmits WTRMP until R_OKP or R_ERRP arrives, and WTRMP is sent only then"),
        StatusMatchesCrc => ("SATA-L7", "SATA 3.2 9.6.4 LR6, LR7, LR8, LR9", "the receiver answers R_OKP only to a frame whose CRC was good"),
        SyncAfterStatus => ("SATA-L8", "SATA 3.2 9.6.3 LT9:1, LT9:2; 9.6.4 LR8, LR9", "the sender returns to SYNCP after R_OKP / R_ERRP (within 8 Dwords, defined here)"),
        SyncEscape => ("SATA-L9", "SATA 3.2 9.6.3 LT4:5, LT5:7, LT6:5", "a SYNCP from the receiver ends the frame: the sender answers with SYNCP (within 8 Dwords, defined here)"),
        IdleSync => ("SATA-L10", "SATA 3.2 9.6.2 L1, 9.6.4 LR3 - LR9", "receiver primitives (R_IPP, R_OKP, R_ERRP, HOLDAP) are sent only while the other end has a frame in progress (grace of 8 Dwords, defined here)"),
        // ---- P: power states (8.1, 8.4.4.4, 8.5, 9.6.5) -----------------------------------------------------------------------------------
        PmAckCount => ("SATA-P1", "SATA 3.2 9.6.5 LPM3", "a power mode request is acknowledged with 4 to 16 PMACKP primitives"),
        PmNakDeny => ("SATA-P2", "SATA 3.2 9.6.2 L1:6; 9.6.5 LPM4", "an end that does not accept power management requests answers PMREQ_xP with PMNAKP, not PMACKP"),
        PmAfterReset => ("SATA-P3", "SATA 3.2 9.6.2 L1 note e", "the host does not request Partial / Slumber between a reset and the device signature"),
        PartialExit => ("SATA-P4", "SATA 3.2 Table 78 (Partial); 8.4.4.3", "the far end answers a COMWAKE from Partial within 10 us"),
        SlumberExit => ("SATA-P5", "SATA 3.2 Table 78 (Slumber); 8.4.4.3", "the far end answers a COMWAKE from Slumber within 10 ms"),
        DevslpMinAssert => ("SATA-P6", "SATA 3.2 8.5.1.1; Table 79 (MDAT)", "DEVSLP stays asserted at least 10 ms once asserted"),
        DevslpHostQuiet => ("SATA-P7", "SATA 3.2 8.5.1.1 b", "the host initiates no communication while DEVSLP is asserted (10 us debounce, defined here)"),
        // ---- T: transport, FIS layouts (10.5) -----------------------------------------------------------------------------------------------
        FisTypeDefined => ("SATA-T1", "SATA 3.2 10.5.2.1 (Figure 274)", "the FIS type is one the specification defines"),
        FisLength => ("SATA-T2", "SATA 3.2 10.5.5 - 10.5.12 (FIS layouts)", "the length of a FIS fits its type (27h 5, 34h 5, 39h 1, 41h 7, 58h 3, 5Fh 5, A1h 2 Dwords)"),
        ReservedZero => ("SATA-T3", "SATA 3.2 10.4 / 10.5.4", "reserved fields of a FIS are transmitted as zero"),
        FisDirection => ("SATA-T4", "SATA 3.2 10.5.2.1 (Figure 274)", "a FIS type is sent only in the direction Figure 274 gives it"),
        PmPortZero => ("SATA-T5", "SATA 3.2 10.5.6 - 10.5.12 (PM Port)", "an endpoint device sets PM Port to 0 in device to host FISes"),
        DataFisSize => ("SATA-T6", "SATA 3.2 10.5.12.2", "a Data FIS carries 1 to 2 048 Dwords"),
        DmaSetupAlign => ("SATA-T7", "SATA 3.2 10.5.9.1", "DMA Buffer Offset bits 1:0 and DMA Transfer Count bit 0 are zero"),
        BistModes => ("SATA-T8", "SATA 3.2 10.5.10.2 (Table 99)", "the F, L and T bits of a BIST Activate FIS are mutually exclusive and A, S, P are used only with T"),
        AutoActivateEnabled => ("SATA-T9", "SATA 3.2 10.5.9.4.2; 13.3.3", "the DMA Setup auto-activate bit is set only after the host enabled the optimization"),
        NonZeroOffset => ("SATA-T10", "SATA 3.2 13.3.2", "a non-zero DMA Buffer Offset is used only after the host enabled non-zero offsets"),
        DataContext => ("SATA-T11", "SATA 3.2 10.5.12.3", "a Data FIS follows the context a PIO Setup, DMA Activate, DMA Setup or DMA command gives it"),
        PioDataCount => ("SATA-T12", "SATA 3.2 10.5.12.3", "the Data FIS after a PIO Setup holds the number of bytes of its Transfer Count"),
        FpdmaAtomic => ("SATA-T13", "SATA 3.2 10.5.9.5", "no FIS other than data is sent between a DMA Setup and the exhaustion of its transfer count (unless ERR)"),
        CommandWhileBusy => ("SATA-T14", "SATA 3.2 10.5.5.3", "the host sends no command FIS while BSY or DRQ is set in the shadow Status register (except DEVICE RESET)"),
        CrcErrorStatus => ("SATA-T15", "SATA 3.2 10.5.3", "after a CRC error on a Data FIS the device's Register FIS has ERR set, BSY and DRQ clear and ABRT set"),
        // ---- C: command protocols (11.x, 12.2, 13.6) -----------------------------------------------------------------------------------------
        NonDataStatus => ("SATA-C1", "SATA 3.2 11.7 DND1", "a non-data command ends with a Register Device to Host FIS with I set and BSY, DRQ clear"),
        PioInSequence => ("SATA-C2", "SATA 3.2 11.8 DPIOI1", "PIO Setup of a data-in block: D = 1, I = 1, DRQ = 1 and BSY = 0 first, E_Status BSY = 0 / DRQ = 0 on the last block and BSY = 1 / DRQ = 0 on the others"),
        PioOutSequence => ("SATA-C3", "SATA 3.2 11.9 DPIOO1, DPIOO3", "PIO Setup of a data-out block: D = 0, DRQ = 1, E_Status BSY = 1 / DRQ = 0, I = 0 on the first block and 1 on the others; the final Register FIS has I = 1"),
        DmaInStatus => ("SATA-C4", "SATA 3.2 11.10 DDMAI2", "a DMA data-in command ends with a Register Device to Host FIS with I set and BSY, DRQ clear"),
        DmaOutStatus => ("SATA-C5", "SATA 3.2 11.11 DDMAO3", "a DMA data-out command ends with a Register Device to Host FIS with I set and BSY, DRQ clear"),
        NcqIssueAck => ("SATA-C6", "SATA 3.2 11.15 DFPDMAQ2", "a queued command is acknowledged with a Register Device to Host FIS with BSY, DRQ and I clear"),
        NcqTag => ("SATA-C7", "SATA 3.2 13.6.4.1 (TAG), 13.2.2.16", "the TAG of a queued command is unique among outstanding commands and not above IDENTIFY word 75"),
        NcqSetup => ("SATA-C8", "SATA 3.2 11.15 DFPDMAQ3, DFPDMAQ5, DFPDMAQ6", "the DMA Setup of a queued command carries its TAG as buffer identifier, D matching the direction and I = 0"),
        NcqStatus => ("SATA-C9", "SATA 3.2 11.15 DFPDMAQ10; 13.6.4.2", "a Set Device Bits FIS returning queued status has I = 1 and ACT bits only for outstanding tags"),
        NcqErrorFlow => ("SATA-C10", "SATA 3.2 11.15 DFPDMAQ13; 12.2 HFPDMAQ8", "after a queued command error the host reads the NCQ Command Error log before it issues another command"),
        SoftResetFlow => ("SATA-C11", "SATA 3.2 11.4; 13.1.2", "the device sends its signature after the FIS that clears SRST and not before"),
        Signature => ("SATA-C12", "SATA 3.2 11.2 (Figures 307, 308)", "the device signature has Count 01h, LBA 01h and 00h 00h (14h EBh with PACKET), Error 01h and Status bits 7, 3:0 clear"),
        PacketSequence => ("SATA-C13", "SATA 3.2 11.12", "the PIO Setup that follows the PACKET command receives the command packet: D = 0, Transfer Count 12 or 16"),
        // ---- D: IDENTIFY DEVICE and SET FEATURES (13.2, 13.3) ----------------------------------------------------------------------------------
        IdSataCaps => ("SATA-D1", "SATA 3.2 13.2.2.17 - 13.2.2.20", "IDENTIFY word 76 bit 0 is 0 and a speed bit (3:1) is set; bit 0 of words 77, 78 and 79 is 0"),
        IdQueueDepth => ("SATA-D2", "SATA 3.2 13.2.2.16", "IDENTIFY word 75 is at most 31 (NCQ supports at most 32 queued commands)"),
        IdMajorRev => ("SATA-D3", "SATA 3.2 13.2.2.26", "IDENTIFY word 222 bits 15:12 are 1h"),
        IdUdma => ("SATA-D4", "SATA 3.2 13.2.2.22", "IDENTIFY word 88 bits 5:0 are set (Ultra DMA modes 0 to 5)"),
        IdHwConfig => ("SATA-D5", "SATA 3.2 13.2.2.24", "IDENTIFY word 93 is 0000h"),
        IdEnabledSubset => ("SATA-D6", "SATA 3.2 13.2.2.20", "a feature enabled in word 79 is supported in word 78"),
        SetFeaturesCode => ("SATA-D7", "SATA 3.2 13.3.1 (Tables 102, 103)", "SET FEATURES 10h / 90h names a feature value 01h to 0Ah in Count"),
        IdSpeed => ("SATA-D8", "SATA 3.2 13.2.2.18", "IDENTIFY word 77 bits 3:1 hold the negotiated signaling speed"),
    }
}
