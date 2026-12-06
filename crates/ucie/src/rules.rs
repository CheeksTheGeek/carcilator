// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The UCIe rule catalogue. Prefixes: `SB` sideband link and packets (UCIe 4.0 4.1.5, 5.13, 7.1), `LT` link training state machine (4.5), `PN` pin states (4.5.3, 5.11, 5.12),
//! `MB` mainband framing and clocking (4.1, 5.11), `TR` training patterns (4.4, 4.5.3.3), `LN` lane reversal / repair / degrade (4.2, 4.3, 4.5.3.3.5, 4.5.3.3.6), `AD` Die-to-Die
//! adapter (chapter 3), `RD` RDI (10.1, 10.3), `FD` FDI (10.2, 10.3), `PR` protocol mappings (chapter 2, 3.3), `MT` management transport (3.0+, 8.2), `CP` Adapter compliance (11.2, 9.5.4.4), `LD` LinkReset / Disabled (3.5, 10.3.3).
//! `docs/ref/ucie/rules.md` is generated from this enum by `tests/catalogue.rs` and gated against it. "UCIe 4.0 n" is the specification of November 12, 2026 (base rules are cited
//! at 4.0 and 3.0 and the revision of the first appearance is the `since` column, found by the text search of `tools/ucie/gen_msgs.py` / the README table); "defined here" marks a
//! number or a choice the specification leaves open (README section 2).

use periph::rule_enum;

rule_enum! {
    /// A UCIe protocol rule.
    pub enum Rule {
        // ---- SB: sideband ---------------------------------------------------------------------------------------------
        SbWordLen => ("UC-SB1", "UCIe 4.0 4.1.5, Figure 4-7", "a sideband serial word is exactly 64 UI (64 clock pulses of one burst)"),
        SbGap => ("UC-SB2", "UCIe 4.0 4.1.5, Figure 4-8", "two serial words are separated by at least 32 UI of low sideband clock (no Performant Mode is negotiated)"),
        SbIdle => ("UC-SB3", "UCIe 4.0 4.1.5, 4.5.3.2", "outside a serial word the sideband data and the sideband clock are held low"),
        SbClock => ("UC-SB4", "UCIe 4.0 5.13, Figure 5-74", "the sideband clock is an 800 MHz strobe aligned with the data: 1250 ps per bit, high for the first 625 ps"),
        SbCp => ("UC-SB5", "UCIe 4.0 7.1.2.1, Tables 7-5, 7-7", "the Control Parity bit of a header is the even parity of all header bits except DP and CP"),
        SbDp => ("UC-SB6", "UCIe 4.0 7.1.2.1, Tables 7-5, 7-7", "the Data Parity bit of a header is the even parity of the data word (0 without data)"),
        SbOpcode => ("UC-SB7", "UCIe 4.0 7.1.1, Table 7-1", "the opcode of a sideband packet is a defined encoding"),
        SbReserved => ("UC-SB8", "UCIe 4.0 7.1.2, Figures 7-1 .. 7-4, Tables 7-5, 7-7", "reserved header bits of a sideband packet are zero (including BE[7:4] and the address LSBs of 32-bit requests)"),
        SbIds => ("UC-SB9", "UCIe 4.0 7.1.1, Tables 7-3, 7-4", "srcid and dstid of a packet on the UCIe Link are defined values (dstid[2] set for a remote die terminated packet, dstid[1:0] 01b / 10b / 11b for messages)"),
        SbMsgCode => ("UC-SB10", "UCIe 4.0 7.1.2.2, 7.1.2.3, Tables 7-8 .. 7-11", "the (msgcode, msgsubcode) of a message is a defined encoding for its opcode (with or without data)"),
        SbTag => ("UC-SB11", "UCIe 4.0 7.1.2.1, Table 7-5", "the Tag of a register access request is not reused while a request with that Tag is outstanding"),
        SbCpl => ("UC-SB12", "UCIe 4.0 7.1.2.1, Table 7-7", "a completion carries the Tag of an outstanding register access request, with data iff the request was a read that succeeded (UR / CA completions carry 64-bit data), status SC / UR / CA / Stall"),
        SbOrphan => ("UC-SB13", "UCIe 4.0 7.1, 4.5.3", "a response message answers an outstanding request of the other die (no response without a request)"),
        SbTimeout => ("UC-SB14", "UCIe 4.0 7.1, 4.5 (Timeout)", "a request that expects a response gets it within 8 ms (-0 % / +50 %, so within 12 ms)"),
        SbPriority => ("UC-SB15", "UCIe 4.0 4.1.5.2, 7.1.2.6", "priority sideband packets (opcodes 11110b, 11111b) are sent only when PSPT was negotiated (never here: the SBFE bit is 0)"),
        SbUie => ("UC-SB16", "UCIe 4.0 7.1.3.1, 7.1.3.2", "a Receiver of sideband packets checks the Control and Data Parity: a packet with a wrong parity is a fatal Uncorrectable Internal Error that takes the RDI to LinkError, so the Link goes to TRAINERROR (within 8 ms, defined here: the handshake timeout of 4.5.3.8)"),
        // ---- LT: link training state machine ----------------------------------------------------------------------------
        LtGraph => ("UC-LT1", "UCIe 4.0 4.5.3, Figures 4-33, 4-34, 4-41", "the LTSM changes state only along the arcs of Figures 4-33 / 4-34 / 4-41 (any state to TRAINERROR, TRAINERROR to RESET)"),
        LtOwner => ("UC-LT2", "UCIe 4.0 4.5.3.2 .. 4.5.3.7, Tables 7-9, 7-11", "a training message is sent only in the state it belongs to (MBINIT.x / MBTRAIN.x messages in that substate; Data-to-Clock test messages in REPAIRMB or an MBTRAIN substate)"),
        LtOrder => ("UC-LT3", "UCIe 4.0 4.5.3.3 .. 4.5.3.4", "within a state the requests follow the order of the handshakes and a new request is sent only after the previous one was answered"),
        LtExit => ("UC-LT4", "UCIe 4.0 4.5.3.3, 4.5.3.4 (exit conditions)", "a module leaves an MBINIT / MBTRAIN substate only after it has sent and received the response of the last handshake of the substate (done / end)"),
        LtTimeout => ("UC-LT5", "UCIe 4.0 4.5 (Timeout)", "every state except RESET, ACTIVE, L1 / L2 and TRAINERROR is left within 8 ms (-0 % / +50 %: 12 ms)"),
        LtResetDwell => ("UC-LT6", "UCIe 4.0 4.5.3.1", "the Physical Layer remains in RESET for at least 4 ms upon every entry"),
        LtPattern => ("UC-LT7", "UCIe 4.0 4.5.3.2 steps 1, 5", "in SBINIT the clock pattern is sent for 1 ms and held low for 1 ms alternately: a burst of pattern words lasts at most 1 ms (plus one word) and the next one starts no earlier than 2 ms after the previous burst began"),
        LtTrainerror => ("UC-LT8", "UCIe 4.0 4.5.3.8", "TRAINERROR is entered from any state but RESET / SBINIT through the TRAINERROR Entry req / resp handshake (or after 8 ms without a response)"),
        LtParam => ("UC-LT9", "UCIe 4.0 4.5.3.3.1", "the {MBINIT.PARAM configuration resp} carries the highest data rate both modules support and echoes the requested clock mode"),
        RtResolve => ("UC-LT10", "UCIe 4.0 4.5.3.7.1, 4.5.3.7.2, Tables 4-10 .. 4-12", "the {PHYRETRAIN.retrain start resp} carries the retrain encoding resolved from the two {PHYRETRAIN.retrain start req} encodings (speed idle, then repair, then Tx self calibration)"),
        // ---- PN: pin states ---------------------------------------------------------------------------------------------
        PnTri => ("UC-PN1", "UCIe 4.0 4.5.3.1, 4.5.3.2, 4.5.3.3.1, 4.5.3.3.2, 4.5.3.8, 4.5.3.9", "in RESET, SBINIT, MBINIT.PARAM, MBINIT.CAL, TRAINERROR and L1 / L2 every mainband Transmitter (data, Valid, clock, track) is tri-stated"),
        PnX => ("UC-PN2", "UCIe 4.0 chapter 5 (signalling)", "no sideband pin and no mainband pin that is driven is unknown (X)"),
        PnTrack => ("UC-PN3", "UCIe 4.0 4.5.3.3.5 .. 4.5.3.7", "the Track Transmitter is held low from MBINIT.REVERSALMB to PHYRETRAIN (outside MBINIT.REPAIRCLK and Runtime Recalibration)"),
        PnClock => ("UC-PN4", "UCIe 4.0 4.5.3.3.4 .. 4.5.3.7", "when the forwarded clock does not toggle in the training states it is held differential low (CKP low, CKN high) or free running"),
        // ---- MB: mainband framing and clock -----------------------------------------------------------------------------
        MbValid => ("UC-MB1", "UCIe 4.0 4.1.2, 5.11", "Valid frames 8 UI of data: asserted for the first 4 UI and de-asserted for the next 4 UI; in ACTIVE every frame starts a multiple of 8 UI after the first one"),
        MbClkDiff => ("UC-MB2", "UCIe 4.0 4.1.3, 5.11", "the forwarded clock is differential: CKP and CKN are complementary whenever the clock toggles"),
        MbUi => ("UC-MB3", "UCIe 4.0 4.5.3.3 (4 GT/s), 4.5.3.4.3 (SPEEDIDLE), 5.1.1", "the forwarded clock changes level every UI: 250 ps at 4 GT/s (MBINIT and until SPEEDIDLE) and 125 ps at the negotiated 8 GT/s afterwards"),
        MbPostamble => ("UC-MB4", "UCIe 4.0 4.1.3, 5.11", "in strobe mode the clock keeps toggling for 16 UI after the last Valid frame before it is gated"),
        MbPark => ("UC-MB6", "UCIe 4.0 5.11", "in ACTIVE, in strobe mode, the parking level of the gated clock alternates between consecutive gating events"),
        MbDataClock => ("UC-MB7", "UCIe 4.0 4.4, 5.11", "data lanes change only at a forwarded clock edge (data to clock relation, defined here for the tick grid); they hold their value while the clock is gated"),
        MbContinuous => ("UC-MB8", "UCIe 4.0 4.5.3.3.1, 4.5.3.4.5", "with continuous clock mode negotiated the clock free-runs from MBTRAIN.RXCLKCAL through ACTIVE"),
        MbStrobe => ("UC-MB9", "UCIe 4.0 4.1.3, 4.1.4", "with strobe mode negotiated the clock is gated when idle: it does not toggle for more than 16 UI plus 8 UI after Valid fell"),
        // ---- TR: training patterns --------------------------------------------------------------------------------------
        TrClock => ("UC-TR1", "UCIe 4.0 4.5.3.3.3 step 2", "the clock repair pattern is 128 iterations of 16 clock cycles (32 UI edges) followed by 8 cycles (16 UI) low"),
        TrValid => ("UC-TR2", "UCIe 4.0 4.5.3.3.4 step 2", "the VALTRAIN pattern is 128 iterations of four 1s followed by four 0s on Valid with the forwarded clock, data low"),
        TrLaneId => ("UC-TR3", "UCIe 4.0 4.5.3.3.5, Tables 4-7, 4-8", "a lane sends 128 iterations of the 16-bit Per Lane ID pattern (0101, the Lane ID LSB first, 0101), Valid framed, with a Lane ID of Tables 4-2 / 4-3"),
        TrLfsr => ("UC-TR4", "UCIe 4.0 4.4.1, 4.5.1.1, 4.5.3.4.12", "the LFSR pattern of a Data-to-Clock test is the output of the lane LFSR (Table 4-4 seeds, reset by the clear error handshake) for 4096 UI, Valid framed"),
        // ---- LN: lanes ---------------------------------------------------------------------------------------------------
        LnReversal => ("UC-LN1", "UCIe 4.0 4.2, 4.5.3.3.5", "the Lane IDs on the lanes are either all in order or all reversed (lane reversal is applied on the Transmitter and kept)"),
        LnRepair => ("UC-LN2", "UCIe 4.0 4.3.1, 4.3.3, 4.5.3.3.6", "after an {Apply repair} message the failed lane is tri-stated and the lanes shifted onto the redundant lane carry the logical lanes of 4.3.3"),
        // ---- AD: Die-to-Die adapter, flits ------------------------------------------------------------------------------
        AdCrc => ("UC-AD1", "UCIe 4.0 3.7, 3.3.3, 3.3.4, Figures 3-14 .. 3-26", "CRC0 and CRC1 of a 256B flit (Formats 3 .. 6) are the 3.7 CRC of the bytes they cover: Formats 3 and 4 CRC0 bytes 0..127 at 252..253 and CRC1 bytes 128..241 at 254..255; Formats 5 and 6 CRC0 bytes 0..125 at 126..127 and CRC1 bytes 128..253 at 254..255"),
        AdHeader => ("UC-AD2", "UCIe 4.0 3.3.3, 3.3.4, Tables 3-4, 3-5, Figures 3-14 .. 3-26", "a 256B flit has zero in its reserved bytes (Formats 3 and 4: 242..251; Format 5: 122..125 and 244..253; Format 6: none), a flit type of 00b / 10b, a defined Ack / Nak encoding (not 11b) and zero in the reserved header bits of a Streaming flit"),
        AdSeq => ("UC-AD3", "UCIe 4.0 3.8, Table 3-5", "payload flits carry the Explicit Sequence Number: a new flit the next number (1..255, 0 is reserved), a replayed flit the next number of the replay"),
        AdAckNak => ("UC-AD4", "UCIe 4.0 3.8, Table 3-5", "an Ack or Nak carries a sequence number of the flits the partner sent and has not had acknowledged (a Nak carries N-1, 255 for N = 1; 0 is reserved)"),
        AdReplay => ("UC-AD5", "UCIe 4.0 3.8", "after a Nak the transmitter replays from the Naked flit: its next payload flit has the sequence number N"),
        AdNop => ("UC-AD6", "UCIe 4.0 3.3.3, Table 3-4", "a D2D Adapter NOP flit (protocol identifier 00b, flit type 00b) carries no payload: its payload bytes are zero"),
        AdParam => ("UC-AD7", "UCIe 4.0 3.2.1.2, Tables 3-9, 3-10, 7-10", "no {FinCap.Adapter} is exchanged when Streaming is negotiated (the format follows from the two {AdvCap.Adapter}); otherwise it is the resolution of the two: the protocol, Retry and flit format both advertised"),
        AdCrc2 => ("UC-AD8", "UCIe 4.0 3.3.2, 3.7", "the CRC of a 68B flit (Format 2) is the 3.7 CRC of flit bytes 0..65 and sits in bytes 66, 67"),
        AdHdr2 => ("UC-AD9", "UCIe 4.0 3.3.2, Tables 3-2, 3-3", "a Format 2 flit header has byte 1 bits 7:6 = 00b (regular) or 11b (PDS) and a defined Ack / Nak encoding (not 11b)"),
        PdsHdr => ("UC-AD10", "UCIe 4.0 3.3.2.1", "a transmitted PDS Flit Header meets conditions 1 .. 3: byte 0 bit 4 = 1, byte 1 bits 7 and 6 = 1"),
        PdsSeq => ("UC-AD11", "UCIe 4.0 3.3.2.1, Table 3-3", "a PDS Flit Header has byte 1 bits 5:4 = 00b and the sequence number field = the bitwise inverse of NEXT_TX_FLIT_SEQ_NUM - 1"),
        PdsLen => ("UC-AD12", "UCIe 4.0 3.3.2.1", "a PDS token is the header, zeros to the next 64B multiple, at least two more 64B chunks of zeros and zeros up to a 256B multiple: data does not resume earlier"),
        PdsZero => ("UC-AD13", "UCIe 4.0 3.3.2.1", "every byte of a PDS token after the two header bytes is zero"),
        PdsReplay => ("UC-AD14", "UCIe 4.0 3.3.2.1", "a replay in the 68B format starts from a fresh 256B-aligned boundary (the stream is terminated with a PDS before the first replayed flit)"),
        PdsIdle => ("UC-AD15", "UCIe 4.0 3.3.2.1; gap of 16 UI defined here", "the transmitter does not pause (valid data) in the middle of a 68B data stream: the stream is terminated with a PDS token and its padding first"),
        RawData => ("UC-AD16", "UCIe 4.0 3.3.1; stub pattern defined here", "in Raw Format the Adapter passes the Protocol Layer bytes to the Physical Layer unmodified (the stub's 64B word k has byte j = k + j)"),
        PrFormat => ("UC-PR1", "UCIe 4.0 3.3.3, Table 3-4, 2.4", "a payload flit carries the protocol identifier of the negotiated protocol (Streaming / PCIe Flit Mode: 01b; CXL: 01b CXL.io, 10b CXL.cachemem when CXL.cache or CXL.mem is enabled, 11b ARB/MUX when both exist), never 00b, and flit type 00b (Management flits only when Management Transport was negotiated)"),
        PrStack => ("UC-PR2", "UCIe 4.0 3.1, 3.3.3, Tables 3-4, 3-5", "the Stack Identifier bit of a flit header is 0 (Stack 0) unless Multi_Protocol_Enable was negotiated and Stack 1 is enabled"),
        MtOpcode => ("UC-MT1", "UCIe 4.0 7.1.2.4, 7.1.2.5, 4.5.3.3.1.1, 8.2", "Management Port Messages (opcodes 10111b, 11000b) are sent on the sideband only when the Management Transport protocol was negotiated there (SBFE bit 0; the negotiation is declared by the harness, README)"),
        MtFlit => ("UC-MT2", "UCIe 4.0 3.3.3, 8.2.2.2", "a Management flit (flit type 10b) is sent only when the Management Transport protocol was negotiated in the Adapter capabilities (bit 31) with a 256B flit format (Formats 3 .. 6)"),
        SfesNeg => ("UC-MT3", "UCIe 4.0 4.5.3.3.1.1", "SFES is set in the {MBINIT.PARAM configuration resp} exactly when both configuration requests had it, and {MBINIT.PARAM SBFE req / resp} follow only when SFES was negotiated"),
        MtpBit => ("UC-MT4", "UCIe 4.0 4.5.3.3.1.1", "the MTP bit of an {MBINIT.PARAM SBFE resp} is set only if the SBFE request it answers had it set"),
        // ---- CP: Adapter compliance (Adapter Compliance Mode, Link State Injection) ------------------------------------------------------
        CpPayload => ("UC-CP1", "UCIe 4.0 9.5.4.4.1, 11.2", "a module in a compliance mode (Adapter Compliance Control 01b / 10b, taken at the last entry of RDI to Retrain) sends no new protocol flit: the Adapter \"only performs actions based on the triggers and setup\" of the compliance registers (replays and Acks of earlier flits, injected Test / NOP flits are allowed)"),
        CpParam => ("UC-CP2", "UCIe 4.0 9.5.4.4.1", "a module in a compliance mode sends no parameter exchange message ({AdvCap.*}, {FinCap.*}): the Adapter \"does not perform Parameter exchanges\""),
        CpReq => ("UC-CP3", "UCIe 4.0 9.5.4.4.4, 9.5.4.4.5, 11.2", "a Link State request ({LinkMgmt.Adapter0 / 1.Req.*}) leaves a module in Adapter Compliance Mode (10b) only once per 0b -> 1b transition of the Link State Injection Control enable of its stack with Injection Type 0b, and is the request of the Link Request field"),
        CpRsp => ("UC-CP4", "UCIe 4.0 9.5.4.4.4, 9.5.4.4.5, 11.2", "a Link State response ({LinkMgmt.Adapter0 / 1.Rsp.*}) leaves a module in Adapter Compliance Mode (10b) only with Injection Type 1b enabled, once for each received request that matches the Link Request field, and is the response of the Link Response field"),
        CpMode => ("UC-CP5", "UCIe 4.0 9.5.4.4.1", "in PHY only Link Training or Retraining (Adapter Compliance Control 01b) the Adapter performs no injection: no Link State message and no Test flit leaves the module"),
        CpFlr => ("UC-CP6", "UCIe 4.0 9.5.4.4.1, 4.5.3.8", "a write of 1 to Force Link Reset (Adapter Compliance Control bit 2) makes the Adapter take the RDI to LinkError: the module's Link goes through TRAINERROR within 8 ms (defined here: the TRAINERROR handshake timeout of 4.5.3.8)"),
        // ---- LD: Adapter LSM / RDI LinkReset and Disabled ----------------------------------------------------------------------------
        LdOrder => ("UC-LD1", "UCIe 4.0 3.5, 10.3.3.5, 10.3.3.6, 10.3.3.8", "the RDI is taken to LinkReset / Disabled only after the Adapter LSM handshake of that state is through: {LinkMgmt.RDI.Req.LinkReset / Disable} of a module follows the {LinkMgmt.Adapter0.Rsp.LinkReset / Disable} of its Adapter LSMs (\"LinkReset or Disabled is propagated to RDI SM only if all the Adapter LSMs associated with it transition\")"),
        LdDown => ("UC-LD2", "UCIe 4.0 10.3.3.5, 10.3.3.6, 10.3.3.8, 4.5.3.1", "once the RDI LinkReset / Disabled handshake is through (both {LinkMgmt.RDI.Rsp.*} of the state sent) the Link is down: the module's LTSM is in RESET within 8 ms (defined here: the timeout of the handshake, 10.3.3.8)"),
        // ---- RD / FD: RDI and FDI -----------------------------------------------------------------------------------------
        RdState => ("UC-RD1", "UCIe 4.0 10.1.5, 10.3.3, Figure 10-6, Table 10-4", "the RDI state status changes only along the arcs of the RDI state machine (Reset, Active, Active.PMNAK, L1, L2, LinkReset, Retrain, Disabled, LinkError)"),
        RdEntry => ("UC-RD2", "UCIe 4.0 10.3.3.1", "RDI leaves Reset for Active only after lp_state_req showed NOP (Reset) for at least one clock and then Active"),
        RdIrdy => ("UC-RD3", "UCIe 4.0 10.1.3 (Table 10-1, lp_irdy)", "lp_irdy is not presented while pl_state_sts is Reset, except for a few clocks (8, defined here) after a LinkError to Reset transition"),
        RdTrdy => ("UC-RD4", "UCIe 4.0 10.1.3 (Table 10-1, pl_trdy), 10.3.3.7", "pl_trdy is asserted only while pl_state_sts is Active or, in LinkError, during the pl_stallreq / lp_stallack handshake"),
        RdStall => ("UC-RD6", "UCIe 4.0 10.3.2 (rules 2 .. 6)", "the pl_stallreq / lp_stallack handshake is four-phase: pl_stallreq rises only while lp_stallack is low and falls only while lp_stallack is high, lp_stallack rises only while pl_stallreq is high and falls only after pl_stallreq fell, and lp_irdy is low while lp_stallack is high"),
        RdStallUse => ("UC-RD7", "UCIe 4.0 10.3.2", "\"On RDI, the Stallreq/Ack mechanism must be used when exiting Active state to Retrain, PM, LinkReset or Disabled states\": pl_state_sts leaves Active for one of them only after lp_stallack rose in a handshake since the Active entry"),
        RdPm => ("UC-RD5", "UCIe 4.0 10.1.7, 10.3.3.2", "RDI enters L1 / L2 only while lp_state_req asks for it"),
        PmRequest => ("UC-PM1", "UCIe 4.0 10.1.7", "a PM request ({LinkMgmt.RDI.Req.L1 / L2}) is sent only from ACTIVE with no traffic: every flit either module sent is acknowledged (empty retry buffer, nothing pending)"),
        PmResponse => ("UC-PM2", "UCIe 4.0 10.1.7", "a Physical Layer responds to a PM request (PM response or PMNAK) within 2 us"),
        PmEntry => ("UC-PM3", "UCIe 4.0 10.1.7", "PM (L1 / L2) is entered only once both Physical Layers have sent and received a valid PM response"),
        PmExit => ("UC-PM4", "UCIe 4.0 10.1.7, 10.3.3.3", "{LinkMgmt.RDI.Rsp.Active} (PM exit and Active entry) is sent only after the Link retraining has finished (LTSM in LINKINIT)"),
        PmRetry => ("UC-PM5", "UCIe 4.0 10.1.7", "after a {LinkMgmt.RDI.Rsp.PMNAK} the PM request is repeated at least 2 us later unless the partner requested PM meanwhile"),
        PmAdapter => ("UC-PM6", "UCIe 4.0 3.5, 3.6", "the RDI PM request ({LinkMgmt.RDI.Req.L1 / L2}) of a module follows the Adapter LSM handshake of that state ({LinkMgmt.Adapter0.Rsp.L1 / L2} sent or received): \"All Adapter LSMs ... must be in PM before RDI SM is transitioned to PM\""),
        PmAdapterUp => ("UC-PM7", "UCIe 4.0 3.5", "{LinkMgmt.Adapter0.Req.Active} (the Adapter LSM negotiation to Active, at bring-up and at a PM exit) is sent only once the RDI is Active (the module's LTSM is in ACTIVE): \"RDI SM must be in Active before Adapter LSM can begin negotiation to transition to Active\""),
        MbxAccess => ("UC-MX1", "UCIe 4.0 9.5.1.11 .. 9.5.1.16, 7.1.2.1", "a write of 1 to the Sideband Mailbox Write/Read trigger makes the mailbox send exactly one sideband register access with the opcode, Byte Enables, address and write data of its Index and Data registers (the mailbox uses tags 24 .. 31, defined here); no mailbox access goes out without a trigger"),
        RgRead => ("UC-RG1", "UCIe 4.0 9.5.1, 9.5.3, 7.1.2.1", "a register read over the sideband returns the value of the register tables (reset value, read / write bits as written) in the read / write bits"),
        RgRo => ("UC-RG2", "UCIe 4.0 9.5.1, 9.5.3", "read-only and reserved bits of a register do not change by a write and read their default (0 where the text gives none, defined here)"),
        RgW1c => ("UC-RG3", "UCIe 4.0 9.5.3", "a write of 1 to a write-1-to-clear bit clears it and never sets it"),
        RgUndef => ("UC-RG4", "UCIe 4.0 9.5.3, 7.1.2.1", "a dword that no register of the block covers reads 0"),
        FdState => ("UC-FD1", "UCIe 4.0 10.2.6, 10.3.3", "the FDI state status changes only along the arcs of the FDI state machine"),
        FdStall => ("UC-FD4", "UCIe 4.0 10.3.2 (rules 2 .. 5)", "the pl_stallreq / lp_stallack handshake of the FDI is four-phase (same rules as UC-RD6)"),
        FdStallUse => ("UC-FD5", "UCIe 4.0 10.3.2", "\"On FDI, for UCIe Flit Mode, the Stallreq/Ack mechanism must only be used when exiting Active State to a PM state\": the FDI pl_state_sts leaves Active for L1 or L2 only after lp_stallack rose in a handshake since the Active entry (Raw Format: the other exits are not modelled, README section 8)"),
        FdRxActive => ("UC-FD2", "UCIe 4.0 10.2.7", "lp_rx_active_sts rises only while pl_rx_active_req is high and at least one clock after it rose; pl_rx_active_req falls only while lp_rx_active_sts is high"),
        FdEntry => ("UC-FD3", "UCIe 4.0 10.2.8, 10.2.7", "FDI reaches Active only after the Rx_active_req / Rx_active_sts handshake (both high at some time since Reset)"),
        LnDegrade => ("UC-LN3", "UCIe 4.0 4.3.7, 4.5.3.3.6, 4.5.3.4.13, Table 4-9", "after an {apply degrade} message with a lane map code (in MBINIT.REPAIRMB or MBTRAIN.REPAIR) the Transmitters of the lanes outside the functional set are tri-stated: in the Per Lane ID pattern, in every LFSR pattern test and in ACTIVE"),
        // ---- MG: Management Transport (Management Port Gateway) ---------------------------------------------------------------------
        MpmFormat => ("UC-MG1", "UCIe 4.0 7.1.2.4, 7.1.2.5, 8.2.2.2, Figures 7-5 .. 7-10, 8-37 .. 8-42, 8-53, 8-54", "a Management Port Message has a defined opcode, msgcode and length, zero in its reserved bits, fits in the flit (mainband) and every QWORD of a Management flit that is not part of an MPM is a NOP (zero); the Credit Return DWORD has zero reserved bits"),
        MpgInit => ("UC-MG2", "UCIe 4.0 8.2.3.1.2, 8.2.3.2.2, 8.2.5.2.2", "initialization phase: the Capabilities message is the first message and is sent once, credit returns for every enabled VC and response type precede Init Done, the flit with the Capabilities message has a zero CRD, and Encapsulated MTPs follow the partner's Init Done"),
        MpgCredit => ("UC-MG3", "UCIe 4.0 8.2.4.1, Table 7-19", "an Encapsulated MTP is sent only when the credits of its VC and response type cover its payload QWORDs (header and payload use the same credit); a credit return of 3FFh (infinite) is legal only during initialization"),
        MpgVc => ("UC-MG4", "UCIe 4.0 8.2.3.1.2, 8.2.3.2.2, 8.2.4.1", "an Encapsulated MTP or credit return names a VC below MIN{NumVC of both Capabilities messages} + 1 and RxQ-ID 0 (the only RxQ negotiated)"),
        // ---- CX: CXL flit mapping -------------------------------------------------------------------------------------------------
        CxlOrder => ("UC-CX1", "UCIe 4.0 3.2.1.2, Figure 3-4", "CXL / PCIe parameter exchange: the Upstream Port sends {AdvCap.Adapter} only after the Downstream Port's, only the Downstream Port sends {FinCap.Adapter} and {FinCap.CXL}, and {AdvCap.CXL} follows {FinCap.Adapter}"),
        CxlFin => ("UC-CX2", "UCIe 4.0 3.2.1.2, Tables 3-8, 7-10", "{FinCap.CXL} is the intersection of the two {AdvCap.CXL} (CXL.io, CXL.mem, CXL.cache, 68B Flit and VH) with the PCIe bit cleared: exactly one of PCIe / CXL.io names the protocol"),
        CxlDlp => ("UC-CX3", "UCIe 4.0 3.3.3, 3.3.4, Tables 3-4, 3-5, Figures 3-17 .. 3-24; DLP stub pattern defined here", "the DLP bytes of a CXL.io flit hold the Adapter's DLLP (the stub pattern of its sequence number) and Flit Header byte 0 bit 4 is 0 (reserved) in CXL.cachemem and ARB/MUX flits"),
        CxlRoute => ("UC-CX4", "UCIe 4.0 2.4, 3.3.3, Table 3-4; payload pattern defined here", "the payload of a CXL flit is the stub payload of the protocol identifier (CXL.io 01b, CXL.cachemem 10b, ARB/MUX 11b) and the stack named in its Flit Header"),
        // ---- ST: stack multiplexing --------------------------------------------------------------------------------------------
        StackAlternate => ("UC-ST1", "UCIe 4.0 3.1", "with Multi_Protocol_Enable negotiated the Adapter does not send consecutive flits from the same protocol stack (flits from FDI, from the Retry buffer, after a pause); NOP flits (D2D Adapter protocol identifier) in between are allowed"),
        StackMsg => ("UC-ST2", "UCIe 4.0 3.1, 3.2.1.2, 7.1.2.3, Table 7-9", "{LinkMgmt.Adapter1.*} (Stack 1 link management) messages are sent only when Multi_Protocol_Enable was negotiated and Stack 1 is enabled"),
        StackRoute => ("UC-ST3", "UCIe 4.0 3.1; payload pattern defined here", "a payload flit carries the Stack Identifier of the stack whose Protocol Layer supplied it (the stub payload of stack 1 is the pattern of stack 0 xor 0x5a, defined here)"),
        // ---- SH: Sequence Number Handshake Phase ----------------------------------------------------------------------------
        ShpAlternate => ("UC-SH1", "UCIe 4.0 3.8, 10.2.8; PCIe Base 6.0 4.2.3.4.2.1.2", "in the Sequence Number Handshake Phase (every FDI Active entry with Retry) the flits of a module alternate: an Explicit Sequence Number Flit (payload or NOP), then an Ack or Nak Flit, starting with an Explicit flit (CONSECUTIVE_TX_EXPLICIT_SEQ_NUM_FLIT < 1)"),
        ShpNopSeq => ("UC-SH2", "PCIe Base 6.0 4.2.3.4.2.1.1, 4.2.3.4.2.1.2; UCIe 4.0 3.8", "a NOP Flit that is an Explicit Sequence Number Flit carries NEXT_TX_FLIT_SEQ_NUM - 1, which is 255 before the first payload flit (the initial value 1023 becomes 255 in UCIe)"),
        ShpTimeout => ("UC-SH3", "UCIe 4.0 3.8, 10.2.8", "the Sequence Number Handshake Phase is left (9 Explicit flits and 3 Ack flits with non-zero numbers sent after an Explicit flit was received) within 128 transmitted flits, else the Adapter stops and requests Retrain: no 129th flit"),
    }
}
