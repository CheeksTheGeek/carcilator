// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The HMC rule catalogue. Prefixes: `PK` packets (HMC 2.1 Transaction Layer, Packet Integrity, Table 102), `LK` link layer and retry (Link Layer, Link Retry),
//! `FC` token flow control (Packet Flow Control), `IN` initialization (Power-On and Initialization), `PW` power states and retraining (Power State Management, Tables 8, 112, 113),
//! `TX` transaction layer behaviour of the cube (Request / Response Commands, Tagging, Addressing). "HMC 2.1 n" cites the specification; "defined here" marks a number or
//! choice the text leaves open (`docs/ref/hmc/README.md` section 8). `docs/ref/hmc/rules.md` is generated from this enum by `tests/catalogue.rs`.

use periph::rule_enum;

rule_enum! {
    /// An HMC protocol rule.
    pub enum Rule {
        // ---- PK: packets -----------------------------------------------------------------------------------------------
        PkCrc => ("HMC-PK1", "HMC 2.1 Packet Integrity, Poisoned Packets", "the CRC of a transmitted packet is the Koopman CRC-32K of the packet with the CRC field zero; only the inverted value (poisoned packet) is otherwise allowed, and a NULL FLIT is never poisoned"),
        PkLength => ("HMC-PK2", "HMC 2.1 Packet Length, Tables 23, 100, 101", "the LNG field equals the number of FLITs of the packet and the length the command defines (flow packets 1 FLIT, a read response 1 + its data FLITs, never more than 17)"),
        PkCmdDir => ("HMC-PK3", "HMC 2.1 Tables 23, 100, 101", "the command is an encoding defined for the direction of the packet: request and flow commands from the requester, response and flow commands from the responder"),
        PkFlowFields => ("HMC-PK4", "HMC 2.1 Table 102, Flow Commands", "the fields of NULL, PRET, TRET and IRTRY packets that Table 102 requires to be 0 are 0 (ADRS, CUB, TAG; SEQ and FRP of PRET; RTC of PRET and IRTRY; SEQ of IRTRY)"),
        PkContiguous => ("HMC-PK5", "HMC 2.1 Link Layer", "all FLITs of a packet are transmitted sequentially without interruption: no idle beat, NULL FLIT or training beat inside a packet"),
        PkResponseMatch => ("HMC-PK6", "HMC 2.1 Tagging, Request Packets, Response Commands", "a response carries the CUB of its cube and the tag of an outstanding non-posted request (once), or is an unsolicited ERROR response: no response to a posted request, no duplicate, no orphan"),
        PkDinv => ("HMC-PK7", "HMC 2.1 Table 102 note 7", "DINV = 1 comes with a non-zero ERRSTAT"),
        PkErrorTag => ("HMC-PK8", "HMC 2.1 Table 102 note 6, Error Response Command", "the TAG of an ERROR response holds the cube number in TAG[2:0] and zero in TAG[10:3]"),
        // ---- LK: link layer ----------------------------------------------------------------------------------------------
        LkSeq => ("HMC-LK1", "HMC 2.1 Packet Sequence Number Generation", "SEQ increments by 1 modulo 8 for every packet saved for retransmission, not for PRET and IRTRY (first packet after reset: 1; it continues across sleep)"),
        LkFrp => ("HMC-LK2", "HMC 2.1 Forward Retry Pointer Generation", "FRP of a saved packet is the retry buffer position after its tail, modulo 512 FLITs (the first packet has FRP 1)"),
        LkRrp => ("HMC-LK3", "HMC 2.1 Forward Retry Pointer Reception and Embedding", "RRP is 0 until the local link slave extracted an FRP, then the FRP of the latest good packet received, never an older one than before"),
        LkIrtryStream => ("HMC-LK4", "HMC 2.1 StartRetry Sequence, LinkRetry Sequence", "an IRTRY stream (StartRetry flag FRP[0] or ClearErrorAbort flag FRP[1], never both) is contiguous and has exactly the programmed number of IRTRY packets"),
        LkRetryStart => ("HMC-LK5", "HMC 2.1 Error Abort Mode, StartRetry Sequence", "a link slave that received a corrupted packet starts its StartRetry IRTRY stream within 64 FLIT times of the corrupted tail (defined here)"),
        LkReplay => ("HMC-LK6", "HMC 2.1 LinkRetry_FLIT State", "after the ClearErrorAbort stream the master retransmits all packets saved for retransmission, in order, with their original SEQ and FRP and content"),
        LkReplayFirst => ("HMC-LK7", "HMC 2.1 LinkRetry Sequence Exit", "no new packet is sent between a ClearErrorAbort stream and the end of the retransmission of the saved packets"),
        LkClear => ("HMC-LK8", "HMC 2.1 LinkRetry Sequence, IRTRY Packet Operation", "a master that received a StartRetry stream answers with a ClearErrorAbort stream within 64 FLIT times of the end of the received stream (defined here)"),
        // ---- FC: flow control ----------------------------------------------------------------------------------------------
        FcOverdraw => ("HMC-FC1", "HMC 2.1 Packet Flow Control", "the link master does not transmit a transaction packet whose LNG exceeds the tokens returned to it (flow packets and retransmissions use no tokens)"),
        FcOverReturn => ("HMC-FC2", "HMC 2.1 Packet Flow Control", "the tokens a receiver returns do not exceed its input buffer plus the FLITs it received"),
        FcInit => ("HMC-FC3", "HMC 2.1 Transaction Layer Initialization", "the host grants at least the FLITs of its largest response packet plus 6 tokens before its first request and the credit outstanding never exceeds 1023 tokens"),
        // ---- IN: initialization -----------------------------------------------------------------------------------------------
        InNullHold => ("HMC-IN1", "HMC 2.1 Power-On and Initialization 5e, 5f", "at least 32 NULL FLITs are sent after the training sequence before the first non-NULL packet"),
        InFirstTret => ("HMC-IN2", "HMC 2.1 Power-On and Initialization 5g", "the first packet of the cube after the link layer became active is a TRET (with FRP 1 and RRP 0, which LK2 and LK3 judge)"),
        InOrder => ("HMC-IN3", "HMC 2.1 Power-On and Initialization 4a, 5a .. 5f, Figure 9", "training order: the cube sends PRBS, then NULL FLITs, then TS1, then NULL FLITs; the host sends NULL FLITs, then TS1, then NULL FLITs; packets only after the training"),
        InTiming => ("HMC-IN4", "HMC 2.1 Table 112, Figure 10", "the cube starts NULL FLITs within tRESP1 (1 ms) of the host's, TS1 within tRESP2 (4 us) of the host's TS1, and the NULL FLITs after TS1 between tRESP3 min (10 ns) and max (200 ns) after the host's"),
        // ---- PW: power states -------------------------------------------------------------------------------------------------
        PwTpst => ("HMC-PW1", "HMC 2.1 Power State Management, Table 113 (tPST)", "LxTXPS follows every transition of LxRXPS within tPST max (1.5 us)"),
        PwTrst => ("HMC-PW2", "HMC 2.1 Power-On and Initialization 2a, Table 112 (tRST)", "P_RST_N is low for at least tRST (20 ns)"),
        PwTis => ("HMC-PW3", "HMC 2.1 Power-On and Initialization 2a, Table 113 (tIS)", "LxRXPS is stable at least tIS (10 ns) before P_RST_N rises"),
        PwTlrp => ("HMC-PW4", "HMC 2.1 Table 8, Table 113 (tLRP)", "a link retraining pulse on LxRXPS (a low pulse not longer than tLRP max) is between 100 ns and 250 ns wide"),
        PwTsref => ("HMC-PW5", "HMC 2.1 Table 8, Table 113 (tSREF)", "LxRXPS stays low for at least tSREF (1 ms) when it enters sleep (a low pulse longer than tLRP max)"),
        PwTsme => ("HMC-PW6", "HMC 2.1 Table 113 (tSME), Figure 11", "after LxTXPS fell the cube stops transmitting (beats idle) within tSME (400 ns)"),
        PwTop => ("HMC-PW7", "HMC 2.1 Table 113 (tOP)", "LxRXPS stays high for at least tOP (1 ms) between low pulses"),
        PwTtxd => ("HMC-PW8", "HMC 2.1 Table 113 (tTXD), Figure 11", "after LxTXPS rose the cube sends PRBS within tTXD (50 us)"),
        // ---- PS: link power state sequencing (entry and exit of sleep and down mode) ----------------------------------------
        PsQuiesce => ("HMC-PS1", "HMC 2.1 Power State Management (sleep or down mode entry), Table 8", "a link enters sleep (LxRXPS low longer than tLRP max) only when its traffic is quiesced: every request has received a response, or tQUIESCE (defined here: 10 us) has passed since the last request"),
        PsNoRequest => ("HMC-PS2", "HMC 2.1 Power State Management, Figure 11 note 4, Table 8", "the host sends no request packet while LxRXPS is low (sleep or down mode, retraining): the downstream link carries NULL FLITs or is pulled high or low"),
        PsDownQuiet => ("HMC-PS3", "HMC 2.1 Power State Management (down mode, first way), Table 8", "a link whose LxRXPS is LOW when P_RST_N rises is in down mode: its cube transmits nothing (Tx lanes pulled high or low) until LxRXPS rises"),
        // ---- TX: transaction layer -------------------------------------------------------------------------------------------------
        TxRespType => ("HMC-TX1", "HMC 2.1 Table 23, Table 100", "the response of a request is the response command Table 23 lists for it (RD_RS, WR_RS, MD_RD_RS, MD_WR_RS) with the length it lists"),
        TxOnce => ("HMC-TX2", "HMC 2.1 Transaction Layer, Tagging", "every non-posted request is answered within the watchdog time (defined here)"),
        TxReadData => ("HMC-TX3", "HMC 2.1 READ and WRITE Request Commands", "a read response returns the data last written to the (wrapping) address range, zero where nothing was written"),
        TxAtomic => ("HMC-TX4", "HMC 2.1 Atomic Request Commands", "an atomic request returns the original operand and atomic flag Tables 27 .. 96 define and leaves the result in memory"),
        TxMode => ("HMC-TX5", "HMC 2.1 MODE READ and WRITE Request Commands", "a MODE request is issued only after the previous one was answered, and a MODE READ returns the register bits selected by start and size right-justified (zero for a non-existent register)"),
        TxErrstat => ("HMC-TX6", "HMC 2.1 Tables 17 .. 22, Valid Field Command Summary", "ERRSTAT of a response is zero except for the defined cases: invalid command 0x30, invalid length 0x31, non-existent cube 0x32, poisoned data 0x03"),
        TxTagReuse => ("HMC-TX8", "HMC 2.1 Tagging", "a tag is not used in another non-posted request while a request with that tag is outstanding"),
        // ---- PH: physical layer, logical sub-block (full-width link) ------------------------------------------------------------
        PhyScramble => ("HMC-PH1", "HMC 2.1 Scrambling and Descrambling, Table 6", "the scrambled stream of zero data (PRBS beats, NULL FLITs of the training) on every lane obeys the scrambler polynomial: PRBS31 1 + x-28 + x-31 for protocol 2.x, PRBS15 1 + x-14 + x-15 for 1.x, up to a constant inversion of the lane (polarity)"),
        PhySeeds => ("HMC-PH2", "HMC 2.1 Scrambling and Descrambling", "the scrambler seeding values vary per lane: no two lanes carry the same scrambler sequence"),
        PhyRunLength => ("HMC-PH3", "HMC 2.1 Lane Run Length Limitation", "no lane carries a run of 101 or more consecutive identical digits (limit 100 UI), in either direction, at any time"),
        PhyTs1 => ("HMC-PH4", "HMC 2.1 Training Sequence, Table 7", "a TS1 character is 1111 0000 LLLL SSSS (bit 0 sent first): lane field 0xC on the highest numbered lane, 0x3 on the lowest, 0x5 on the others (lanes counted as the transmitter numbers them), sequence incrementing by 1 modulo 16 per character (every 1, 2 or 4 characters for the programmed HMC option)"),
        PhyOrient => ("HMC-PH5", "HMC 2.1 Lane Reversal, Lane Polarity", "the lane reversal and the per-lane polarity found at the first training stay unchanged at every later training until the next power-on reset"),
        TxAddr => ("HMC-TX7", "HMC 2.1 Memory Addressing, Tables 9 .. 11", "the vault and bank a cube selects for a request are the ones the address map of the programmed maximum block size and density gives"),
    }
}
