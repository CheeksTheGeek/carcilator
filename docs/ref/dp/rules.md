<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# DisplayPort rule catalogue

Generated from the `dp::Rule` enum by `crates/dp/tests/catalogue.rs` (`DP_WRITE_CATALOGUE=1`); the test fails if this file and the enum disagree.
`ID` is stable. `Source` is `DP2 <section>` = VESA DisplayPort Standard 2.0, `CTS-LL <test>` = DisplayPort Link Layer Compliance Test Standard 1.0, or `defined here` (README.md section 10).
Every row has a negative test (`crates/dp/tests/negatives.rs`) that must report exactly that ID.

| ID | Name | Source | Rule |
|----|------|--------|------|
| DP-A1 | UiBounds | DP2 Table 3-5 (UIMAN) | every Manchester unit interval (half bit) on the AUX_CH is 0.4..0.6 us (1 Mbps nominal) |
| DP-A2 | PreSync | DP2 3.4.1 | a transaction starts with 26..32 consecutive Manchester zeros (10..16 pre-charge pulses and the 16 zeros of the AUX_SYNC preamble) |
| DP-A3 | SyncEnd | DP2 3.4.1, Figure 3-7 | the AUX_SYNC pattern ends with the line high for two bit periods and then low for two bit periods (the Manchester violation) before the first body bit |
| DP-A4 | StopPattern | DP2 3.4.1, CTS-LL 4.2.1.2 | every transaction ends with the AUX STOP condition (high for two bit periods, low for two bit periods) and is then released |
| DP-A5 | ByteAligned | DP2 2.11 | the transaction body is a whole number of bytes, every bit Manchester coded |
| DP-A6 | BusPark | DP2 3.4.1, Table 3-5 (TAUX-BUS-PARK) | the bus is parked (undriven) for at least 10 ns between the STOP of a request and the reply, and of a reply and the next request |
| DP-A7 | ReplyLatency | DP2 2.11.2, 3.6.5.3 | the DPRX starts its reply within 300 us after the STOP of the request; every LTTPR between the DPTX and the DPRX adds at most 350 us (its AUX request and response delays together) |
| DP-A8 | RequestSpacing | DP2 2.11.2, CTS-LL 4.2.1.1, 4.2.1.2 | after a request that got no (or an invalid) reply the DPTX waits at least 400 us (3.2 ms after a hot plug event or a sink wake, and with LTTPRs present) after its STOP before it sends the next request |
| DP-X1 | RequestCommand | DP2 2.11.1.1, Tables 2-171, 2-173 | a request command is native write (1000b), native read (1001b) or an I2C-over-AUX write / read / status update request (0MMCCb, MOT bit 2, command 00b, 01b, 10b); everything else is reserved |
| DP-X2 | RequestLength | DP2 2.11.3, Table 2-170 | the length byte of a request is at most 15 (1..16 bytes = LEN + 1) |
| DP-X3 | AddressOnly | DP2 2.11.5 | an address-only request (no length byte) is an I2C-over-AUX request only |
| DP-X4 | RequestBody | DP2 2.11.3.1, 2.11.3.2 | a write request carries exactly LEN + 1 data bytes and a read request carries no data bytes |
| DP-X5 | ReplyCommand | DP2 2.11.1.2, Table 2-172, 2.11.4 | the reply command byte has its low nibble zero, a native reply field other than 11b, an I2C reply field other than 11b and the I2C field zero unless the native reply is ACK |
| DP-X6 | ReplyKind | DP2 2.11.4.1 | the reply to a native write is ACK with no data, NACK with one byte M (the bytes written, less than requested) or DEFER with no data |
| DP-X7 | ReadReplyLength | DP2 2.11.4.2 | the reply to a native read is ACK with 1..N data bytes (N requested, at most 16) or DEFER with no data |
| DP-X8 | UnsupportedAccess | DP2 2.11.1.2, CTS-LL 5.2.1.5 | a native read of an unsupported DPCD address is answered with AUX_ACK and zero data (never NACK), a native write to an unsupported or read-only address with AUX_NACK and M = 0 |
| DP-X9 | I2cReply | DP2 2.11.1.2, 2.11.5.2 | an I2C-over-AUX write is answered with native ACK and I2C ACK (followed by M only when fewer bytes were written), I2C NACK or I2C DEFER (no data) and a read with data of at most the requested length |
| DP-X10 | StatusUpdate | DP2 2.11.5.1, Table 2-173 | a Write_Status_Update_Request follows an I2C write that was answered with I2C DEFER or with ACK and a byte count M, and has the address of that write |
| DP-X11 | MalformedRequest | DP2 3.4.1, CTS-LL 5.2.1.9 | a request that ends without the STOP condition (illegal syntax) is not answered |
| DP-X12 | DeferLimit | DP2 3.5.1.2.3 | during link training a DPRX replies AUX_DEFER at most seven times in a row |
| DP-D1 | ReadOnlyWrite | DP2 2.12.3.2 (Table 2-183), CTS-LL 5.2.1.5 | a write to the read-only receiver capability field (00000h..000FFh) is NACKed and changes nothing |
| DP-D2 | ReservedBits | DP2 Tables 2-184, 2-185 | reserved bits of the link configuration and link / sink status registers read as zero (TRAINING_LANEx_SET bits 7:6, LANEx_y_STATUS bits 3 and 7, LANE_ALIGN_STATUS_UPDATED bits 5:2, SINK_STATUS bits 7:3) |
| DP-D3 | CapabilityValues | DP2 Table 2-183 | the receiver capability field advertises DPCD_REV of 1.0 or above, a lane count of 1, 2 or 4 and a maximum link rate of 06h, 0Ah, 14h or 1Eh |
| DP-D4 | LinkConfigValues | DP2 Table 2-184, 3.5.1.2 | LINK_BW_SET and LANE_COUNT_SET are written with defined values (06h 0Ah 14h 1Eh; 1, 2, 4 lanes) within the DPRX's capability |
| DP-D5 | EnhancedFraming | DP2 2.2.1.2, Table 2-184 (00101h) | a DPTX sets ENHANCED_FRAME_EN in LANE_COUNT_SET when the DPRX has ENHANCED_FRAME_CAP |
| DP-D6 | StatusConsistency | DP2 3.5.1.2.3, 3.5.1.2.2 | the DPRX sets CHANNEL_EQ_DONE and SYMBOL_LOCKED only on lanes with CR_DONE, INTERLANE_ALIGN_DONE only when every enabled lane has all three bits, and sets no status bit of a disabled lane |
| DP-D7 | AdjustRequestLimits | DP2 3.5.1.2, Table 3-2 | an ADJUST_REQUEST asks for voltage swing and pre-emphasis levels whose sum is at most 3 |
| DP-L1 | LaneSetWithPattern | DP2 3.5.1.2 | whenever TRAINING_PATTERN_SET is written with a pattern the TRAINING_LANEx_SET registers of all enabled lanes are written too (before the status is read) |
| DP-L2 | ConfigBeforeTraining | DP2 3.5.1.2 | LINK_BW_SET and LANE_COUNT_SET are written before the pattern is started and are not changed while a training pattern is selected |
| DP-L3 | StartLevel | DP2 3.5.1.2.2, CTS-LL 4.3.1.1 | link training starts at voltage swing level 0 and pre-emphasis level 0 on all lanes |
| DP-L4 | CrWait | DP2 3.5.1.2.2 | the DPTX waits at least 100 us after writing TPS1 (or new lane settings) before it reads LANEx_CR_DONE |
| DP-L5 | EqWait | DP2 3.5.1.2.3 | the DPTX waits at least TRAINING_AUX_RD_INTERVAL (4 ms units, 400 us when 0) after writing TPS2 / TPS3 / TPS4 before it reads the equalization status |
| DP-L6 | HonourAdjust | DP2 3.5.1.2, Table 2-185 (00206h) | after a changed ADJUST_REQUEST the DPTX writes the requested voltage swing and pre-emphasis to TRAINING_LANEx_SET |
| DP-L7 | DriveCombination | DP2 Table 3-2, Table 2-184 (00103h) | the drive setting written to TRAINING_LANEx_SET has voltage swing + pre-emphasis <= 3, MAX_SWING_REACHED set exactly at swing level 3 and MAX_PRE-EMPHASIS_REACHED exactly at level 3 (four-level transmitter, defined here), reserved bits zero |
| DP-L8 | CrLoopLimit | DP2 3.5.1.2.2, Figure 3-12 | the clock recovery loop is left (fall back to a lower rate) after five reads with the same ADJUST_REQUEST and no CR_DONE, at maximum swing, or after ten reads |
| DP-L9 | EqLoopLimit | DP2 3.5.1.2.3, Figure 3-13 | the channel equalization loop runs at most five times |
| DP-L10 | FallbackOrder | DP2 3.5.1.2.2.1, 3.5.1.2.3 | after a clock recovery failure the rate is lowered (at RBR the lane count is reduced to the locked lanes); after an equalization failure the lane count is reduced first and the rate only after one lane failed |
| DP-L11 | PatternSelect | DP2 3.5.1.2, Table 3-11 | clock recovery uses TPS1; equalization uses TPS4 when the DPRX supports it, otherwise TPS3 when it supports it, otherwise TPS2 |
| DP-L12 | ScramblingBit | DP2 Table 2-184 (00102h), 3.5.1.2.3 | TRAINING_PATTERN_SET has SCRAMBLING_DISABLE set for TPS1, TPS2, TPS3 and clear for TPS4 |
| DP-L13 | EndOfTraining | DP2 3.5.1.2.3, 2.12.4.3 | training ends (success or abort) with TRAINING_PATTERN_SET written to 00h; a successful training leaves the Idle Pattern, not a training pattern, on the link |
| DP-L14 | MainLinkPattern | DP2 3.5.1.2, Table 3-11, CTS-LL 4.3.1.1 | when TRAINING_PATTERN_SET selects a pattern every enabled lane transmits that pattern (TPS1 D10.2, TPS2 / TPS3 / TPS4 sequences, unscrambled except TPS4) |
| DP-L15 | LaneSkew | DP2 2.2.1.6, 3.5.1.2.3, CTS-LL 4.3.1.1 | a lane is delayed by two link symbols against the previous lane (8b/10b) |
| DP-L16 | SinkCrDone | DP2 3.5.1.2.2 | the DPRX reports no lane status (CR_DONE) before any training pattern was selected since the link came up |
| DP-H1 | HpdPulse | DP2 3.3, Table 3-4 | every low pulse of HPD driven by the sink is an IRQ_HPD of 0.5..1.0 ms or a disconnect of more than 2.0 ms |
| DP-H2 | IrqSpacing | DP2 3.3, Table 3-4 (IRQ_HPD Minimum Spacing) | at least 2.0 ms pass between the end of an IRQ_HPD and the start of the next |
| DP-H3 | CapsAfterPlug | DP2 3.5.1.2, 3.3 (Table 3-4) | after HPD rises (or after a disconnect of more than 2 ms) the DPTX reads the receiver capability field (00000h..000FFh or 02200h..) before it writes any link configuration |
| DP-H4 | StatusAfterIrq | DP2 3.3 (Table 3-4), 2.12.4.4 | after an IRQ_HPD the DPTX reads the link / sink status (00200h..00205h or the ESI registers) before it writes any link configuration |
| DP-H5 | StatusReadTime | DP2 3.3 (Table 3-4), 2.12.4.4, CTS-LL 4.3.2.1, 4.3.2.4 | after an IRQ_HPD the DPTX reads the link / sink status (00200h .. 00205h or the ESI registers) within 100 ms of the rising edge of HPD |
| DP-H6 | LinkMaintenance | CTS-LL 4.3.2.1 .. 4.3.2.4, DP2 2.12.4.4 | when the status read after an IRQ_HPD shows a lost symbol lock, clock recovery lock or inter-lane alignment on a trained link the DPTX re-trains the link (TRAINING_PATTERN_SET written) within 100 ms (defined here); when all locks are set it does not re-train within 10 ms |
| DP-M1 | SymbolSet | DP2 Table 3-9 | special symbols are only K23.7 (FE), K27.7 (BE), K28.0 (SR), K28.2 (SS), K28.3 (BF), K28.5 (BS), K28.6 (EOC), K29.7 (SE), K30.7 (FS) and K28.1 (CP); K28.4 and K28.7 are reserved |
| DP-M2 | BsSequence | DP2 2.2.1.2, Table 2-4 | BS is the four-symbol sequence BS BF BF BS and SR is SR BF BF SR on every lane |
| DP-M3 | LaneAlign | DP2 2.2.1.1, 2.2.1.6 | after removing the two-symbol lane skew the control symbols of a framing sequence sit in the same symbol cycle on all lanes |
| DP-M4 | VbidTriplet | DP2 2.2.1.3, Figure 2-12 | a BS sequence is followed by VB-ID, Mvid[7:0], Maud[7:0] transported four times in total over the lanes (once per lane for 4 lanes, twice for 2, four times for 1), identical copies |
| DP-M5 | VbidBits | DP2 2.2.1.3, Table 2-6 | VB-ID bit 7 is zero, Interlace and FieldID are zero for progressive video, VerticalBlanking is set exactly in the vertical blanking period (and with NoVideoStream), Mvid is 00h with NoVideoStream |
| DP-M6 | ScramblerReset | DP2 3.1.6, 2.2.1.2 | the first BS sequence after training and then every 512th one is an SR sequence (the LFSR is reset by its last symbol), no other BS is |
| DP-M7 | DummyData | DP2 2.2.1.4 | dummy and stuffing data symbols are 00h before scrambling |
| DP-M8 | TuStuffing | DP2 2.2.1.4 | a transfer unit is 32..64 symbols per lane, stuffing is FS (omitted for one symbol), dummy data and FE, the last TU of a line has none and ends with BS |
| DP-M9 | LineFraming | DP2 2.2.1.3, 2.2.1.4 | an active line is BE, the pixel data starting with pixel 0 on lane 0 and then BS; vertical blanking lines have BS and no BE |
| DP-M10 | LineLength | DP2 2.2.1.3, Table 2-94 (HWidth) | the pixel data of an active line fills exactly HWidth pixels over the lanes, zero padded |
| DP-M11 | MsaPacket | DP2 2.2.4, Figure 2-18, Table 2-94 | the MSA packet is two SS per lane, the fields in the order of Figure 2-18 and SE, sent once per frame in the vertical blanking period, and its fields describe the transported video |
| DP-M12 | IdlePattern | DP2 2.2.1.2, 2.12.4.3 | without a video stream the BS sequence (or SR) with NoVideoStream and Mvid 00h is sent every 8192 symbols (8188 symbols between sequences) |
| DP-M13 | SdpFraming | DP2 2.2.1.4, Table 2-3 | SS and SE delimit a secondary data packet within blanking only, no other framing symbol is inside it, and an SS is always closed by an SE |
| DP-S1 | EccHeader | DP2 2.2.6, 2.2.6.1 | the four header bytes of a secondary data packet are protected by four RS(15,13) parity nibbles pairs that are correct |
| DP-S2 | EccPayload | DP2 2.2.6, 2.2.6.1 | every 8 payload bytes of a secondary data packet are followed by 2 correct RS(15,13) parity bytes |
| DP-G1 | SyncSymbol | DP2 3.5.2.6, Tables 3-22 | a PHY sync symbol is 33CCCCCCh, 33F0F0F0h, 333C3C3Ch or XY111111h / XY444444h with XY one of 54h 5Eh AAh 22h ABh FFh 55h 89h |
| DP-G2 | SyncInterval | DP2 3.5.2.4, 3.5.2.13, 3.5.2.13.2 | the PHY sync symbol is the 45th symbol of every 48 during link training (the 129 / 4 symbol super symbol structure) and the first symbol of the PHY logical frame of 384 symbols afterwards, on all lanes at once |
| DP-G3 | LtScramblerReset | DP2 3.5.2.13, Table 3-26 | 128b/132b_TPS2 starts with LT_SCRAMBLER_RESET, every 16th sync symbol is LT_SCRAMBLER_RESET, the others are PHY_SYNC_ONLY and POST_LT_SCRAMBLER_RESET ends the pattern |
| DP-G4 | CdiField | DP2 3.5.2.3 | the control data indicator of a super symbol is 0011b (four data link symbols) or 1100b (otherwise) during link training |
| DP-G5 | ControlSymbolFormat | DP2 3.5.2.5, Table 3-21 | a control link symbol is byte 0 = type, byte 1 = byte 0 inverted, byte 2 = byte 0, byte 3 = byte 1, the type value defined (BS, EOC, SE, SS, SF, BE, VCPF, LLCP_MARKER, Active Video Fill) |
| DP-G6 | SymbolTypeVector | DP2 3.5.2.6, Table 3-22 | XY of a PHY sync symbol matches the control / data types of the next three symbols |
| DP-G7 | LtDataZero | DP2 3.5.2.13, 3.5.2.4 | the data link symbols of 128b/132b_TPS2 are 00000000h before scrambling, scrambled with the lane's LFSR (seeds 1DBFBCh + lane) |
| DP-G8 | CodingSelect | DP2 3.5.2.16 | MAIN_LINK_CHANNEL_CODING_SET is written (02h) before the link rate and lane count of a 128b/132b training, a 128b/132b training uses the rates 01h, 02h or 04h and the patterns 1h (128b/132b_TPS1) and 2h (128b/132b_TPS2) only |
| DP-G9 | NoSkew128 | DP2 3.5.2.15 | a 128b/132b DPTX inserts no inter-lane link symbol skew: the PHY sync symbols of all lanes are in the same symbol cycle |
| DP-G10 | Tps1Pattern | DP2 Table 3-26 | 128b/132b_TPS1 has a transition on every serial bit (1010 repeating, defined here: the 32-bit symbol 55555555h) |
| DP-G11 | LinkCycleTypes128 | DP2 3.5.2.7, 2.7.1 | the link symbols of the four link layer lanes of one link symbol cycle are all control link symbols (the same control symbol, defined here) or all data link symbols; after the conversion to fewer physical lanes the run of a type is a whole number of cycles |
| DP-F1 | FecParity | DP2 3.5.1.5.3, 3.5.1.5.4, Tables 3-13, 3-14, 3-15 | the five (eleven on one lane) parity codes and the four extra bits of CD_ADJ that follow the 250 (500) LL codes of an interleaved FEC block carry the four RS(254,250) parity symbols of the two interleaved encoders, split as Tables 3-14 / 3-15 define, and are data codes |
| DP-F2 | FecPm | DP2 3.5.1.5.4, Table 3-13, 3.5.1.5.1 | FEC_PM (K28.1) is sent after the parity of every 256th (128th on one lane) interleaved FEC block, i.e. as every 65537th 8b/10b code, and K28.1 appears nowhere else on a lane while FEC encoding is enabled |
| DP-F3 | FecCdAdj | DP2 3.5.1.5.4, Tables 3-16, 3-17 | the CD_ADJ code after the parity codes is one of the 16 codes of Table 3-16 for the case set by the running disparities after the last LL code and the last parity code, and it restores the disparity of the last LL code |
| DP-F4 | FecEnableSeq | DP2 3.5.1.5.5, Table 3-18, Figure 3-26 | FEC_DECODE_EN is the control link symbol sequence of Table 3-18 (7 symbols on 2 / 4 lanes, 13 on one lane) on all lanes, uninterrupted, replacing the six (twelve) FEC_PARITY_PH symbols and the FEC_PM in front of the first FEC block, which follows immediately |
| DP-F5 | FecDisableSeq | DP2 3.5.1.5.5, Table 3-18, Figure 3-27 | FEC_DECODE_DIS is the control link symbol sequence of Table 3-18 on all lanes, sent only in place of the parity and FEC_PM of the last block of a multiple of 256 (128) interleaved FEC blocks, and only while FEC is enabled |
| DP-F6 | FecEnableGuard | DP2 3.5.1.5.5 | FEC_DECODE_EN is not sent before 1000 LL codes were transmitted after training completion and not within 1000 LL codes of the last FEC_DECODE_DIS |
| DP-F7 | FecReady | DP2 3.5.1.5.5, Table 2-184 (00120h) | FEC_READY in FEC_CONFIGURATION (00120h bit 0) is set before link training starts when FEC encoding is later enabled: FEC_DECODE_EN is only sent when FEC_READY was 1 at the start of the last training |
| DP-F8 | FecDuringTraining | DP2 3.5.1.5, 3.5.1.5.5 | the DPTX does not enable FEC encoding until link training has completed (no FEC_DECODE_EN while a training pattern is selected) |
| DP-F9 | FecRunning | DP2 3.5.1.5.5, Table 2-185 (00280h) | an FEC-capable DPRX sets FEC_RUNNING_INDICATOR (00280h bit 2) within 5 ms of the FEC_DECODE_EN sequence and holds it until FEC_DECODE_DIS |
| DP-F10 | FecCapability | DP2 Table 2-183 (00090h), 3.5.3.3 | an FEC_CAPABLE DPRX (00090h bit 0) sets the five error counter capability bits (5:1) and FEC_ERROR_REPORTING_POLICY_SUPPORTED (bit 7) |
| DP-F11 | FecCountRead | DP2 3.5.3.3, Table 2-185 (00281h) | the two bytes of FEC_ERROR_COUNT (00281h, 00282h) are read with a single AUX burst starting at 00281h |
| DP-F12 | RsParity128 | DP2 3.5.2.11, Figure 3-42, Tables 3-24, 3-25 | the 32-bit RS parity symbol at the end of an RS block of the 128b/132b FEC is P3 P2 P1 P0 of the RS(198,194) encoder over its 194 bytes: twelve times (1-bit CDI XORed with the pattern 333h, four 32-bit symbols), the padded bits, bit 0 first (one lane: the even and odd bytes to two encoders, PE3 PO3 PE2 PO2 PE1 PO1 PE0 PO0) |
| DP-F13 | RsBlockLayout | DP2 3.5.2.11, 3.5.2.13.2, Table 3-27 | with the 128b/132b FEC a PHY logical frame is eight RS blocks of 12 x (CDI + super symbol), padded bits 0011b and a parity symbol (one lane: four interleaved blocks of 24 super symbols, 33h, two parity symbols), and the PHY sync symbol is Symbol[44] of the last block |
| DP-R1 | LttprRecognition | DP2 3.6.6.6.1 | an LTTPR-aware DPTX recognises the repeaters with a 5-byte native read of F0000h..F0004h before it writes PHY_REPEATER_MODE (F0003h) or uses a PHY_REPEATERx register |
| DP-R2 | LttprMode | DP2 3.6, 3.6.6.1, 3.6.6.3, Table 2-198 (F0003h) | PHY_REPEATER_MODE is written with 55h or AAh only, AAh only when PHY_REPEATER_CNT reads 80h, 40h, 20h, 10h, 08h, 04h, 02h or 01h, and a 128b/132b link uses AAh |
| DP-R3 | LttprTransparent | DP2 3.6.1.3 | the PHY_REPEATERx registers (F0010h and above) are used only while the LTTPRs are in Non-transparent mode: in Transparent mode their replies are invalid |
| DP-R4 | LttprHopOrder | DP2 3.6.6.1, 3.6.6.6.2 | the DPTX trains one link at a time starting at the repeater nearest to itself: the training of the next repeater starts only after the previous link achieved CR_DONE, SYMBOL_LOCKED, CHANNEL_EQ_DONE and INTERLANE_ALIGN_DONE on all lanes and its TRAINING_PATTERN_SET_PHY_REPEATERx was cleared |
| DP-R5 | LttprDprxWait | DP2 3.6.6.1, 3.6.6.3 | the DPRX's TRAINING_PATTERN_SET (00102h) is written with a pattern only after the repeater nearest to the DPRX (and every other one) achieved all its link status bits |
| DP-R6 | LttprPatterns | DP2 3.6.6.1 | an LTTPR link is trained with TPS1 for clock recovery and TPS4 for equalization (8b/10b; the SCRAMBLING_DISABLE bit is DP-L12) |
| DP-R7 | LttprCapsFirst | DP2 3.6.6.6.3 | the DPTX reads TRAINING_AUX_RD_INTERVAL_PHY_REPEATERx and TRANSMITTER_CAPABILITY_PHY_REPEATERx of a repeater before it starts to train the link into it |
| DP-R8 | LttprRdInterval | DP2 3.6.6.1, Table 2-198 (F0020h) | after the equalization pattern of an LTTPR link the DPTX reads that repeater's status no sooner than its TRAINING_AUX_RD_INTERVAL_PHY_REPEATERx (4 ms units, 400 us for 0) |
| DP-R9 | LttprCapValues | DP2 Table 2-198 (F0000h..F000Fh) | the LTTPR capability field reads: revision 14h or 20h, a link rate 06h / 0Ah / 14h / 1Eh, PHY_REPEATER_CNT 80h..01h or FFh, PHY_REPEATER_MODE 55h or AAh, 1, 2 or 4 lanes, and zero in F0008h..F000Fh |
| DP-R10 | LttprAck | DP2 3.6.5.3 | an AUX write to an LTTPR register in Non-transparent mode is answered with AUX_ACK |
| DP-R11 | LttprWakeRequest | DP2 Table 2-198 (F0005h), 3.6.10.3 | PHY_REPEATER_EXTENDED_WAKE_TIMEOUT reads a cumulative EXTENDED_WAKE_TIMEOUT_REQUEST (bits 6:0, 10 ms units) of at most five units per LTTPR of the chain, and zero without an LTTPR |
| DP-R12 | LttprHpdDelay | DP2 3.6.6.2 (HPD pass-through), 3.6 | an edge of HPD (IRQ_HPD, unplug, plug) received on the DFP of the LTTPR chain reaches the DPTX within 200 us per LTTPR (a chain of n repeaters: n x 200 us) |
| DP-W1 | PowerStateValue | DP2 Table 2-189 (00600h), 5.1.5, 5.2.5 | SET_POWER_STATE (00600h bits 2:0) is written with 001b (D0), 010b (D3) or 101b (D3 with the AUX block fully powered), and the reserved bits 4:3 are written as zero |
| DP-W2 | WakeRetry | DP2 5.1.5, 5.2.5, 5.2.5.1.1, 3.6.10.3 | a DPTX whose wake write (01h to 00600h) got no reply retries that transaction until the wake timeout (1 ms, plus the extended timeouts that were requested and granted) has expired: it does not turn to another transaction first |
| DP-W3 | WakeLatency | DP2 5.2.5, 5.2.5.1.1, 3.6.10.2, 3.6.10.3, Table 2-189 | a wake write that starts after the wake timeout has run out is answered: a DPRX answers within 1 ms of the first AUX transaction in the SLEEP state unless a longer timeout was requested (02211h, F0005h) and granted (00119h, F0005h bit 7), and with the AUX block fully powered (101b) and in every LTTPR the first transaction is answered |
| DP-W4 | WakeGrant | DP2 5.2.5.1.1, 3.6.10.3, Table 2-193 (02211h) | the extended wake timeout is granted (00119h bit 0, F0005h bit 7 written as 1) only after the DPTX read a non-zero request from 02211h / F0005h |
| DP-W5 | LinkAfterWake | DP2 5.1.5, 5.2.5 | after the wake write was acknowledged the main link is restarted with link training: no Idle Pattern or video symbols before a training completed |
| DP-Q1 | SdpHeader | DP2 Table 2-98, 2.2.5.1 .. 2.2.5.12 | the header of a secondary data packet has a defined packet type and the fixed header fields of that type (Audio_TimeStamp HB2 17h / HB3 48h, ACM and ISRC HB2 0Fh, VSC revision and valid byte count of Table 2-116, PPS HB0 00h HB2 7Fh HB3 00h, INFOFRAME SDP HB2 1Bh HB3 48h), reserved bits zero |
| DP-Q2 | AudioTimestampRatio | DP2 2.2.5.1 | Maud / Naud of an Audio_TimeStamp SDP equals 512 Fs / f_LS_Clk within 0.5 % |
| DP-Q3 | SdpSchedule | DP2 2.2.5.2, 2.2.5.8, 2.2.5.1 | with DSC enabled exactly one PPS SDP is sent per frame, before the BS sequence of the scan line prior to the active region; with an audio stream an Audio_TimeStamp SDP and an Audio INFOFRAME SDP of the same packet ID are sent once per frame in the vertical blanking |
| DP-Q4 | DscEnable | DP2 2.2.5.8, 3.5.1.5, Table 2-183 (00060h), 00160h | DSC_ENABLE (00160h bit 0) is set only for a DPRX that reports DSC support (00060h bit 0) and only with FEC_READY (00120h bit 0) set |
| DP-Q5 | DscCaps | DP2 Table 2-183 (00060h..0006Fh) | a DSC-capable DPRX reports DSC SUPPORT with reserved bits clear, DSC version major 1, a defined line buffer depth, RGB support (00069h bit 0) and 8 bpc support (0006Ah bit 1) |
| DP-P1 | PrVscPayload | DP2 2.17.5, Tables 2-233, 2-234, 000B1h .. 000B4h | the VSC SDP for Panel Replay (revision 06h / 07h) has its reserved bits clear and, with SU_COORDINATES_VALID, a non-zero rectangle inside the active frame whose X-coordinate and width are divisible by 16 and 4 (or SU_X_GRANULARITY) and whose Y-coordinate and height are divisible by SU_Y_GRANULARITY |
| DP-P2 | PrConfig | DP2 2.17.4, Figure 2-153, 2.17.9, Tables 2-183, 2-184 (001B0h) | Panel Replay is enabled (001B0h bit 0) only after 000B0h bit 0 was read as 1, after the configuration bits 6:3 were written with bit 0 clear, before link training, with the reserved bits 7 and 2:1 clear and Selective Update (bit 6) only for a sink that supports it |
| DP-P3 | PrEntry | DP2 2.17.2, 2.17.4, 2.17.6 | a VSC SDP that enters Panel Replay (PR_STATE 0 -> 1) follows the acknowledged enable write, the link training that follows it, and comes with FEC enabled on the link |
| DP-P4 | PrVscTiming | DP2 2.17.6 | the VSC SDP that enters or exits Panel Replay is completely transmitted in the vertical blanking period at least 50 us before the first active line of the frame (its BE) |
| DP-P5 | PrFullFrame | DP2 2.17.6, 2.17.8 | the VSC SDP that enters Panel Replay has SU_COORDINATES_VALID set and the X-coordinate, width, Y-coordinate and height of the full active frame |
| DP-P6 | PrSuTiming | DP2 2.17.8, 2.17.9 | a VSC SDP with SU_COORDINATES_VALID is completely transmitted at least 100 ns before the BE of the first line of the region it names |
| DP-P7 | PrCrc | DP2 2.17.6, 2.17.8, Table 2-234 (DB1 bit 2) | CRC_VALID is set only in Panel Replay (PR_STATE = 1) and after an active frame was transmitted since the entry |
| DP-P8 | PrSinkRegs | DP2 Tables 2-183, 2-192, 2.17.11 (000B0h .. 000B4h, 02020h, 02022h) | the Panel Replay capability registers read with their reserved bits clear (Selective Update implies Panel Replay, SU_Y_GRANULARITY 00h 01h 02h 04h 08h 10h), 02020h bits 7:3 read 0 and 02022h reads 000b or 111b |
| DP-V1 | LinkFrame128 | DP2 2.7.2, 2.7.3, Table 2-148 | a Link Layer frame is an LLCP (LLCP_MARKER and three data link symbols, reserved bits 15:2 of the first zero) followed by 1024 MTPs of 64 link symbol cycles |
| DP-V2 | UnallocatedZero128 | DP2 2.7.2, Table 2-147 | link symbol cycles of unallocated time slots carry zero data link symbols |
| DP-V3 | PixelPacking128 | DP2 2.7.1.1, Figure 2-107 | an active line is BE, the pixel data packed four bytes per lane per 32-bit link symbol (byte 0 first, pixel p on lane p mod 4, zero padded at the end) and a BS control link symbol right after the last pixel data link symbol; every line has BS |
| DP-V4 | VbidMapping128 | DP2 2.7.4.3, Figure 2-110 | the VB-ID is the least significant byte of a data link symbol (bit 7 and bits 31:8 zero), the same on all lanes, without Mvid / Maud |
| DP-V5 | SdpMapping128 | DP2 2.7.5, Figure 2-111 | an SDP is SS, a header symbol with HBx in byte 0 of lane x, data link symbols of four payload bytes per lane and zero symbols in the RS(15,13) parity positions, SE |
| DP-V6 | FreqAccuracy128 | DP2 2.7.4.2, 2.7.5.1 | VFREQ[47:0] of the MSA packet carries the pixel rate in Hz and AFREQ[47:0] of the Audio_TimeStamp SDP 512 times the audio sample rate, each within 1 % |
| DP-T1 | MtpStructure | DP2 2.6.3 | an MTP is 64 time slots of four symbols, slot 0 is the MTPH (SR, ACT or fill) and the other 63 carry VC payload or 00h fill |
| DP-T2 | SrInterval | DP2 3.1.6, 2.6.9.1 | the MTPH carries SR once every 1024 MTPs (65536 symbols) |
| DP-T3 | ActSequence | DP2 2.6.5, Table 2-143 | ACT is C0 C1 C1 C0 in four consecutive MTPH time slots |
| DP-T4 | ActKeepout | DP2 2.6.5 | ACT is not placed 36 to 5 MTPH slots before the SR, in the SR slot, nor 1 to 34 slots after it, and does not straddle them |
| DP-T5 | ActAfterUpdate | DP2 2.6.5 | the DPTX sends ACT only after the VC payload ID table was updated (002C0h bit 0 read as 1) and a new allocation applies only after ACT |
| DP-T6 | PayloadCompact | DP2 2.6.5, Figure 2-93 | VC payloads occupy contiguous time slots starting at slot 1 without gaps, at most 63 slots in total |
| DP-T7 | UnallocatedFill | DP2 2.6.3 | unallocated time slots carry data 00h before scrambling |
| DP-T8 | SidebandCrc4 | DP2 2.14.3.1.9 | the sideband message header CRC-4 (x^4 + x + 1) covers LCT through MSN and is correct |
| DP-T9 | SidebandCrc8 | DP2 2.14.3.2.2 | the sideband message body CRC-8 (x^8 + x^7 + x^6 + x^4 + x^2 + 1) covers the data bytes and is correct |
| DP-T10 | SidebandFraming | DP2 2.14.3.1, 2.14.3.1.4 | a sideband message has LCT <= 15, LCR <= LCT, a body length that is the data length plus one, at most 48 bytes in all, SMT on the first and EMT on the last message of a transaction |
| DP-T11 | PbnSlots | DP2 2.6.4.1, 2.6.4.2 | the time slot count of a VC payload is CEIL(PBN / PBN per slot) with one PBN = 54/64 MBps and one slot = link bandwidth / 64 |
| DP-T12 | EcfFraming | DP2 2.6.11.1 | four consecutive ECFs (the same eight data symbols in 32 MTPHs) are sent in the fixed location (starting 36 MTPHs before the SR) of every Link Frame once ECFs are in use, and elsewhere only immediately in front of an ACT sequence |
| DP-T13 | MstVideo | DP2 2.6.9, 2.2.1.3, 2.2.1.4 (the single-lane line layout is defined here) | a video stream in a VC payload is, per line, BE (C1), the pixels of an active line as R G B bytes, BS (C0) and the VB-ID byte, frame after frame without gaps |
| DP-T14 | BranchPayload | DP2 2.6.5, Figure 2-93, 2.14.9.1 | a branch device sends every VC payload of its upstream link on the downstream port the ALLOCATE_PAYLOAD message named, symbol for symbol, in time slots 1.. of that link without gaps, after its upstream ACT |
| DP-T15 | BranchRad | DP2 2.14.3.1.2, 2.14.5 | a branch device forwards a sideband message downstream on the port Relative_Address[0] names with Link_Count_Remaining decremented, the Relative_Address shifted by one nibble and the input port number appended |
