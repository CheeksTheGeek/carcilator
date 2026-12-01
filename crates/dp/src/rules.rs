// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The DisplayPort rule catalogue. `A`: AUX_CH line coding and timing (DP2 3.4, 2.11.2). `X`: AUX transaction syntax (2.11). `D`: DPCD (2.12.3). `L`: link training and maintenance
//! (3.5.1.2, 3.5.1.3, 2.12.4). `H`: hot plug detect (3.3, Table 3-4). `M`: 8b/10b SST main link (2.2, 3.1.6, 3.5.1.1). `S`: secondary data packet ECC (2.2.6). `G`: 128b/132b channel
//! coding (3.5.2). `T`: MST (2.6, 2.14). `docs/ref/dp/rules.md` is generated from this enum by `tests/catalogue.rs` and gated against it. "DP2 n" is the VESA DisplayPort Standard
//! version 2.0 cited by section / table, "CTS-LL" the DisplayPort Link Layer Compliance Test Standard 1.0 cited by test number; "defined here" marks a number or a choice the
//! specifications leave open (README section 10).

use periph::rule_enum;

rule_enum! {
    /// A DisplayPort protocol rule.
    pub enum Rule {
        // ---- A: AUX_CH line ---------------------------------------------------------------------------------------------
        UiBounds => ("DP-A1", "DP2 Table 3-5 (UIMAN)", "every Manchester unit interval (half bit) on the AUX_CH is 0.4..0.6 us (1 Mbps nominal)"),
        PreSync => ("DP-A2", "DP2 3.4.1", "a transaction starts with 26..32 consecutive Manchester zeros (10..16 pre-charge pulses and the 16 zeros of the AUX_SYNC preamble)"),
        SyncEnd => ("DP-A3", "DP2 3.4.1, Figure 3-7", "the AUX_SYNC pattern ends with the line high for two bit periods and then low for two bit periods (the Manchester violation) before the first body bit"),
        StopPattern => ("DP-A4", "DP2 3.4.1, CTS-LL 4.2.1.2", "every transaction ends with the AUX STOP condition (high for two bit periods, low for two bit periods) and is then released"),
        ByteAligned => ("DP-A5", "DP2 2.11", "the transaction body is a whole number of bytes, every bit Manchester coded"),
        BusPark => ("DP-A6", "DP2 3.4.1, Table 3-5 (TAUX-BUS-PARK)", "the bus is parked (undriven) for at least 10 ns between the STOP of a request and the reply, and of a reply and the next request"),
        ReplyLatency => ("DP-A7", "DP2 2.11.2", "the DPRX starts its reply within 300 us after the STOP of the request"),
        RequestSpacing => ("DP-A8", "DP2 2.11.2, CTS-LL 4.2.1.1, 4.2.1.2", "after a request that got no (or an invalid) reply the DPTX waits at least 400 us (3.2 ms after a hot plug event or a sink wake) after its STOP before it sends the next request"),
        // ---- X: AUX transaction syntax ----------------------------------------------------------------------------------
        RequestCommand => ("DP-X1", "DP2 2.11.1.1, Tables 2-171, 2-173", "a request command is native write (1000b), native read (1001b) or an I2C-over-AUX write / read / status update request (0MMCCb, MOT bit 2, command 00b, 01b, 10b); everything else is reserved"),
        RequestLength => ("DP-X2", "DP2 2.11.3, Table 2-170", "the length byte of a request is at most 15 (1..16 bytes = LEN + 1)"),
        AddressOnly => ("DP-X3", "DP2 2.11.5", "an address-only request (no length byte) is an I2C-over-AUX request only"),
        RequestBody => ("DP-X4", "DP2 2.11.3.1, 2.11.3.2", "a write request carries exactly LEN + 1 data bytes and a read request carries no data bytes"),
        ReplyCommand => ("DP-X5", "DP2 2.11.1.2, Table 2-172, 2.11.4", "the reply command byte has its low nibble zero, a native reply field other than 11b, an I2C reply field other than 11b and the I2C field zero unless the native reply is ACK"),
        ReplyKind => ("DP-X6", "DP2 2.11.4.1", "the reply to a native write is ACK with no data, NACK with one byte M (the bytes written, less than requested) or DEFER with no data"),
        ReadReplyLength => ("DP-X7", "DP2 2.11.4.2", "the reply to a native read is ACK with 1..N data bytes (N requested, at most 16) or DEFER with no data"),
        UnsupportedAccess => ("DP-X8", "DP2 2.11.1.2, CTS-LL 5.2.1.5", "a native read of an unsupported DPCD address is answered with AUX_ACK and zero data (never NACK), a native write to an unsupported or read-only address with AUX_NACK and M = 0"),
        I2cReply => ("DP-X9", "DP2 2.11.1.2, 2.11.5.2", "an I2C-over-AUX write is answered with native ACK and I2C ACK (followed by M only when fewer bytes were written), I2C NACK or I2C DEFER (no data) and a read with data of at most the requested length"),
        StatusUpdate => ("DP-X10", "DP2 2.11.5.1, Table 2-173", "a Write_Status_Update_Request follows an I2C write that was answered with I2C DEFER or with ACK and a byte count M, and has the address of that write"),
        MalformedRequest => ("DP-X11", "DP2 3.4.1, CTS-LL 5.2.1.9", "a request that ends without the STOP condition (illegal syntax) is not answered"),
        DeferLimit => ("DP-X12", "DP2 3.5.1.2.3", "during link training a DPRX replies AUX_DEFER at most seven times in a row"),
        // ---- D: DPCD ---------------------------------------------------------------------------------------------------
        ReadOnlyWrite => ("DP-D1", "DP2 2.12.3.2 (Table 2-183), CTS-LL 5.2.1.5", "a write to the read-only receiver capability field (00000h..000FFh) is NACKed and changes nothing"),
        ReservedBits => ("DP-D2", "DP2 Tables 2-184, 2-185", "reserved bits of the link configuration and link / sink status registers read as zero (TRAINING_LANEx_SET bits 7:6, LANEx_y_STATUS bits 3 and 7, LANE_ALIGN_STATUS_UPDATED bits 5:2, SINK_STATUS bits 7:3)"),
        CapabilityValues => ("DP-D3", "DP2 Table 2-183", "the receiver capability field advertises DPCD_REV of 1.0 or above, a lane count of 1, 2 or 4 and a maximum link rate of 06h, 0Ah, 14h or 1Eh"),
        LinkConfigValues => ("DP-D4", "DP2 Table 2-184, 3.5.1.2", "LINK_BW_SET and LANE_COUNT_SET are written with defined values (06h 0Ah 14h 1Eh; 1, 2, 4 lanes) within the DPRX's capability"),
        EnhancedFraming => ("DP-D5", "DP2 2.2.1.2, Table 2-184 (00101h)", "a DPTX sets ENHANCED_FRAME_EN in LANE_COUNT_SET when the DPRX has ENHANCED_FRAME_CAP"),
        StatusConsistency => ("DP-D6", "DP2 3.5.1.2.3, 3.5.1.2.2", "the DPRX sets CHANNEL_EQ_DONE and SYMBOL_LOCKED only on lanes with CR_DONE, INTERLANE_ALIGN_DONE only when every enabled lane has all three bits, and sets no status bit of a disabled lane"),
        AdjustRequestLimits => ("DP-D7", "DP2 3.5.1.2, Table 3-2", "an ADJUST_REQUEST asks for voltage swing and pre-emphasis levels whose sum is at most 3"),
        // ---- L: link training and maintenance ---------------------------------------------------------------------------
        LaneSetWithPattern => ("DP-L1", "DP2 3.5.1.2", "whenever TRAINING_PATTERN_SET is written with a pattern the TRAINING_LANEx_SET registers of all enabled lanes are written too (before the status is read)"),
        ConfigBeforeTraining => ("DP-L2", "DP2 3.5.1.2", "LINK_BW_SET and LANE_COUNT_SET are written before the pattern is started and are not changed while a training pattern is selected"),
        StartLevel => ("DP-L3", "DP2 3.5.1.2.2, CTS-LL 4.3.1.1", "link training starts at voltage swing level 0 and pre-emphasis level 0 on all lanes"),
        CrWait => ("DP-L4", "DP2 3.5.1.2.2", "the DPTX waits at least 100 us after writing TPS1 (or new lane settings) before it reads LANEx_CR_DONE"),
        EqWait => ("DP-L5", "DP2 3.5.1.2.3", "the DPTX waits at least TRAINING_AUX_RD_INTERVAL (4 ms units, 400 us when 0) after writing TPS2 / TPS3 / TPS4 before it reads the equalization status"),
        HonourAdjust => ("DP-L6", "DP2 3.5.1.2, Table 2-185 (00206h)", "after a changed ADJUST_REQUEST the DPTX writes the requested voltage swing and pre-emphasis to TRAINING_LANEx_SET"),
        DriveCombination => ("DP-L7", "DP2 Table 3-2, Table 2-184 (00103h)", "the drive setting written to TRAINING_LANEx_SET has voltage swing + pre-emphasis <= 3, MAX_SWING_REACHED set exactly at swing level 3 and MAX_PRE-EMPHASIS_REACHED exactly at level 3 (four-level transmitter, defined here), reserved bits zero"),
        CrLoopLimit => ("DP-L8", "DP2 3.5.1.2.2, Figure 3-12", "the clock recovery loop is left (fall back to a lower rate) after five reads with the same ADJUST_REQUEST and no CR_DONE, at maximum swing, or after ten reads"),
        EqLoopLimit => ("DP-L9", "DP2 3.5.1.2.3, Figure 3-13", "the channel equalization loop runs at most five times"),
        FallbackOrder => ("DP-L10", "DP2 3.5.1.2.2.1, 3.5.1.2.3", "after a clock recovery failure the rate is lowered (at RBR the lane count is reduced to the locked lanes); after an equalization failure the lane count is reduced first and the rate only after one lane failed"),
        PatternSelect => ("DP-L11", "DP2 3.5.1.2, Table 3-11", "clock recovery uses TPS1; equalization uses TPS4 when the DPRX supports it, otherwise TPS3 when it supports it, otherwise TPS2"),
        ScramblingBit => ("DP-L12", "DP2 Table 2-184 (00102h), 3.5.1.2.3", "TRAINING_PATTERN_SET has SCRAMBLING_DISABLE set for TPS1, TPS2, TPS3 and clear for TPS4"),
        EndOfTraining => ("DP-L13", "DP2 3.5.1.2.3, 2.12.4.3", "training ends (success or abort) with TRAINING_PATTERN_SET written to 00h; a successful training leaves the Idle Pattern, not a training pattern, on the link"),
        MainLinkPattern => ("DP-L14", "DP2 3.5.1.2, Table 3-11, CTS-LL 4.3.1.1", "when TRAINING_PATTERN_SET selects a pattern every enabled lane transmits that pattern (TPS1 D10.2, TPS2 / TPS3 / TPS4 sequences, unscrambled except TPS4)"),
        LaneSkew => ("DP-L15", "DP2 2.2.1.6, 3.5.1.2.3, CTS-LL 4.3.1.1", "a lane is delayed by two link symbols against the previous lane (8b/10b)"),
        SinkCrDone => ("DP-L16", "DP2 3.5.1.2.2", "the DPRX reports no lane status (CR_DONE) before any training pattern was selected since the link came up"),
        // ---- H: hot plug detect -----------------------------------------------------------------------------------------
        HpdPulse => ("DP-H1", "DP2 3.3, Table 3-4", "every low pulse of HPD driven by the sink is an IRQ_HPD of 0.5..1.0 ms or a disconnect of more than 2.0 ms"),
        IrqSpacing => ("DP-H2", "DP2 3.3, Table 3-4 (IRQ_HPD Minimum Spacing)", "at least 2.0 ms pass between the end of an IRQ_HPD and the start of the next"),
        CapsAfterPlug => ("DP-H3", "DP2 3.5.1.2, 3.3 (Table 3-4)", "after HPD rises (or after a disconnect of more than 2 ms) the DPTX reads the receiver capability field (00000h..000FFh or 02200h..) before it writes any link configuration"),
        StatusAfterIrq => ("DP-H4", "DP2 3.3 (Table 3-4), 2.12.4.4", "after an IRQ_HPD the DPTX reads the link / sink status (00200h..00205h or the ESI registers) before it writes any link configuration"),
        // ---- M: 8b/10b SST main link ------------------------------------------------------------------------------------
        SymbolSet => ("DP-M1", "DP2 Table 3-9", "special symbols are only K23.7 (FE), K27.7 (BE), K28.0 (SR), K28.2 (SS), K28.3 (BF), K28.5 (BS), K28.6 (EOC), K29.7 (SE), K30.7 (FS) and K28.1 (CP); K28.4 and K28.7 are reserved"),
        BsSequence => ("DP-M2", "DP2 2.2.1.2, Table 2-4", "BS is the four-symbol sequence BS BF BF BS and SR is SR BF BF SR on every lane"),
        LaneAlign => ("DP-M3", "DP2 2.2.1.1, 2.2.1.6", "after removing the two-symbol lane skew the control symbols of a framing sequence sit in the same symbol cycle on all lanes"),
        VbidTriplet => ("DP-M4", "DP2 2.2.1.3, Figure 2-12", "a BS sequence is followed by VB-ID, Mvid[7:0], Maud[7:0] transported four times in total over the lanes (once per lane for 4 lanes, twice for 2, four times for 1), identical copies"),
        VbidBits => ("DP-M5", "DP2 2.2.1.3, Table 2-6", "VB-ID bit 7 is zero, Interlace and FieldID are zero for progressive video, VerticalBlanking is set exactly in the vertical blanking period (and with NoVideoStream), Mvid is 00h with NoVideoStream"),
        ScramblerReset => ("DP-M6", "DP2 3.1.6, 2.2.1.2", "the first BS sequence after training and then every 512th one is an SR sequence (the LFSR is reset by its last symbol), no other BS is"),
        DummyData => ("DP-M7", "DP2 2.2.1.4", "dummy and stuffing data symbols are 00h before scrambling"),
        TuStuffing => ("DP-M8", "DP2 2.2.1.4", "a transfer unit is 32..64 symbols per lane, stuffing is FS (omitted for one symbol), dummy data and FE, the last TU of a line has none and ends with BS"),
        LineFraming => ("DP-M9", "DP2 2.2.1.3, 2.2.1.4", "an active line is BE, the pixel data starting with pixel 0 on lane 0 and then BS; vertical blanking lines have BS and no BE"),
        LineLength => ("DP-M10", "DP2 2.2.1.3, Table 2-94 (HWidth)", "the pixel data of an active line fills exactly HWidth pixels over the lanes, zero padded"),
        MsaPacket => ("DP-M11", "DP2 2.2.4, Figure 2-18, Table 2-94", "the MSA packet is two SS per lane, the fields in the order of Figure 2-18 and SE, sent once per frame in the vertical blanking period, and its fields describe the transported video"),
        IdlePattern => ("DP-M12", "DP2 2.2.1.2, 2.12.4.3", "without a video stream the BS sequence (or SR) with NoVideoStream and Mvid 00h is sent every 8192 symbols (8188 symbols between sequences)"),
        SdpFraming => ("DP-M13", "DP2 2.2.1.4, Table 2-3", "SS and SE delimit a secondary data packet within blanking only, no other framing symbol is inside it, and an SS is always closed by an SE"),
        // ---- S: secondary data packets ----------------------------------------------------------------------------------
        EccHeader => ("DP-S1", "DP2 2.2.6, 2.2.6.1", "the four header bytes of a secondary data packet are protected by four RS(15,13) parity nibbles pairs that are correct"),
        EccPayload => ("DP-S2", "DP2 2.2.6, 2.2.6.1", "every 8 payload bytes of a secondary data packet are followed by 2 correct RS(15,13) parity bytes"),
        // ---- G: 128b/132b -----------------------------------------------------------------------------------------------
        SyncSymbol => ("DP-G1", "DP2 3.5.2.6, Tables 3-22", "a PHY sync symbol is 33CCCCCCh, 33F0F0F0h, 333C3C3Ch or XY111111h / XY444444h with XY one of 54h 5Eh AAh 22h ABh FFh 55h 89h"),
        SyncInterval => ("DP-G2", "DP2 3.5.2.4, 3.5.2.13, 3.5.2.13.2", "the PHY sync symbol is the 45th symbol of every 48 during link training (the 129 / 4 symbol super symbol structure) and the first symbol of the PHY logical frame of 384 symbols afterwards, on all lanes at once"),
        LtScramblerReset => ("DP-G3", "DP2 3.5.2.13, Table 3-26", "128b/132b_TPS2 starts with LT_SCRAMBLER_RESET, every 16th sync symbol is LT_SCRAMBLER_RESET, the others are PHY_SYNC_ONLY and POST_LT_SCRAMBLER_RESET ends the pattern"),
        CdiField => ("DP-G4", "DP2 3.5.2.3", "the control data indicator of a super symbol is 0011b (four data link symbols) or 1100b (otherwise) during link training"),
        ControlSymbolFormat => ("DP-G5", "DP2 3.5.2.5, Table 3-21", "a control link symbol is byte 0 = type, byte 1 = byte 0 inverted, byte 2 = byte 0, byte 3 = byte 1, the type value defined (BS, EOC, SE, SS, SF, BE, VCPF, LLCP_MARKER, Active Video Fill)"),
        SymbolTypeVector => ("DP-G6", "DP2 3.5.2.6, Table 3-22", "XY of a PHY sync symbol matches the control / data types of the next three symbols"),
        LtDataZero => ("DP-G7", "DP2 3.5.2.13, 3.5.2.4", "the data link symbols of 128b/132b_TPS2 are 00000000h before scrambling, scrambled with the lane's LFSR (seeds 1DBFBCh + lane)"),
        CodingSelect => ("DP-G8", "DP2 3.5.2.16", "MAIN_LINK_CHANNEL_CODING_SET is written (02h) before the link rate and lane count of a 128b/132b training, a 128b/132b training uses the rates 01h, 02h or 04h and the patterns 1h (128b/132b_TPS1) and 2h (128b/132b_TPS2) only"),
        NoSkew128 => ("DP-G9", "DP2 3.5.2.15", "a 128b/132b DPTX inserts no inter-lane link symbol skew: the PHY sync symbols of all lanes are in the same symbol cycle"),
        Tps1Pattern => ("DP-G10", "DP2 Table 3-26", "128b/132b_TPS1 has a transition on every serial bit (1010 repeating, defined here: the 32-bit symbol 55555555h)"),
        // ---- F: forward error correction (8b/10b RS(254,250)) ---------------------------------------------------------
        FecParity => ("DP-F1", "DP2 3.5.1.5.3, 3.5.1.5.4, Tables 3-13, 3-14, 3-15", "the five (eleven on one lane) parity codes and the four extra bits of CD_ADJ that follow the 250 (500) LL codes of an interleaved FEC block carry the four RS(254,250) parity symbols of the two interleaved encoders, split as Tables 3-14 / 3-15 define, and are data codes"),
        FecPm => ("DP-F2", "DP2 3.5.1.5.4, Table 3-13, 3.5.1.5.1", "FEC_PM (K28.1) is sent after the parity of every 256th (128th on one lane) interleaved FEC block, i.e. as every 65537th 8b/10b code, and K28.1 appears nowhere else on a lane while FEC encoding is enabled"),
        FecCdAdj => ("DP-F3", "DP2 3.5.1.5.4, Tables 3-16, 3-17", "the CD_ADJ code after the parity codes is one of the 16 codes of Table 3-16 for the case set by the running disparities after the last LL code and the last parity code, and it restores the disparity of the last LL code"),
        FecEnableSeq => ("DP-F4", "DP2 3.5.1.5.5, Table 3-18, Figure 3-26", "FEC_DECODE_EN is the control link symbol sequence of Table 3-18 (7 symbols on 2 / 4 lanes, 13 on one lane) on all lanes, uninterrupted, replacing the six (twelve) FEC_PARITY_PH symbols and the FEC_PM in front of the first FEC block, which follows immediately"),
        FecDisableSeq => ("DP-F5", "DP2 3.5.1.5.5, Table 3-18, Figure 3-27", "FEC_DECODE_DIS is the control link symbol sequence of Table 3-18 on all lanes, sent only in place of the parity and FEC_PM of the last block of a multiple of 256 (128) interleaved FEC blocks, and only while FEC is enabled"),
        FecEnableGuard => ("DP-F6", "DP2 3.5.1.5.5", "FEC_DECODE_EN is not sent before 1000 LL codes were transmitted after training completion and not within 1000 LL codes of the last FEC_DECODE_DIS"),
        FecReady => ("DP-F7", "DP2 3.5.1.5.5, Table 2-184 (00120h)", "FEC_READY in FEC_CONFIGURATION (00120h bit 0) is set before link training starts when FEC encoding is later enabled: FEC_DECODE_EN is only sent when FEC_READY was 1 at the start of the last training"),
        FecDuringTraining => ("DP-F8", "DP2 3.5.1.5, 3.5.1.5.5", "the DPTX does not enable FEC encoding until link training has completed (no FEC_DECODE_EN while a training pattern is selected)"),
        FecRunning => ("DP-F9", "DP2 3.5.1.5.5, Table 2-185 (00280h)", "an FEC-capable DPRX sets FEC_RUNNING_INDICATOR (00280h bit 2) within 5 ms of the FEC_DECODE_EN sequence and holds it until FEC_DECODE_DIS"),
        FecCapability => ("DP-F10", "DP2 Table 2-183 (00090h), 3.5.3.3", "an FEC_CAPABLE DPRX (00090h bit 0) sets the five error counter capability bits (5:1) and FEC_ERROR_REPORTING_POLICY_SUPPORTED (bit 7)"),
        FecCountRead => ("DP-F11", "DP2 3.5.3.3, Table 2-185 (00281h)", "the two bytes of FEC_ERROR_COUNT (00281h, 00282h) are read with a single AUX burst starting at 00281h"),
        // ---- R: LT-tunable PHY repeaters ---------------------------------------------------------------------------------
        LttprRecognition => ("DP-R1", "DP2 3.6.6.6.1", "an LTTPR-aware DPTX recognises the repeaters with a 5-byte native read of F0000h..F0004h before it writes PHY_REPEATER_MODE (F0003h) or uses a PHY_REPEATERx register"),
        LttprMode => ("DP-R2", "DP2 3.6, 3.6.6.1, 3.6.6.3, Table 2-198 (F0003h)", "PHY_REPEATER_MODE is written with 55h or AAh only, AAh only when PHY_REPEATER_CNT reads 80h, 40h, 20h, 10h, 08h, 04h, 02h or 01h, and a 128b/132b link uses AAh"),
        LttprTransparent => ("DP-R3", "DP2 3.6.1.3", "the PHY_REPEATERx registers (F0010h and above) are used only while the LTTPRs are in Non-transparent mode: in Transparent mode their replies are invalid"),
        LttprHopOrder => ("DP-R4", "DP2 3.6.6.1, 3.6.6.6.2", "the DPTX trains one link at a time starting at the repeater nearest to itself: the training of the next repeater starts only after the previous link achieved CR_DONE, SYMBOL_LOCKED, CHANNEL_EQ_DONE and INTERLANE_ALIGN_DONE on all lanes and its TRAINING_PATTERN_SET_PHY_REPEATERx was cleared"),
        LttprDprxWait => ("DP-R5", "DP2 3.6.6.1, 3.6.6.3", "the DPRX's TRAINING_PATTERN_SET (00102h) is written with a pattern only after the repeater nearest to the DPRX (and every other one) achieved all its link status bits"),
        LttprPatterns => ("DP-R6", "DP2 3.6.6.1", "an LTTPR link is trained with TPS1 (21h) for clock recovery and TPS4 (07h) for equalization"),
        LttprCapsFirst => ("DP-R7", "DP2 3.6.6.6.3", "the DPTX reads TRAINING_AUX_RD_INTERVAL_PHY_REPEATERx and TRANSMITTER_CAPABILITY_PHY_REPEATERx of a repeater before it starts to train the link into it"),
        LttprRdInterval => ("DP-R8", "DP2 3.6.6.1, Table 2-198 (F0020h)", "after the equalization pattern of an LTTPR link the DPTX reads that repeater's status no sooner than its TRAINING_AUX_RD_INTERVAL_PHY_REPEATERx (4 ms units, 400 us for 0)"),
        LttprCapValues => ("DP-R9", "DP2 Table 2-198 (F0000h..F000Fh)", "the LTTPR capability field reads: revision 14h or 20h, a link rate 06h / 0Ah / 14h / 1Eh, PHY_REPEATER_CNT 80h..01h or FFh, PHY_REPEATER_MODE 55h or AAh, 1, 2 or 4 lanes, and zero in F0008h..F000Fh"),
        LttprAck => ("DP-R10", "DP2 3.6.5.3", "an AUX write to an LTTPR register in Non-transparent mode is answered with AUX_ACK"),
        // ---- T: MST -----------------------------------------------------------------------------------------------------
        MtpStructure => ("DP-T1", "DP2 2.6.3", "an MTP is 64 time slots of four symbols, slot 0 is the MTPH (SR, ACT or fill) and the other 63 carry VC payload or 00h fill"),
        SrInterval => ("DP-T2", "DP2 3.1.6, 2.6.9.1", "the MTPH carries SR once every 1024 MTPs (65536 symbols)"),
        ActSequence => ("DP-T3", "DP2 2.6.5, Table 2-143", "ACT is C0 C1 C1 C0 in four consecutive MTPH time slots"),
        ActKeepout => ("DP-T4", "DP2 2.6.5", "ACT is not placed 36 to 5 MTPH slots before the SR, in the SR slot, nor 1 to 34 slots after it, and does not straddle them"),
        ActAfterUpdate => ("DP-T5", "DP2 2.6.5", "the DPTX sends ACT only after the VC payload ID table was updated (002C0h bit 0 read as 1) and a new allocation applies only after ACT"),
        PayloadCompact => ("DP-T6", "DP2 2.6.5, Figure 2-93", "VC payloads occupy contiguous time slots starting at slot 1 without gaps, at most 63 slots in total"),
        UnallocatedFill => ("DP-T7", "DP2 2.6.3", "unallocated time slots carry data 00h before scrambling"),
        SidebandCrc4 => ("DP-T8", "DP2 2.14.3.1.9", "the sideband message header CRC-4 (x^4 + x + 1) covers LCT through MSN and is correct"),
        SidebandCrc8 => ("DP-T9", "DP2 2.14.3.2.2", "the sideband message body CRC-8 (x^8 + x^7 + x^6 + x^4 + x^2 + 1) covers the data bytes and is correct"),
        SidebandFraming => ("DP-T10", "DP2 2.14.3.1, 2.14.3.1.4", "a sideband message has LCT <= 15, LCR <= LCT, a body length that is the data length plus one, at most 48 bytes in all, SMT on the first and EMT on the last message of a transaction"),
        PbnSlots => ("DP-T11", "DP2 2.6.4.1, 2.6.4.2", "the time slot count of a VC payload is CEIL(PBN / PBN per slot) with one PBN = 54/64 MBps and one slot = link bandwidth / 64"),
    }
}
