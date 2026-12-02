// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The USB4 Logical Layer rule catalogue. Groups: `E` line interface, `S` sideband channel, `I` lane initialization, `C` Gen 2 / Gen 3 coding, `T` Gen 2 / Gen 3
//! training, `G` Gen 4 training and coding, `L` low power, `B` bonding and asymmetric links, `R` recovery and error cases, `K` compliance, `X` re-timer.
//! `docs/ref/usb4-ll/rules.md` is generated from this enum by `tests/catalogue.rs` and gated against it. "USB4 n" is the USB4 Specification 2.0 (November 2025),
//! "RT n" the USB4 Re-Timer Specification 2.0; "defined here" marks a number or a choice the specifications leave open (README section 8).

use periph::rule_enum;

rule_enum! {
    /// A USB4 Logical Layer rule.
    pub enum Rule {
        // ---- E: line interface (defined here, README section 1) ---------------------------------------------------------------------------------
        UnknownBits => ("U4L-E1", "defined here (README 1); USB4 4.3", "no pin of an active lane (kind other than electrical idle) and no sideband level is x or z"),
        UnitKind => ("U4L-E2", "defined here (README 1)", "a lane unit has a kind the generation in force allows: Gen 2 / Gen 3 blocks, chunks and the START_RS_FEC marker, Gen 4 Sets, LFPS; never a Gen 4 Set at Gen 2 / Gen 3 or the reverse"),
        IllegalTrit => ("U4L-E3", "USB4 4.3.2.5; defined here (README 1)", "a Gen 4 Set carries only the trits 0t, 1t and 2t (the encoding 11b is not a trit)"),

        // ---- S: sideband channel ------------------------------------------------------------------------------------------------------------------
        SbFraming => ("U4L-S1", "USB4 4.1.1.1", "every sideband Symbol is a start bit (0b), eight payload bits and a stop bit (1b)"),
        SbBitTime => ("U4L-S2", "USB4 3.3 Table 3-32 (SBX_UI)", "the sideband unit interval is 970 ns .. 1030 ns: every pulse is an integer number of UIs of that size"),
        SbSymbolGap => ("U4L-S3", "USB4 4.1.1.2 (tSBInterSymbolGap), Table 4-73", "the gap between the stop bit of a Symbol and the start bit of the next Symbol of the same Transaction is at most 1 ms"),
        SbComplement => ("U4L-S4", "USB4 4.1.1.2.1, 4.1.1.2.2", "the Complement LSE / CELSE Symbol of an LT / ELT Transaction is the bitwise complement of the LSE / ELSE Symbol"),
        SbCrc => ("U4L-S5", "USB4 4.1.1.2.5, App. A.3", "the 16-bit CRC of an AT / RT Transaction covers the STX and Data Symbols (poly 8005h, init FFFFh, reflected) and the Transaction has data"),
        SbStuffing => ("U4L-S6", "USB4 4.1.1.2.5, 4.1.1.2.6.4", "a Data or CRC Symbol equal to DLE (FEh) is preceded by an extra FEh; a Transaction ends with DLE ETX (40h); no Transaction exceeds 66 Data Symbols (5 Symbols for a Broadcast RT)"),
        SbStx => ("U4L-S7", "USB4 Tables 4-7, 4-9, 4-13", "the STX Symbol fields: AT ReturnBounce 0, Recipient 1, Bounce 0, Responder 0; Broadcast RT Broadcast 1, Index 0, CmdNotResp 1; Addressed RT Broadcast 0"),
        SbLtFields => ("U4L-S8", "USB4 Tables 4-3, 4-5, 4.1.1.2.1", "LT: ELT bit 0, LSESymbol one of the defined values, LSELane 0 for LT_LRoff and 1 for LT_SwitchRx2Tx / LT_SwitchAck; ELT: only OpDone and Recovery"),
        SbBroadcastParams => ("U4L-S9", "USB4 Tables 4-10, 4-11", "Broadcast RT parameters: reserved bits 0, TBT3-CompatibleSpeed 0, USB4 1, SelectedGen one of Gen 2 / Gen 3 / Gen 4, SSCAlwaysOn 0 for Gen 4"),
        SbCmdResponseTime => ("U4L-S10", "USB4 4.1.1.2.6.1, 4.1.1.2.6.2, Table 4-73 (tCmdResponse)", "an AT / Addressed RT Command is answered within tCmdResponse (50 ms)"),
        SbResponseFields => ("U4L-S11", "USB4 Tables 4-15, 4-16, 4-17", "an AT / RT Response echoes REG and WnR of its Command, a read returns LEN bytes with LEN no larger than requested or the register size, a write response carries one result code (00h / 01h) and LEN = register size or 0"),
        SbCmdExclusive => ("U4L-S12", "USB4 4.1.1.2.6, Table 4-73 (tATTimeout)", "no new AT Command is sent while a Response is awaited; an unanswered Command is repeated no earlier than tATTimeout (100 ms) unless two Commands arrived from its target"),
        SbCmdLength => ("U4L-S13", "USB4 Table 4-15", "a Command reads / writes at most 64 bytes and a write carries exactly LEN Data Symbols"),

        // ---- I: lane initialization --------------------------------------------------------------------------------------------------------------
        InitUfpEarlyHigh => ("U4L-I1", "USB4 4.1.2.2, Table 4-73 (tConnectRx)", "a Device Router drives SBTX high only after SBRX has been high for tConnectRx (25 us)"),
        InitReadLinkConfig => ("U4L-I2", "USB4 4.1.2.3", "a Router reads the Link Configuration register (register 12) of its Link Partner in Phase 3 before it sends the Broadcast RT of Phase 4"),
        InitBroadcastInterval => ("U4L-I3", "USB4 4.1.2.4 step 2, Table 4-73 (tLaneParams)", "Broadcast RT Transactions are sent every tLaneParams (1 ms .. 5 ms in Lane Initialization)"),
        InitPhase4Gate => ("U4L-I4", "USB4 4.1.2.4 step 2, Table 4-73 (tLTPhase4)", "a transmitter starts only after at least tLTPhase4 (25 ms) of Broadcast RT Transactions, at least two sent and one received"),
        InitDecision => ("U4L-I5", "USB4 4.1.2.3 Table 4-30, 4.1.2.4 Tables 4-10, 4-11", "the Broadcast RT parameters (SelectedGen, RS-FEC, Lane Enabled, Enable3Tx / Enable3Rx) are the decision of Table 4-30 for the two Link Configuration registers"),
        InitLtResume => ("U4L-I6", "USB4 4.1.2.4 step 3b", "at Gen 2 / Gen 3 an LT_Resume Transaction with the lane number is sent for every lane that transmits, and for no other lane"),
        InitLfpsHandshake => ("U4L-I7", "USB4 4.1.2.4 step 4, Table 4-73 (tStopLFPS1)", "at Gen 4 Lane 0 sends LFPS and stops within tStopLFPS1 after it received LFPS and sent at least 16 LFPS cycles after that detection; no other lane transmits before the TS1 phase"),
        InitPreData => ("U4L-I8", "USB4 3.4.1 Table 3-33 (tPreData), 4.1.2.4 step 4d", "after the last LFPS cycle the transmitter is in electrical idle for tPreData (80 ns .. 120 ns) before the first Gen 4 TS1"),
        LfpsShape => ("U4L-I9", "USB4 3.4.1 Table 3-33", "an LFPS cycle has tPeriod 20 ns .. 80 ns and a duty cycle of 45 % .. 55 %"),

        // ---- C: Gen 2 / Gen 3 coding -------------------------------------------------------------------------------------------------------------
        SyncHeader => ("U4L-C1", "USB4 4.3.1.2, 4.4.2 (ALE)", "a Gen 2 Symbol starts with sync bits 01b (data) or 10b (Ordered Set), a Gen 3 Symbol with 0101b or 1010b"),
        SlosContent => ("U4L-C2", "USB4 4.2.1.3.4.1 Tables 4-35 .. 4-38", "SLOS1 / SLOS2 carry the PRBS11 bit pattern of their tables, are never scrambled and are sent in their entirety (32 Symbols at Gen 2, 16 at Gen 3)"),
        TsFields => ("U4L-C3", "USB4 4.2.1.3.4.2 Table 4-39", "TS1 / TS2: TSID 10 0110b / 01 1001b, SCR 00 1111 0010b, Lane Bonding Target and Target 2 equal and 000b / 001b, Lane Number equal to the lane, reserved bits 31:29 zero"),
        OsContent => ("U4L-C4", "USB4 4.3.1.3 Tables 4-47 .. 4-56, 4-68, 4-69", "every other Ordered Set has the contents of its table (SCR 0F2h / 30Dh as defined) and no other Ordered Set value is sent (OSE)"),
        FecBlock23 => ("U4L-C6", "USB4 4.3.1.6", "an RS-FEC block is a code word of RS(198,194): 12 Symbol payloads, 12 sync bits XORed with 333h and four redundancy bytes; the transmitter does not send blocks the decoder has to correct"),
        FecStart23 => ("U4L-C7", "USB4 4.3.1.6.1 Table 4-58", "RS-FEC encoding starts after the START_RS_FEC bit sequence 0F0F0F0Fh, directly after the last SLOS2 and before the first TS1; RS-FEC is on at Gen 4 always and at Gen 2 / Gen 3 only when Phase 3 enabled it"),
        Skip23 => ("U4L-C9", "USB4 4.4.3 Table 4-68", "no SKIP Ordered Set is sent in Training.LOCK1 or Training.LOCK2"),
        DeskewSend => ("U4L-C10", "USB4 4.4.4 Table 4-69, 4.4.1.1", "on a Symmetric Link the first thing after the last TS2 is the de-skew Ordered Set (once at Gen 2, twice at Gen 3) on both lanes in the same place, followed by Transport Layer bytes"),
        StartOfData23 => ("U4L-C11", "USB4 4.4.1.1", "the first bytes after the last TS2 of a Gen 2 / Gen 3 link are an Idle Packet (this model's Transport Layer sends Idle Packets only, defined here), a Transport Layer header or an Ordered Set other than SLOS, TS1, TS2"),

        // ---- T: Gen 2 / Gen 3 training -----------------------------------------------------------------------------------------------------------
        TrainLock1 => ("U4L-T1", "USB4 4.2.1.3.2.1 Table 4-32 transitions 1, 4, 5", "a lane sends at least two complete SLOS1 before it leaves Training.LOCK1 for LOCK2"),
        TrainLock2 => ("U4L-T2", "USB4 Table 4-32 transition 2", "a lane sends at least two complete SLOS2 before it sends its first TS1"),
        TrainTs1Count => ("U4L-T3", "USB4 Table 4-32 transition 3", "a lane sends at least 32 TS1 (Gen 2) / 16 TS1 (Gen 3) before its first TS2"),
        TrainTs2Count => ("U4L-T4", "USB4 Table 4-32 transition 6", "a lane sends at least 16 TS2 (Gen 2) / 8 TS2 (Gen 3) before it leaves Training.TS2 for CL0"),
        TrainOrder => ("U4L-T5", "USB4 Figure 4-11, Table 4-32", "the Training sub-states follow LOCK1, LOCK2, TS1, TS2, CL0: a lane that starts Training sends SLOS1 first; TS1 follows SLOS2; TS2 follows TS1"),

        // ---- G: Gen 4 --------------------------------------------------------------------------------------------------------------------------
        Ts4Cursor => ("U4L-G1", "USB4 Tables 4-41 .. 4-44 (Cursor)", "the Gen 4 Training Sequence header starts with Cursor 7E0h in PAM2"),
        Ts4Indication => ("U4L-G2", "USB4 Tables 4-41 .. 4-44", "the Indication of a Gen 4 TS is a defined value (TS1 1h / 2h, TS2 3h / 4h, TS3 5h / 6h, TS4 F0h) and the field after it is its bitwise complement"),
        Ts4Counter => ("U4L-G3", "USB4 Tables 4-41 .. 4-44 (Counter)", "the Counter of TS1 .. TS3 is 0Fh; the Counter of TS4 is followed by its bitwise complement"),
        Ts4Pam2 => ("U4L-G4", "USB4 4.2.1.3.5", "the header of a Gen 4 TS uses PAM2 only (0t and 2t)"),
        Ts4Body => ("U4L-G5", "USB4 4.2.1.3.5 Table 4-40, Table 4-66, Figure 4-15", "the TS body is PRBS11 (TS1, PAM2) / PRTS7 (TS2 .. TS4, PAM3) of the transmitter's seed, advancing 448 positions per Training Sequence and loaded at TS1 / TS2 entry"),
        Ts4Order => ("U4L-G6", "USB4 4.2.1.3.2.2 Figure 4-12, Table 4-34", "Gen 4 Training goes TS1, TS2, TS3, TS4, CL0, with Indications 1h / 2h, 3h / 4h, 5h / 6h and only increasing"),
        Ts4Count => ("U4L-G7", "USB4 Table 4-34 transitions 1 .. 3", "a transmitter sends at least 16 TS1 with Indication 2h, 16 TS2 with Indication 4h and 16 TS3 with Indication 6h before it leaves each sub-state"),
        Ts4Seq => ("U4L-G8", "USB4 Table 4-44, 4.2.1.3.2.2 Table 4-33", "the TS4 Counter is 0h until tSSCActivated after SSC activation, then 1h, 2h, ... Fh one per TS4 on every enabled lane at once; CL0 starts after TS4 with Counter Fh"),
        SscTiming => ("U4L-G9", "USB4 Table 4-33, Table 4-73 (tActivateSSC, tSSCActivated)", "SSC is activated within tActivateSSC of the first trit of the first TS4 and the Counter stays 0h for tSSCActivated (2 us .. 5 us) after activation"),
        DeskewBlock4 => ("U4L-G10", "USB4 4.4.1.2, 4.4.4 Table 4-70", "the first RS-FEC block after TS4(Fh) is the De-skew Block: DESKEW.0 .. DESKEW.17 per transmitter then DESKEW.17"),
        FecBlock4 => ("U4L-G11", "USB4 4.3.2.3, 4.3.2.4", "a Gen 4 RS-FEC block is a code word of RS(504,480) over GF(2^11), distributed Set by Set over the active transmitters; the transmitter does not send blocks the decoder has to correct"),
        ControlSym4 => ("U4L-G12", "USB4 4.3.2.5 step 4, 4.3.2.6, App. F", "a control Symbol is one of the Symbols of Table F-1 (trits 6:4 = 111t); every Ordered Set of a block is four identical control Symbols"),
        Scrambling4 => ("U4L-G13", "USB4 4.3.2.7, 4.3.2.8 Table 4-66", "Gen 4 CL0 traffic is scrambled (PRTS19 and PRBS11 of the transmitter's seed) and pre-coded from the first trit after TS4(Fh)"),

        // ---- L: low power ------------------------------------------------------------------------------------------------------------------------
        ClReqBackToBack => ("U4L-L1", "USB4 4.2.1.6.1.2", "a requesting Adapter sends CL1_REQ / CL2_REQ back to back until a response Ordered Set arrives; CL2_REQ only when no CL2 objection, CL1_REQ otherwise"),
        ClAckCount => ("U4L-L2", "USB4 4.2.1.6.1.2", "a responding Adapter sends CL2_ACK / CL1_ACK 375 times, CL0s_ACK and CL_NACK 16 times, back to back"),
        ClOffCount => ("U4L-L3", "USB4 4.2.1.6.1.2", "after a CLx_ACK the requester sends 375 CL_OFF back to back and then shuts its transmitter down"),
        ClRequestTime => ("U4L-L4", "USB4 4.2.1.6.1.2, Table 4-73 (tCLxRequest)", "the first CLx_ACK / CL_NACK is sent within tCLxRequest (14 us Host Router, 2 us Device Router) of the request"),
        ClResponseTime => ("U4L-L5", "USB4 4.2.1.6.1.2, Table 4-73 (tCLxResponse)", "the first CL_OFF is sent within tCLxResponse (800 ns) of the ACK"),
        ClTxOff => ("U4L-L6", "USB4 4.2.1.6.1.2, Table 4-73 (tTxOff)", "the transmitter is in electrical idle within tTxOff (100 ns Gen 2 / Gen 3, 150 ns Gen 4) after the last CL_OFF / ACK"),
        ClRetry => ("U4L-L7", "USB4 4.2.1.6.1.2, Table 4-73 (tCLxRetry)", "after a CL_NACK no new request for tCLxRetry (1.5 us)"),
        ClLfpsExit => ("U4L-L9", "USB4 4.2.1.6.5, Table 4-73 (tLFPSDuration, tPreData)", "a Gen 2 / Gen 3 exit LFPS burst has at least 16 cycles from the initiator and at least 5 cycles (at most tLFPSDuration) as a response"),

        // ---- R: Gen 4 Link Recovery -------------------------------------------------------------------------------------------------------------
        RecoveryTiming => ("U4L-R1", "USB4 4.4.7, Table 4-73 (tRecoveryResponse, tRecoveryTxOff)", "after the first ELT_Recovery the other Port sends its ELT_Recovery within tRecoveryResponse (200 us, measured to the first bit) and each Port turns its transmitters off within tRecoveryTxOff (150 us) of the last bit of the partner's ELT_Recovery"),
        RecoveryAbort => ("U4L-R2", "USB4 4.4.7, Table 4-73 (tRecoveryAbort)", "a Port whose Link is not in CL0 tRecoveryAbort (10 ms) after it sent ELT_Recovery drives SBTX low (Disconnect)"),
        RecoveryGen => ("U4L-R3", "USB4 4.4.7", "ELT_Recovery is sent only on a Gen 4 Link in CL0 (Gen 4 Link Recovery is not applicable to Gen 2 / Gen 3 Links)"),

        // ---- H: Gen 4 low power -----------------------------------------------------------------------------------------------------------------
        Cl4OffCount => ("U4L-H1", "USB4 4.2.1.6.2.2, 4.3.2.6.1", "a Gen 4 CLx entry sends 126 CL_OFF Ordered Sets with Index 0t and a CLx State of 1t or 2t, the same on every active transmitter, before the transmitter goes off"),
        Cl4TxOff => ("U4L-H2", "USB4 4.2.1.6.2.2, Table 4-73 (tTxOff)", "every Gen 4 transmitter is in electrical idle within tTxOff (150 ns) after its last CL_OFF Ordered Set"),

        // ---- X: Re-timer sideband ----------------------------------------------------------------------------------------------------------------
        RetimerIndex => ("U4L-X1", "Re-Timer Specification 2.0, 4.1.1.4.1", "a Re-timer forwards a Broadcast RT Transaction to its other USB4 Port with the Index field incremented by one and the parameters unchanged, and stores the incremented Index for the receiving Port"),
        RetimerAddressed => ("U4L-X2", "Re-Timer Specification 2.0, 4.1.1.4.2", "an Addressed RT Command with Index 0 or the Index of the receiving Port is answered and not forwarded; any other Index is forwarded unchanged without a response; a Response with Index 0 is consumed, any other is forwarded"),

        // ---- K: compliance -----------------------------------------------------------------------------------------------------------------------
        CompPattern => ("U4L-K1", "USB4 8.3.2.2.1 Table 8-66", "after SET_TX_COMPLIANCE the transmitter sends the pattern the Pattern field names (PRBS31 / 15 / 9 / 7, SQ2 / 4 / 32 / 128, PRBS11, PRTS7, PRTS19, STAIRS112, SQ224): every value obeys the recurrence / period of the pattern"),
    }
}
