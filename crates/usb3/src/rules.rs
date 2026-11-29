// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The USB 3.x rule catalogue. `C`: coding, scrambling, SKP (USB 3.2 ch. 6.3, 6.4.3). `T`: training sequences (6.4.1, 7.5.4). `F`: packet / link command framing (7.2.1, 7.2.2,
//! 7.3.4). `K`: packet integrity and fields (7.2.1, 8.3, 8.6). `L`: link layer flow control, retry, keep-alive (7.2.4.1, 7.5.6). `P`: low-power states and LFPS (6.9, 7.2.4.2, 7.5.7-7.5.9).
//! `X`: protocol layer (ch. 8). `G`: Gen 2 block stream (6.3.2, 6.4.1.2, 6.4.3.3). `docs/ref/usb3/rules.md` is generated from this enum by `tests/catalogue.rs`
//! and gated against it. "USB3 n" below is the USB 3.2 Specification Revision 1.1 (June 2022), cited by section / table; "defined here" marks a number or a choice the
//! specification leaves open (README section 8).

use periph::rule_enum;

rule_enum! {
    /// A USB 3.x protocol rule.
    pub enum Rule {
        // ---- C: coding ------------------------------------------------------------------------------------------------
        DecodeError => ("U3-C1", "USB3 6.3.1.2, 6.3.1.4, 7.3.11", "every Gen 1 code group on the line is a valid 8b/10b code group of the running disparity (no decode error, no disparity error)"),
        IdleScramble => ("U3-C2", "USB3 6.3.1.3, 7.2.3, App. B.1", "every data symbol outside a packet, link command or training set is logical idle: 00h scrambled with the Gen 1 LFSR (seed FFFFh, reset by COM, no advance on SKP)"),
        SkpInPacket => ("U3-C3", "USB3 6.4.3.1, 7.2.2.3, Table 6-12", "a SKP ordered set (Gen 1: two SKP symbols; Gen 2: a control block, rule U3-G4) is never inserted inside a header packet, a link command or a data packet payload"),
        SkpInterval => ("U3-C4", "USB3 6.4.3.1; defined here (limit)", "outside training sets SKP ordered sets follow each other at most 2 x 354 symbols apart plus one maximum data packet (1808 symbols, defined here: the specification states only the transmitter algorithm Y/354; Gen 2: 2 x 40 blocks plus one maximum data packet, 2352 symbols, defined here, algorithm Y/40 in blocks)"),
        TseqSkp => ("U3-C5", "USB3 6.4.1.1.1", "no SKP ordered set is transmitted during the TSEQ ordered sets of Polling.RxEQ"),
        // ---- T: training ----------------------------------------------------------------------------------------------
        TsFormat => ("U3-T1", "USB3 Tables 6-4, 6-5, 6-6", "a Gen 1 TS1 / TS2 ordered set is COM x4, D0.0, a link function symbol (bits 1, 6, 7 zero; bits 0 and 2 not both set) and ten D10.2 (TS1) or D5.2 (TS2) symbols"),
        TseqFormat => ("U3-T2", "USB3 Table 6-3", "a TSEQ ordered set is COM, the fifteen symbols FFh 17h C0h 14h B2h E7h 02h 82h 72h 6Eh 28h A6h BEh 6Dh BFh and sixteen D10.2"),
        HotResetEntry => ("U3-T4", "USB3 7.5.12.3.1", "on Hot Reset each port sends at least 16 TS2 ordered sets with the Reset bit asserted before it sends one with the bit de-asserted"),
        TseqCount => ("U3-T3", "USB3 6.4.1.1.3, 7.5.4.7.2", "Polling.RxEQ sends exactly 65,536 consecutive TSEQ ordered sets before the first TS1"),
        PollTimeout => ("U3-T5", "USB3 7.5.4.3.2, Table 7-12 (tPollingLFPSTimeout)", "Polling.LFPS ends within the 360 ms timer of Table 7-12 (0 to +50 %, 540 ms at the latest): LFPS bursts of one port do not go on without a break of at least 64 us (defined here: a new attempt starts after Rx.Detect) beyond 1.5 x tPollingLFPSTimeout"),
        ActiveTimeout => ("U3-T6", "USB3 7.5.4.7, 7.5.10.3, Table 7-12 (tPollingActiveTimeout)", "a port sends TS1 ordered sets (Polling.Active, Recovery.Active) for no longer than 1.5 x 12 ms without going on to TS2 (the 12 ms timer's tolerance is 0..+50 %); scaled runs lower the timer"),
        // ---- Q: Compliance Mode (Gen 1 patterns CP0..CP8) ---------------------------------------------------------------
        CompPattern => ("U3-Q1", "USB3 6.4.4, Table 6-14, PIPE 7.1.12 (TxOnesZeros)", "in Compliance Mode a port sends the symbols of the current Gen 1 compliance pattern only: scrambled D0.0 from the LFSR start (CP0, no SKP), D10.2 (CP1), D24.3 (CP2), K28.5 (CP3), K28.7 (CP5, CP6), runs of 50..250 ones and 50..250 zeros (CP7, CP8), and nothing else (no SKP)"),
        CompSequence => ("U3-Q2", "USB3 6.4.4, 7.5.5.1", "the compliance pattern (CP4 is the LFPS one) advances to the next one (CP0 .. CP8, then CP0) upon each Ping.LFPS received and only then"),
        CompEntry => ("U3-Q3", "USB3 7.5.4.3.2, 7.5.5, Table 7-12", "an upstream port whose first Polling.LFPS handshake fails enters Compliance Mode only when the 360 ms timer (tPollingLFPSTimeout) expired, and starts with CP0"),
        // ---- F: framing -----------------------------------------------------------------------------------------------
        FramingSet => ("U3-F1", "USB3 7.2.1.1.1, 7.2.1.2.1, 7.2.2.1, Tables 7-9, 7-10", "a framing ordered set is exactly three equal framing symbols (SHP, SDP, END, EDB or SLC) followed by EPF as transmitted"),
        HeaderLength => ("U3-F2", "USB3 7.2.1.1, Figure 7-3", "a header packet is HPSTART followed by exactly 16 data symbols (12 header bytes, CRC-16, link control word) and a link command by 4 data symbols (no K symbol inside)"),
        DppFollowsDph => ("U3-F3", "USB3 7.2.1.2.3, Figure 7-11", "a data packet payload follows its data packet header immediately (no symbol between them) and ends with END or EDB framing; a payload without a header is not allowed"),
        LcWords => ("U3-F4", "USB3 7.2.2.1, 7.3.5", "the two link command words of a transmitted link command are identical (a SuperSpeedPlus receiver accepts one good word, a SuperSpeed receiver needs both)"),
        // ---- K: integrity ---------------------------------------------------------------------------------------------
        Crc16 => ("U3-K1", "USB3 7.2.1.1.2, Table 7-1", "the CRC-16 of a header packet (polynomial 100Bh, init FFFFh, complemented, reflected into the field) is correct"),
        Crc5Lcw => ("U3-K2", "USB3 7.2.1.1.3", "the CRC-5 of the link control word of a header packet (polynomial 00101b, init 11111b, complemented) is correct"),
        Crc5Lc => ("U3-K3", "USB3 7.2.2.2", "the CRC-5 of both words of a link command is correct"),
        Crc32 => ("U3-K4", "USB3 7.2.1.2.2, Table 7-2", "the CRC-32 of a data packet payload (polynomial 04C11DB7h, init FFFFFFFFh, complemented, reflected) is correct, except in a payload ended by EDB"),
        Reserved => ("U3-K5", "USB3 8.3.1.1, 8.3.1.2, Table 7-4, Table 8-12", "type and sub-type are defined values, reserved fields of a header packet, link control word and link command are zero (including the transfer type field of a SuperSpeed header packet), link command encodings are defined"),
        DataLength => ("U3-K6", "USB3 8.6, Table 8-25, 7.2.1.2.2", "the Data Length field of a data packet header equals the number of payload bytes and is at most 1024"),
        // ---- L: link layer --------------------------------------------------------------------------------------------
        HeaderSeq => ("U3-L1", "USB3 7.2.4.1.2, 7.2.4.1.3", "header packets are sent with header sequence numbers 0..7 (SuperSpeedPlus 0..15) in order; a re-sent packet keeps its number"),
        AckSeq => ("U3-L2", "USB3 7.2.4.1.2, 7.2.4.1.5", "LGOOD_n acknowledges header packets in order (n = number of the oldest unacknowledged packet) and is sent only for a packet received"),
        CreditIndex => ("U3-L3", "USB3 7.2.4.1.2, 7.2.4.1.7", "LCRD_x letters (SuperSpeedPlus: LCRD1_x and LCRD2_x independently) are sent in the order A, B, C, D, A, ... starting at A on each entry to U0"),
        CreditOverrun => ("U3-L4", "USB3 7.2.4.1.1, 7.2.4.1.3", "a header packet is sent for the first time after entering U0 only while a remote Rx header buffer credit of its class (SuperSpeedPlus: Type 1 / Type 2) is available (credits are the LCRD received since entering U0)"),
        CreditOverflow => ("U3-L5", "USB3 7.2.4.1.1, 7.2.4.1.7", "a port returns at most four header buffer credits (per class): LCRD received minus header packets sent never exceeds 4"),
        Advertisement => ("U3-L6", "USB3 7.2.4.1.1, 7.3.7, 7.3.8", "after entering U0 a port first sends LGOOD (Header Sequence Number Advertisement) and the LCRD advertisement, and sends no header packet or LGO_Ux before it has sent them and received the partner's advertisement"),
        Retry => ("U3-L7", "USB3 7.2.4.1.3, 7.2.4.1.12", "LBAD is followed by one LRTY before any header packet is re-sent, LRTY is sent only after LBAD, and a re-sent header packet has the delayed (DL) bit set"),
        AckLatency => ("U3-L8", "USB3 7.5.6.1 (tDHPResponse), Table 7-7", "a header packet is answered by LGOOD or LBAD within 2540 ns (Gen 2x1: 1610 ns) of its first symbol, counted on the line"),
        LinkAlive => ("U3-L9", "USB3 7.5.6.1 (tU0LTimeout), Table 7-5", "in U0 a downstream port sends LDN and an upstream port LUP (not the other) at least every 10 us (+50 % = 15 us, defined here) when nothing else is sent"),
        // ---- P: power management and LFPS -----------------------------------------------------------------------------
        PmHandshake => ("U3-P1", "USB3 7.2.4.2.3, 7.2.4.2.4, Table 7-8", "LGO_Ux is answered by one LAU or LXU within PM_LC_TIMER (4 us), LAU is answered by one LPMA, nothing is sent by the requester after LGO_Ux (no packets) and by either port after LAU / LPMA"),
        PmPrecondition => ("U3-P2", "USB3 7.2.4.2.2", "LGO_U1/U2/U3 is sent only when every header packet is acknowledged, every credit is returned, nothing is pending and both advertisements are done"),
        LfpsPolling => ("U3-P3", "USB3 Table 6-30 (Polling.LFPS)", "Polling.LFPS bursts last 0.6..1.4 us and repeat every 6..14 us"),
        LfpsExit => ("U3-P4", "USB3 Table 6-30 (U1 exit, U2 exit, U3 wakeup), 6.9.2", "an LFPS exit burst lasts at least 900 ns in U1 and at least 80 us in U2 and U3 (and at most 2 ms / 2 ms / 10 ms)"),
        LfpsPing => ("U3-P5", "USB3 Table 6-30 (Ping.LFPS), 7.5.7.1", "a Ping.LFPS burst lasts 40..200 ns and repeats every 160..240 ms"),
        ExitResponse => ("U3-P6", "USB3 6.9.2, Table 6-31 (tNoLFPSResponseTimeout)", "the partner answers an LFPS exit burst with its own LFPS within 2 ms (U1, U2) or 10 ms (U3)"),
        U3Entry => ("U3-P8", "USB3 7.2.4.2.4", "only a downstream port sends LGO_U3, and an upstream port answers it with LAU, never LXU"),
        U1MinResidency => ("U3-P9", "USB3 7.2.4.2.1, 7.2.4.2.7 (U1_MIN_RESIDENCY_TIMER)", "a U1 exit LFPS burst starts no earlier than 3 us after the LPMA that entered U1"),
        WarmResetLfps => ("U3-P10", "USB3 6.9.3, Table 6-30 (tReset), 7.4.2", "a Warm Reset is an LFPS burst of 80..120 ms from the downstream port (bursts longer than the longest exit burst, 10 ms, are read as a Warm Reset)"),
        WarmResetDetect => ("U3-P11", "USB3 6.9.3 (tResetDelay), 7.4.2", "an upstream port declares the detection of a Warm Reset 18..50 ms after its start by asserting LFPS itself, and keeps asserting it until the downstream LFPS ends (de-assertion within 2 us of it, defined here)"),
        UxEnable => ("U3-P12", "USB3 9.4.9 (U1/U2_ENABLE), 7.2.4.2", "a device (upstream port) sends LGO_U1 / LGO_U2 on its own only after the host set the U1_ENABLE / U2_ENABLE feature (SET_FEATURE, device recipient, selector 48 / 49) since the last reset; answering a host-initiated entry (LAU / LXU) needs no enable"),
        UxSilence => ("U3-P7", "USB3 7.5.7..7.5.9, 6.9", "in U1, U2 and U3 the line carries only LFPS: no symbol is sent after LPMA until an LFPS exit handshake has started"),
        // ---- X: protocol layer ----------------------------------------------------------------------------------------
        LmpFormat => ("U3-X1", "USB3 8.4.1, 8.4.5, Table 8-7", "a Port Capability LMP reports (Gen 1x1) speed bit 0 only and four header packet buffers, (otherwise) zero speed and zero buffers (reserved), and at least one direction bit"),
        PortConfigTime => ("U3-X2", "USB3 8.4.5, Table 8-36 (tPortConfiguration)", "each port sends its Port Capability LMP within 20 ms of entering U0 from Polling"),
        DataSeq => ("U3-X3", "USB3 8.12.1.2, 8.12.1.3, 8.12.2, Table 8-25", "data packet sequence numbers (5 bits) per endpoint and direction increment by one modulo 32 (start at 0 after SETUP for control endpoints), a retry restarts at the number in the ACK TP that requested it"),
        TpDirection => ("U3-X4", "USB3 8.5, 8.5.2..8.5.8, 8.6", "NRDY, ERDY, STALL, PING_RESPONSE and DEV_NOTIFICATION are sent by devices only; STATUS, PING and the Setup bit of a data packet by the host only; control endpoint packets carry direction 0"),
        SetupPacket => ("U3-X5", "USB3 8.11.4, 8.12.2", "a SETUP data packet is addressed to a control endpoint with sequence number 0 and data length 8"),
        ResponseTime => ("U3-X6", "USB3 Table 8-36 (tDPResponse, tACKResponse, tNRDYorSTALLResponse 400 ns; tHostACKResponse 3 us)", "a device answers an ACK TP, a data packet or a STATUS TP within 400 ns of its last symbol (the host answers a data packet within 3 us)"),
        FunctionWake => ("U3-X8", "USB3 8.5.6, 8.5.6.1, 9.2.5.4, Table 9-7", "a device notification has type 1..5; FUNCTION_WAKE carries only the interface number and is sent only after the host enabled function remote wake (SET_FEATURE FUNCTION_SUSPEND with wIndex bit 9)"),
        StaleAddress => ("U3-X9", "USB3 7.4.2, 8.5, 9.4.6", "after a Hot Reset a device sends packets addressed only to address 0, or to the address assigned by a SET_ADDRESS since the reset"),
        RetryAfterNrdy => ("U3-X10", "USB3 8.12.1.2, 8.12.1.4.2.6 and ECN NRDY ERDY Behavior", "after an NRDY of an IN endpoint the host's next ACK TP to it does not have the Retry bit set (the retry attempt is discarded; the endpoint is in flow control until its ERDY or a data packet)"),
        ItpInterval => ("U3-X7", "USB3 8.7, Table 8-36 (tTimestampWindow, tIsochronousTimestampStart)", "the host sends an isochronous timestamp packet every 125 us bus interval (+-8 us) once the link is in U0, the first within 250 us"),
        // ---- I: isochronous endpoints and PING; S: bulk streams -------------------------------------------------------
        PingResponse => ("U3-I1", "USB3 8.5.7, 8.5.8, Tables 8-23, 8-24", "a PING TP of the host is answered by a PING_RESPONSE TP of the device (and a PING_RESPONSE only follows a PING) that copies the Direction and Endpoint Number of the PING"),
        PingBeforeIso => ("U3-I2", "USB3 8.12.6.1.1 (last paragraph), 8.5.7, 4.4.8", "before the ACK TP that asks an isochronous IN endpoint for the data of a service interval the host sends a PING and has received its PING_RESPONSE"),
        IsoSeq => ("U3-I3", "USB3 8.12.6.1", "the first data packet of an isochronous service interval has sequence number 0 and every further data packet of the interval the next number (isochronous packets have no retry)"),
        IsoLpf => ("U3-I4", "USB3 8.12.6.1, 8.12.6.5, Table 8-33", "an isochronous data packet is at most MaxPacketSize bytes; every packet of a service interval except the last has LPF 0 and exactly MaxPacketSize bytes, the last has LPF 1 (an interval is not left open: the next ACK TP finds the previous interval closed)"),
        IsoOutSeq => ("U3-I5", "USB3 8.12.6.1, Figure 8-61", "the first data packet of an isochronous OUT service interval has sequence number 0 and every further data packet of the interval the next number (the host sends the packets of an interval directly after the ITP, no PING, no retry)"),
        IsoOutLpf => ("U3-I6", "USB3 8.12.6.1", "an isochronous OUT data packet is at most MaxPacketSize bytes; every packet of a service interval except the last has LPF 0 and exactly MaxPacketSize bytes, the last has LPF 1 (an interval is not left open: the next interval's packet 0 finds the previous one closed)"),
        IsoOutNoHandshake => ("U3-I7", "USB3 8.12.6.1, 8.12.6.7, Table 8-35", "a device never answers an isochronous OUT data packet: no ACK, NRDY or STALL TP is sent for an isochronous OUT endpoint"),
        StreamId => ("U3-S1", "USB3 8.12.1.4.1", "on a stream endpoint the Stream ID of a data packet is a valid stream (1..FFFDh), of an ERDY a valid stream, of an NRDY Prime or the current stream, of an ACK TP a valid stream, Prime (FFFEh) or NoStream (FFFFh); on an endpoint without streams it is 0"),
        StreamState => ("U3-S2", "USB3 8.12.1.4.2.1..8.12.1.4.2.10 (Figures 8-38, 8-39, 8-40)", "the packets of a bulk IN stream pipe follow the Stream Protocol State Machine: NRDY(Prime) answers ACK(Prime), ERDY(stream) is sent in Idle with NumP > 0, ACK(NoStream) rejects only a proposal, a data packet is sent only in Move Data and carries CStream, ACK TPs in Move Data carry CStream"),
        PrimeAck => ("U3-S3", "USB3 8.12.1.4.2.1, 8.12.1.4.2.4", "an ACK TP with the Prime Stream ID has NumP > 0 and PP = 0, an ACK TP with NoStream has NumP = 0 and PP = 0, and an ACK TP that starts or accepts a stream has NumP > 0 and PP = 1"),
        // ---- N: SuperSpeedPlus capability negotiation (Polling.LFPS .. Polling.PortConfig) ----------------------------------
        ScdFormat => ("U3-N1", "USB3 6.9.4.1, 6.9.4.2, Tables 6-32", "an SCD train is made of whole SCD1 (0010b) / SCD2 (1101b) units, each logic value a Polling.LFPS burst (0.6..1.4 us) whose tRepeat to the next burst is 6..9 us (0) or 11..14 us (1), LSb first, consecutive units back to back; a train ends only after a multiple of four logic values"),
        ScdEnd => ("U3-N2", "USB3 6.9.4.2, Figure 6-36 (c)", "an SCD transmission is completed with an extra burst longer than 28 us followed by electrical idle of at least 28 us (2 x the longest tRepeat)"),
        ScdOrder => ("U3-N3", "USB3 7.5.4.3.2, 7.5.4.4.1", "a port sends SCD2 (Polling.LFPSPlus) only after the SCD1 / SCD2 of its partner has been received: no SCD2 train starts before a complete SCD of the other direction"),
        LbpmFormat => ("U3-N4", "USB3 6.9.5.1, 6.9.5.2, Table 6-33", "an LBPM is a delimiter (one tPWM of LFPS, one tPWM of idle, tPWM 2.0..2.4 us), eight logic values LSb first (1/3 LFPS = 0.5..0.8 us for 0, 2/3 LFPS = 1.33..1.8 us for 1, one tPWM each) and a delimiter; consecutive LBPMs share the delimiter"),
        LbpmFields => ("U3-N5", "USB3 7.5.4.5.1, Table 7-13", "an LBPM is a PHY Capability LBPM (b1:b0 = 00, speed 00 / 01, reserved bits zero) or a PHY Ready LBPM (b1:b0 = 01, reserved bits zero); nothing else is defined in Polling.PortMatch / PortConfig"),
        CapMatch => ("U3-N6", "USB3 7.5.4.5.1, 7.5.4.5.2, Table 7-14", "a port sends its first PHY Ready LBPM only after it announced the start-up PHY capability match of the two ports' highest capabilities (the lower speed and lane count of the two initial announcements)"),
        NegRate => ("U3-N7", "USB3 7.5.4.6, 7.5.4.7, 6.3", "after the PHY Ready LBPM handshake the symbol stream runs at the matched rate: 2000 ps per symbol (5 GT/s) for Gen 1, 825 ps (10 GT/s, 132 bits per 16 symbols) for Gen 2; a port without any LBPM exchange runs Gen 1"),
        // ---- W: dual-lane (x2) operation -------------------------------------------------------------------------------
        LaneSkew => ("U3-W1", "USB3 6.13.8, Table 6-34 (TP4)", "the lane-to-lane skew of the two lanes of an x2 link is at most 6400 ps at the receiver input (the two lanes' COM / SKP of one ordered set arrive within it)"),
        OsLanes => ("U3-W2", "USB3 6.13.6, 6.4.3.2", "ordered sets (TS1, TS2, TSEQ, SKP) are sent simultaneously on both lanes with the same symbols, an ordered set starts on both lanes at once (an odd striped run is padded with idle symbols before one)"),
        LaneSeed => ("U3-W3", "USB3 6.13.5, 6.3.1.3", "scrambling operates per lane: the LFSR seed is FFFFh on lane 0 and 8000h on lane 1 (Gen 1x2), so logical idle striped over the lanes descrambles to 00h on each lane with its own seed"),
        ConfigLane => ("U3-W4", "USB3 6.13.1, 6.13.3", "connect detect and the start-up negotiation (Polling.LFPS, SCD, LBPM, Ping.LFPS, Warm Reset LFPS) are performed on the Configuration Lane, lane 0, only; lane 1 carries no LFPS"),
        // ---- G: Gen 2 block stream ------------------------------------------------------------------------------------
        BlockHeader => ("U3-G1", "USB3 6.3.2.2", "a 128b/132b block header is 0011b (data block) or 1100b (control block)"),
        SyncInterval => ("U3-G2", "USB3 6.4.1.2.1 rules 3, 4", "a SYNC ordered set is sent every 32 TS1/TS2 ordered sets and every 16384 TSEQ ordered sets in Gen 2 training"),
        TsSymbols => ("U3-G3", "USB3 Tables 6-7..6-11, 6.4.1.2.2", "TS1 / TS2 / TSEQ / SYNC / SDS blocks carry their identifier symbols; symbols 14 and 15 are the identifier or a DC-balance pair (DFh F7h / 20h 08h) chosen by the running DC-balance algorithm"),
        SkpBlock => ("U3-G4", "USB3 Table 6-13, 6.4.3.3", "a SKP ordered set block is 4N SKP symbols (CCh), SKPEND (33h) and three scrambler-seed symbols carrying the transmitter LFSR state"),
        SdsOrder => ("U3-G5", "USB3 6.4.1.2.2 (SDS), 7.5.4.10.1", "an SDS ordered set is sent once, directly before the first data block of a data stream, and is followed by a data block"),
        DphReplica => ("U3-G6", "USB3 7.2.1.1, 7.2.1.1.1, Figure 7-4", "a non-deferred Gen 2 data packet header starts with DPHSTART and carries two copies of its data length equal to the length field; header packets of other types and deferred data packet headers (DF = 1) use HPSTART and have no copy"),
        NullCrc => ("U3-G7", "USB3 7.2.1.2.2 and ECN SSP partially nullified DPP CRC-32", "a Gen 2 data packet payload that ends in DPPABORT after its full length (partially nullified) carries an invalid CRC-32"),
        BlockAlign => ("U3-G8", "USB3 6.3.2.2, 7.1.2, 7.2.1.3", "a control block (ordered set) starts on a block boundary and holds only control symbols; a data block holds only data symbols"),
        SkpRxEq => ("U3-G9", "USB3 6.4.3.3 and ECN Gen 2 SKP OS Insertion in Polling.RxEQ", "in Polling.RxEQ a SKP ordered set is sent no more often than once every 128 TSEQ ordered sets (and need not be sent at all)"),
    }
}
