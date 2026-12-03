<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# USB Type-C / USB PD rule catalogue

Generated from the `usbpd::Rule` enum by `crates/usbpd/tests/catalogue.rs` (`USBPD_WRITE_CATALOGUE=1`); the test fails if this file and the enum disagree.
`ID` is stable. `Source` is `PD n` = USB Power Delivery R3.3 V1.0 section / table, `PD-ECN name` = an R3.2 V1.2 ECN folded into R3.3, `TC n` = USB Type-C R2.5, `TCPCI n` = USB Type-C Port Controller Interface R2 V1.3, or `defined here` (README.md section 3).
Every row has a negative test (`crates/usbpd/tests/negatives.rs`) that must report exactly that ID.

| ID | Name | Source | Rule |
|----|------|--------|------|
| UPD-C1 | PinDefined | TC 4.5.1, defined here (README 3) | a CC pin's termination controls are known (no X / Z) and at most one of Rp, Rd, Ra is asserted on a pin |
| UPD-C2 | SinkOnlyRd | TC 4.5.2.2.3, 4.5.2.2.4 | a port that is only a Sink never presents Rp, it terminates a CC pin with Rd or leaves it open |
| UPD-C3 | SourceOnlyRp | TC 4.5.2.2.7, 4.5.2.2.8, 4.5.2.2.9 | a port that is only a Source never presents Rd or Ra, it terminates a CC pin with Rp or leaves it open |
| UPD-C4 | DrpPeriod | TC Table 4-33 (tDRP) | a DRP that is not attached completes a Source to Sink and back advertisement every 50 .. 100 ms |
| UPD-C5 | DrpDuty | TC Table 4-33 (dcSRC.DRP) | a DRP advertises Source (Rp) 30 .. 70 % of the time of every tDRP period |
| UPD-C6 | RoleGap | TC Table 4-33 (tDRPTransition), Table 4-34 (tErrorRecovery), 4.5.2.2.2.1 | a port without any termination for longer than tDRPTransition (1 ms) stays that way for at least tErrorRecovery (25 ms, 240 ms after VCONN) |
| UPD-C7 | AttachDebounce | TC Table 4-34 (tCCDebounce), 4.5.2.2.8.2 | a Source applies VBUS no earlier than tCCDebounce (100 ms) after the Sink's Rd was first present on the connected CC pin |
| UPD-C8 | VbusOn | TC Table 4-32 (tVBUSON), Table 4-34 (tCCDebounce) | a Source supplies VBUS within tCCDebounce (200 ms) + tVBUSON (275 ms) after the Sink's Rd was first present (Rd present continuously, VBUS at vSafe0V) |
| UPD-C9 | VbusOff | TC Table 4-32 (tVBUSOFF), Table 4-34 (tSRCDisconnect), 4.5.2.2.9.2 | after the Sink's Rd is gone a Source removes VBUS to vSafe0V within tSRCDisconnect (20 ms) + tVBUSOFF (650 ms) |
| UPD-C10 | VconnOn | TC Table 4-32 (tVCONNON), 4.5.2.2.9.1 | a Source that supplies VCONN does so within tVCONNON (2 ms) of VBUS reaching vSafe5V |
| UPD-C11 | VconnPin | TC 4.5.2.2.9.1 | VCONN is supplied to the CC pin that is not connected through the cable, never to the connected CC pin |
| UPD-C12 | VconnOff | TC Table 4-32 (tVCONNOFF), 4.5.2.2.9.2 | a Source stops supplying VCONN within tSRCDisconnect (20 ms) + tVCONNOFF (35 ms) of the Sink's Rd being gone |
| UPD-C13 | NoVbusUnattached | TC 4.5.2.2.7.1, 4.5.2.2.8.1 | a Source does not drive VBUS while no Sink (Rd) is present on its connected CC pin |
| UPD-C14 | RaRaNoAttach | TC 4.5.2.2.8.2, revision history 2.3 (Audio Adapter Accessory Mode deprecated) | a Source that senses Ra on both CC pins does not attach and does not apply VBUS |
| UPD-C15 | PdUnattached | TC 4.5.2.6 Table 4-18, 4.5.2.2.4, 4.5.2.2.5, 4.5.2.2.9; PD 9.2.3.1, 9.2.4.1; attach bound defined here (README 3) | a port sends no USB PD frame (message, GoodCRC, Hard Reset or Cable Reset signalling) before it can be in Attached.SNK / Attached.SRC: not before the partner's complementary termination (Rp against Rd) has been on the connected CC pin for tCCDebounce (100 ms) and, for a Sink, VBUS is present, and not after that termination has been gone longer than tErrorRecovery (25 ms) |
| UPD-P1 | UiRange | PD Table 5.9 (tUnitInterval) | every unit interval of a transmission is 3.03 .. 3.70 us |
| UPD-P2 | BitRateDrift | PD Table 5.10 (pBitRate), 5.3.4 | the bit rate after the preamble differs from the average bit rate of the last 32 preamble bits by at most 0.25 % |
| UPD-P3 | Preamble | PD 5.3.1.1.1 | the preamble is 64 bits of alternating 0 and 1, starting with 0 and ending with 1, BMC encoded and not 4b5b encoded |
| UPD-P4 | BmcCoding | PD 5.3.1, 5.3.4 | every bit cell starts with a transition and a 1 has one more transition at mid cell |
| UPD-P5 | SymbolCode | PD Table 5.2, 5.3.2.3 | the header, data objects and CRC are 4b5b symbols of Table 5.2, K-codes appear only in the ordered set and as the EOP |
| UPD-P6 | OrderedSet | PD Tables 5.3, 5.4, 5.3.2.2 | the four K-codes after the preamble are one of the SOP*, Hard Reset or Cable Reset ordered sets |
| UPD-P7 | Crc32 | PD 5.3.1.1.4 | the CRC-32 of the payload (polynomial 04C11DB7h, initial FFFFFFFFh, complemented, residual C704DD7Bh) is correct |
| UPD-P8 | Eop | PD 5.3.1.1.5 | a message ends with exactly one EOP K-code, which is the last symbol of the transmission |
| UPD-P9 | ResetSignalling | PD 5.3.1.2, Table 5.4 | Hard Reset and Cable Reset signalling are the preamble and the four K-codes of Table 5.4 only, without payload, CRC or EOP |
| UPD-P10 | EndDrive | PD Table 5.10 (tEndDriveBMC) | the transmitter ceases to drive the line within tEndDriveBMC (23 us) after the end of the last bit |
| UPD-P11 | HoldLow | PD Table 5.10 (tHoldLowBMC) | after the final high-to-low transition the transmitter keeps driving for at least tHoldLowBMC (1 us) |
| UPD-P12 | InterFrameGap | PD Table 5.10 (tInterFrameGap), 5.3.4.9 | a transmission starts at least tInterFrameGap (25 us) after the end of the last bit of the previous frame on the bus |
| UPD-P13 | Collision | PD 5.2.2, 5.2.2.1 | a port does not start a transmission while the other port is driving the line (the bus is Idle only when no transition was seen) |
| UPD-L1 | GoodCrcTiming | PD 7.31.1 (tTransmit), Table 7.10 | the GoodCRC for a received message starts within tTransmit (195 us) of the end of the received message |
| UPD-L2 | GoodCrcMissing | PD 7.32.1.2, 6.3.1 | every message received with a good CRC and not a GoodCRC is acknowledged with a GoodCRC |
| UPD-L3 | GoodCrcId | PD 6.1.2, 6.3.1 | the MessageID of a GoodCRC is the MessageID of the message it acknowledges |
| UPD-L4 | GoodCrcForm | PD 6.1.3 | the GoodCRC of a message with Specification Revision 01b (Revision 2.0) has 01b in its own Specification Revision field |
| UPD-L5 | MessageIdSequence | PD 7.32.1.1 | a message that follows an acknowledged one carries the MessageID incremented by one (modulo 8), the first message after a reset carries 0 |
| UPD-L6 | RetrySameId | PD 7.32.1.1 | a retry of an unacknowledged message is the same message with the same MessageID |
| UPD-L7 | RetryTiming | PD 7.31.1, Table 7.10 (tReceive, tRetry), 7.32.1.1 | a retry starts after the CRCReceiveTimer tReceive (900 .. 1100 us) and within tRetry (195 us) of its expiry |
| UPD-L8 | RetryCount | PD 7.32.2, Table 7.12 (nRetryCount) | a message is retried at most nRetryCount (2) times |
| UPD-L9 | SoftResetId | PD 7.32.1.2 note, 6.3.13 | a Soft_Reset message and the Accept that answers it carry MessageID 0 |
| UPD-L10 | ResetCounters | PD 7.32.1.3 rule 1 | after Hard Reset signalling or a Soft_Reset both ports restart their MessageID counters at 0 |
| UPD-L11 | DuplicateDropped | PD 7.32.1.2 | a received message whose MessageID equals the stored one (a retry) is acknowledged with a GoodCRC but not processed again |
| UPD-L12 | HeaderRoles | PD Table 6.2 | the Port Power Role and Port Data Role bits of a message on SOP are the sender's present roles |
| UPD-L13 | RevisionField | PD 6.1.3, Table 6.1 | the Specification Revision a port uses is the lowest revision common to both ports and never above its own |
| UPD-L14 | ChunkSize | PD 6.5.1.1, Table 6.74 | every chunk of a chunked extended message except the last carries MaxExtendedMsgChunkLen (26) bytes, the last the remainder padded to a data object |
| UPD-L15 | ChunkSequence | PD 6.5.1, Table 6.57 | a chunk response carries the chunk number that was requested and the same message type, chunk numbers start at 0 and are at most 9 |
| UPD-L16 | ChunkRequestTiming | PD 7.31.15.2 (tChunkReceiverRequest) | the receiver of a chunk that needs another requests it within tChunkReceiverRequest (15 ms) of its GoodCRC |
| UPD-L17 | ChunkResponseTiming | PD 7.31.15.3 (tChunkReceiverResponse) | the sender answers a chunk request within tChunkReceiverResponse (15 ms) of its GoodCRC |
| UPD-L18 | UnchunkedLong | PD 6.5.1.1, Table 6.58, 7.32.2 | an extended message of more than MaxExtendedMsgLegacyLen (26) bytes is chunked unless both ports advertised unchunked support |
| UPD-L19 | SourceSinkTx | PD 7.2, 7.31.13.1 (tSinkTx), Table 5.1 | a Source starts an AMS only after presenting Rp = SinkTxNG (1.5 A) for at least tSinkTx (16 ms) |
| UPD-L20 | SinkAmsRp | PD 7.2, 7.31.13.1, Table 5.1 | a Sink starts an AMS only while Rp is SinkTxOK (3.0 A), or tSinkDelay (5 ms) has not yet elapsed after SinkTxNG was asserted |
| UPD-E1 | FirstSourceCap | PD 7.31.3.3 (tFirstSourceCap) | a Source sends its first Source_Capabilities within tFirstSourceCap (250 ms) of VBUS reaching vSafe5V |
| UPD-E2 | CapsContent | PD 6.4.1.1, 6.4.1.3, Tables 6.8 .. 6.17, Table 3-1, PD-ECN Disallow Source cap PPS APDO without AVS APDO, PD-ECN SPR Sink AVS deprecation | a Source_Capabilities message has 1 to 7 valid PDOs, the vSafe5V fixed PDO first, then fixed, battery, variable, AVS and PPS PDOs in increasing voltage order, no repeated voltage; a PPS APDO comes with the SPR AVS APDO, the SPR AVS APDO with the 15 V fixed PDO and with Maximum Current fields equal to those of the 15 V / 20 V fixed PDOs; Sink_Capabilities carry no SPR AVS APDO |
| UPD-E3 | CapsInterval | PD 7.31.3.1 (tTypeCSendSourceCap), Table 7.12 (nCapsCount) | a Source repeats Source_Capabilities every tTypeCSendSourceCap (100 .. 200 ms) while no GoodCRC arrives, at most nCapsCount (50) times |
| UPD-E4 | RequestResponse | PD 7.31.2 (tReceiverResponse) | a Source answers a Request with Accept, Reject or Wait within tReceiverResponse (15 ms) of its GoodCRC |
| UPD-E5 | RequestValid | PD 6.4.2, Tables 6.19 .. 6.22 | a Request names an existing object position and asks for no more than the PDO offers, with the deprecated Maximum Operating Current equal to the Operating Current |
| UPD-E6 | AcceptInvalid | PD 6.4.2, 7.9.2 | a Source rejects (never accepts) a Request that is not valid for the offered PDO |
| UPD-E7 | PsRdyTiming | PD Table 4.7 (tSrcTransition, tSrcTransReq) | after the GoodCRC of the Accept a Source sends PS_RDY no earlier than tSrcTransition (25 ms) and within tSrcTransReq (325 ms) |
| UPD-E8 | VoltageAtPsRdy | PD 7.9.3, 4.2.3 | when a Source sends PS_RDY VBUS is at the negotiated voltage (within 5 %) |
| UPD-E9 | RequestTiming | PD 7.31.2 (tSenderResponse), 7.9.2 | a Sink sends its Request within tSenderResponse (27 ms) of the GoodCRC of Source_Capabilities |
| UPD-E10 | PsTransitionTimeout | PD 7.31.5.1 (tPSTransition), 7.9.2 | a Sink that does not get PS_RDY within tPSTransition (450 .. 550 ms) of the Accept sends Hard Reset signalling |
| UPD-E11 | HardResetVbus | PD 4.4, 7.31.10.2 (tPSHardReset), Table 4.9 (tSafe0V) | after Hard Reset signalling a Source takes VBUS to vSafe0V starting tPSHardReset (25 .. 35 ms) after its last bit and reaching it within tSafe0V (650 ms) |
| UPD-E12 | HardResetRecover | PD 4.4, Table 4.7 (tSrcRecover, tSrcTurnOn) | after vSafe0V a Source waits tSrcRecover (at least 660 ms) and brings VBUS to vSafe5V within tSrcTurnOn (275 ms) |
| UPD-E13 | SoftResetAccept | PD 6.3.13, 7.7, 7.31.2 (tReceiverResponse) | the receiver of a Soft_Reset answers with Accept within tReceiverResponse (15 ms) of its GoodCRC |
| UPD-E14 | SwapResponse | PD 7.31.2 (tReceiverResponse), 6.3.9 .. 6.3.11 | DR_Swap, PR_Swap, VCONN_Swap and FR_Swap are answered with Accept, Reject, Wait or Not_Supported within tReceiverResponse (15 ms) |
| UPD-E15 | PrSwapOffTiming | PD 7.10, Table 4.7 (tSrcTransition, tSrcTransOff) | after the GoodCRC of the Accept of a PR_Swap the old Source sends PS_RDY no earlier than tSrcTransition (25 ms) and within tSrcTransOff (690 ms) |
| UPD-E16 | PrSwapVbusOff | PD 7.10, 4.5 | the old Source has stopped supplying VBUS when it sends PS_RDY in a power role swap |
| UPD-E17 | PrSwapVbusOn | PD 7.10 | the new Source applies VBUS only after the PS_RDY of the old Source |
| UPD-E18 | PrSwapOnTiming | PD 7.10, Table 4.7 (tSrcTransOn) | the new Source sends its PS_RDY with VBUS at vSafe5V within tSrcTransOn (280 ms) of the GoodCRC of the old Source's PS_RDY |
| UPD-E19 | SwapSourceStart | PD 7.31.7.1 (tSwapSourceStart), Table 7.10 | the new Source sends Source_Capabilities no earlier than tSwapSourceStart (20 ms) after the GoodCRC of its PS_RDY |
| UPD-E20 | VconnSwapMbb | PD 7.13, TC 4.5.2.2.9.1 | in a VCONN_Swap the new VCONN Source turns VCONN on before the old one turns it off (make before break) |
| UPD-E21 | VconnSwapTiming | PD 7.13, 7.31.12 (tVconnSourceOn, tVconnSourceOff) | the new VCONN Source sends PS_RDY with VCONN on within tVconnSourceOn (50 ms) of the Accept, the old one turns VCONN off within tVconnSourceOff (25 ms) of the PS_RDY |
| UPD-E22 | AmsRepeat | PD 7.4.5, 7.31.4.2 (tAMSRepeat), PD-ECN Standardize AMS Repetition | after Reject, Wait or Not_Supported the initiator does not repeat the same AMS (same message type and payload) for tAMSRepeat (100 ms) |
| UPD-E23 | NotSupported | PD 6.3.16, 7.4.4, Table 6.4, PD-ECN Negative AMS Acknowledgement | a message with a reserved type or one that is not supported is answered with Not_Supported (PD 3.x), within tReceiverResponse (15 ms) |
| UPD-E24 | EprEnterAck | PD 6.4.9, 7.30.1 (EPR Mode Entry AMS), PD-ECN Update EPR Entry Flow | the Source answers EPR_Mode Enter with Enter Acknowledged within tReceiverResponse (15 ms), then Enter Succeeded or Enter Failed, in that order |
| UPD-E25 | EprEnterTiming | PD Table 7.10 (tEnterEPR), 7.31.18.1 | Enter Succeeded or Enter Failed arrives within tEnterEPR (550 ms) of the GoodCRC of EPR_Mode Enter |
| UPD-E26 | EprCaps | PD 7.30.2, 7.31.3.3 | after Enter Succeeded the Source sends EPR_Source_Capabilities within tFirstSourceCap (250 ms), with seven SPR object positions followed by EPR PDOs |
| UPD-E27 | EprRequest | PD 6.4.8, 7.30.3 | in EPR Mode a Sink asks with EPR_Request (the RDO followed by a copy of the PDO), outside EPR Mode with Request |
| UPD-E28 | PrSwapStandby | PD 4.3.3, 4.3.1, Table 4.7 (tSrcTransition, tSrcSwapStdby) | after the GoodCRC of the Accept of a PR_Swap the old Source has discharged VBUS to vSafe0V (Swap Standby) within tSrcTransition (25 ms) + tSrcSwapStdby (650 ms) |
| UPD-E29 | PrSwapRpToRd | PD 4.3.3 | the old Source has changed its termination from Rp to Rd before it sends its PS_RDY in a power role swap |
| UPD-E30 | PsSourceOffTimeout | PD 7.31.5.2 (PSSourceOffTimer), Table 7.10 (tPSSourceOff 750 .. 920 ms, tInitiateErrorRecovery 15 ms) | an Initial Sink that does not receive the PS_RDY of the old Source (of the New Sink in a Fast Role Swap) within tPSSourceOff of the GoodCRC of the Accept of a PR_Swap (of the FR_Swap) enters ErrorRecovery (it removes its terminations) no earlier than 750 ms and within 920 ms + tInitiateErrorRecovery (15 ms) |
| UPD-E31 | PsSourceOnTimeout | PD 7.31.5.3 (PSSourceOnTimer), Table 7.10 (tPSSourceOn 390 .. 480 ms, tInitiateErrorRecovery 15 ms) | an old Source that does not receive the PS_RDY of the new Source within tPSSourceOn of the GoodCRC of its own PS_RDY enters ErrorRecovery no earlier than 390 ms and within 480 ms + tInitiateErrorRecovery (15 ms) |
| UPD-F1 | FrsSignal | PD 10.3, Table 10.2 (tFRSwapTx 60 .. 120 us) | the FRS signal of the Initial Source (CC driven low with no bit transition) lasts tFRSwapTx, 60 .. 120 us |
| UPD-F2 | FrsInit | PD 7.31.14.3, Table 10.2 (tFRSwapRx 50 us, tFRSwapInit 15 ms) | the Initial Sink ends its FR_Swap message no later than tFRSwapInit (15 ms) after it detected the FRS signal (detection: tFRSwapRx, 50 us, after the leading edge) |
| UPD-F3 | FrsVbus | PD 10.4.1, Table 10.2 (tSrcFRSwap 150 us) | the New Source supplies vSafe5V within tSrcFRSwap (150 us) of VBUS being at or below vSafe5V (max) after the FRS signal began |
| UPD-F4 | Frs5V | PD 7.31.14.1 (tFRSwap5V 15 ms), 10.3 | the New Sink starts its PS_RDY within tFRSwap5V (15 ms) of the later of the GoodCRC of the Accept and VBUS being at or below vSafe5V (max) |
| UPD-F5 | FrsRd | PD 10.3 step 14 | the New Sink asserts Rd before it sends its PS_RDY in a Fast Role Swap |
| UPD-F6 | FrsComplete | PD 7.31.14.2 (tFRSwapComplete 15 ms), 10.4.1 | the New Source starts its PS_RDY within tFRSwapComplete (15 ms) of the later of the GoodCRC of the New Sink's PS_RDY and itself sourcing vSafe5V |
| UPD-F7 | FrsRp | PD 10.4.1 step 12 | the New Source asserts Rp before it sends its PS_RDY in a Fast Role Swap |
| UPD-F8 | FrsResponse | PD 10.3 step 12, Table 10.1 (tFRSResponse 50 ms), tInitiateErrorRecovery | an Initial Source that sent the FRS signal and gets no FR_Swap message ending within tFRSResponse (50 ms) of the signal's leading edge enters ErrorRecovery (it removes its terminations) no earlier than 50 ms and within 50 ms + tInitiateErrorRecovery (15 ms) |
| UPD-F9 | FrsUnsolicited | PD 10.4.1, 7.31.14.3 | a port sends FR_Swap only after it detected the FRS signal of its partner |
| UPD-D1 | DataResetResponse | PD 6.3.14, 7.1.2, 7.31.2 (tReceiverResponse) | a Data_Reset message is answered with Accept (Not_Supported, Reject or Wait when the port does not take part) within tReceiverResponse (15 ms) |
| UPD-D2 | DataResetVconnZero | PD 4.6, Table 4.8 (tVCONNZero 125 ms) | the port that supplies VCONN turns it off within tVCONNZero (125 ms) of the GoodCRC of the Accept of a Data_Reset |
| UPD-D3 | DataResetVconnReapplied | PD 4.6, Table 4.8 (tVCONNReapplied 10 ms), PD-ECN Data Reset Vconn Power Cycling Timing | VCONN stays off for at least tVCONNReapplied (10 ms): measured from the drop when the DFP was the VCONN Source, from the GoodCRC of the UFP's PS_RDY otherwise |
| UPD-D4 | DataResetVconnCycle | PD 4.6, Table 4.8 (tVCONNPowerCycle 25 ms), PD-ECN Data Reset Vconn Power Cycling Timing | the DFP has VCONN back within tVCONNPowerCycle (25 ms) of the same starting point |
| UPD-D5 | DataResetPsRdy | PD 4.6, 7.1.2 step 3, 9.2.6.1.3 | the UFP sends PS_RDY in a Data Reset only after it turned its VCONN off, and only when the DFP is not the VCONN Source |
| UPD-D6 | DataResetComplete | PD 7.1.2 step 4 and 5, 7.31.9.2 (tDataReset 200 .. 250 ms) | the DFP sends Data_Reset_Complete no earlier than tDataReset (200 ms) and no later than 250 ms after the GoodCRC of the Accept |
| UPD-D7 | DataResetFailDfp | PD 7.31.9.3 (tDataResetFail 300 .. 400 ms), tInitiateErrorRecovery | a DFP that has not completed the Data Reset enters ErrorRecovery (it removes its terminations) no earlier than 300 ms and within 400 ms + tInitiateErrorRecovery (15 ms) of the GoodCRC of the Accept |
| UPD-D8 | DataResetFailUfp | PD 7.31.9.4 (tDataResetFailUFP 450 .. 550 ms), tInitiateErrorRecovery | a UFP that gets no Data_Reset_Complete enters ErrorRecovery no earlier than 450 ms and within 550 ms + tInitiateErrorRecovery (15 ms) of the GoodCRC of the Accept |
| UPD-K1 | PpsKeepAlive | PD 7.31.16.1 (SinkPPSPeriodicTimer), Table 7.10 (tPPSRequest 10 s) | a Sink in PPS Mode sends a Request no later than tPPSRequest (10 s) after the last traffic on the link (the timer restarts on every GoodCRC) |
| UPD-K2 | PpsTimeout | PD 7.31.16.2 (SourcePPSCommTimer), Table 7.10 (tPPSTimeout 12 .. 15 s, tSendHardReset 15 ms) | a Source in PPS Mode that sees no traffic for tPPSTimeout (at most 15 s) sends Hard Reset signalling within tSendHardReset (15 ms) |
| UPD-K3 | EprKeepAlive | PD 7.30.5, 7.31.18.2 (SinkEPRKeepAliveTimer), Table 7.10 (tSinkEPRKeepAlive 250 .. 500 ms) | a Sink in EPR Mode sends an EPR_KeepAlive 250 .. 500 ms after the last traffic on the link when it has sent nothing else |
| UPD-K4 | EprKeepAliveAck | PD 7.30.6, Table 6.72, 7.31.2 (tReceiverResponse) | a Source in EPR Mode answers an EPR_KeepAlive with an EPR_KeepAlive_Ack (Extended_Control type 4) within tReceiverResponse (15 ms) |
| UPD-K5 | EprSourceTimeout | PD 7.30.5, 7.31.18.3 (SourceEPRKeepAliveTimer), Table 7.10 (tSourceEPRKeepAlive 750 .. 1000 ms) | a Source in EPR Mode that sees no traffic for tSourceEPRKeepAlive (at most 1000 ms) sends Hard Reset signalling within tSendHardReset (15 ms) |
| UPD-A1 | AltSvidList | PD 8.6.2 (Discover SVIDs) | a Discover SVIDs ACK lists two SVIDs per VDO and ends with an SVID of 0000h in the last part of the last VDO (or a VDO of two 0000h), a message without the terminator conveys exactly 12 SVIDs, an empty list is a NAK |
| UPD-A2 | AltModeList | PD 8.6.3 (Discover Modes), Table 6.33 | a Discover Modes ACK carries one to six Mode VDOs (a Responder without Modes sends a NAK) |
| UPD-A3 | AltEnterPos | PD 8.6.4 (Enter Mode), 8.5.2 | an Enter Mode request names one object position 1 .. 6, the response (ACK, NAK or BUSY) carries the same object position |
| UPD-A4 | AltBusyRepeat | PD 7.31.11.4 (tVDMBusy 50 ms), PD-ECN Allow BUSY Response to Enter Mode Command | an Initiator repeats a Structured VDM request that was answered BUSY no earlier than tVDMBusy (50 ms) after the BUSY |
| UPD-A5 | AltExitResponse | PD 8.6.5 (Exit Mode) | a Responder answers Exit Mode of an active Alternate Mode with ACK and of any other with NAK, and never with BUSY |
| UPD-A6 | AltSvidCommand | PD 6.4.4.2, Table 6.33 (SVID specific commands 16 .. 31), 8.5.3 | a Responder answers an SVID-specific command (such as the DisplayPort Status Update and Configure) with ACK only while an Alternate Mode of that SVID is active, with NAK otherwise |
| UPD-X1 | CtvpdHostRp | TC 4.5.2.2.22.1, 4.5.2.2.23.1, 4.5.2.2.24.1 | the host-side CC pin of a CTVPD presents Rp 3.0 A (the ports isolated), the Charge-Through CC (passed through) or high impedance (CTDisabled.VPD), never Rd |
| UPD-X2 | CtvpdCtRd | TC 4.5.2.2.22.1, 4.5.2.2.23.1, Table 4-34 (tVPDCTDD 5 ms) | while the host-side and Charge-Through ports are isolated and VCONN is present both Charge-Through CC pins are terminated with Rd (5 ms are allowed after leaving CTAttached.VPD) |
| UPD-X3 | CtvpdAttach | TC 4.5.2.2.23.2, Table 4-34 (tCCDebounce 100 .. 200 ms) | a CTVPD passes the Charge-Through CC through no earlier than tCCDebounce (100 ms) after exactly one Charge-Through pin showed SNK.Rp and only with VBUS detected, and at the latest tCCDebounce max (200 ms) + tVPDDetach (10 ms) after both held |
| UPD-X4 | CtvpdSwitch | TC 4.5.2.2.24.1, Table 4-34 (tVPDDetach 10 ms) | entering CTAttached.VPD a CTVPD switches the Rp of the host port off before it passes the CC through, and the Rp removal, the CC pass-through, the Rd removal and the VBUS connection are complete within tVPDDetach (10 ms) |
| UPD-X5 | CtvpdDetach | TC 4.5.2.2.24.2, Table 4-34 (tVPDCTDD 30 us .. 5 ms) | when VBUS is below vSinkDisconnect and the passed-through CC is open a CTVPD is back in CTUnattached.VPD (Rp 3.0 A on the host CC, Rd on the Charge-Through pins) no earlier than 30 us and within 5 ms |
| UPD-X6 | CtvpdDisable | TC 4.5.2.2.25, Table 4-34 (tVPDDetach 10 ms, tVPDDisable 25 ms) | when VCONN is lost a CTVPD releases the host and Charge-Through CC pins and VBUS within tVPDDetach (10 ms, defined here) and keeps them released for tVPDDisable (25 ms) |
| UPD-X7 | BridgeCapability | Bridge 3.1, Table 3-1 | the Bridge Capability descriptor is 7 bytes of descriptor type 21h with bcdVersion 0100h, bit 0 of bmConnectorMask zero and the reserved bits 7..4 of bmAttributes zero |
| UPD-X8 | BridgeEndpoint | Bridge 3.1, Table 3-2 | the Notification endpoint descriptor has bLength 9, bmAttributes 03h (Interrupt), wMaxPacketSize 0040h and bInterval 04h |
| UPD-X9 | BridgeRequest | Bridge 3.2.1.1, Table 3-4 | a Send PPM Command Request has bmRequestType 00100001B, bRequest SEND_PPM_COMMAND, wValue 0, the upper byte of wIndex 0 and wLength equal to the number of data bytes |
| UPD-X10 | BridgeNotification | Bridge 3.2.1.2, Table 3-3, Table 3-5 | a PPM Notification is bNotificationType PPM_NOTIFICATION, three zero parameter bytes, then the CCI (4 bytes) and the data, at most the 64 bytes of the endpoint; a command response has a command it answers |
| UPD-X11 | BridgeBusy | Bridge 5.2.1 | a PPM that is processing a command completes a different command (not CANCEL or PPM_RESET) with a Request Error and does not execute it; it never does so without a command being processed |
| UPD-X12 | BridgeCancel | Bridge 5.2.2 | CANCEL after ACK_CC_CI, PPM_RESET or CANCEL is completed with a Request Error; otherwise the cancelled command gets no response and the Cancel Completed Indicator is sent |
| UPD-X13 | BridgeReset | Bridge 5.2.3, UCSI 6.5.5 | PPM_RESET disables all notifications and is answered (within 10 ms, defined here) with the Reset Completed response; no other notification follows until the Command Completed notification is enabled again |
| UPD-V1 | VdmResponseTime | PD 7.31.11.1 (tVDMReceiverResponse) | a responder answers a Structured VDM request within tVDMReceiverResponse (15 ms) of its GoodCRC |
| UPD-V2 | VdmHeader | PD Table 6.33 | a Structured VDM Header has VDM Type 1, version major 01b, a valid command, the object position zero for commands 1 .. 3 and 7 .. 15, never zero for Enter Mode, Exit Mode, Attention |
| UPD-V3 | VdmResponseType | PD Table 6.33, 8.3 | the response to a Structured VDM request is ACK, NAK or BUSY with the same SVID and command (an ACK to Discover Identity carries at least the ID Header, Cert Stat and Product VDO) |
| UPD-V4 | VdmVersion | PD 8.5.1, Table 6.33 | a responder uses the lower of its own and the initiator's Structured VDM version |
| UPD-V5 | VdmInitiator | PD 8.3, 8.6.5 | only a DFP initiates Discover Identity, Discover SVIDs, Discover Modes, Enter Mode and Exit Mode on SOP |
| UPD-V7 | CablePlugVconn | PD 6.1.3, 7.31.12 | only the port that is the VCONN Source sends messages on SOP' and SOP'' |
| UPD-B1 | BistDeprecated | PD Table 6.23, PD-ECN BIST Shared Test Mode Deprecation | a port does not send BIST Shared Test Mode Entry or Exit (modes 1001b and 1010b are deprecated) |
| UPD-B2 | BistInvalidIgnored | PD Table 6.23 | a BIST message with a deprecated or invalid mode is acknowledged with GoodCRC and otherwise ignored (no response message) |
| UPD-B3 | BistCarrierEntry | PD 7.31.6.1 (tBISTCarrierMode), 5.4.1 | after the GoodCRC of a BIST Carrier Mode message the port starts the continuous alternating 1 / 0 BMC carrier within tBISTCarrierMode (300 ms) |
| UPD-B4 | BistCarrierDuration | PD 7.31.6.2 (tBISTContMode) | the BIST carrier lasts 30 .. 60 ms and is not formatted as a packet |
| UPD-B5 | BistTestData | PD 6.4.3.1 | after a BIST Test Data message the port sends no message except GoodCRC until Hard Reset signalling |
| UPD-T1 | TcpciRegister | TCPCI Table 4-1 | the TCPM accesses only registers of the register map (Table 4-1) |
| UPD-T2 | TcpciReadOnly | TCPCI Table 4-1 (access column) | the TCPM does not write a register that is read only |
| UPD-T3 | TcpciCommand | TCPCI 4.4.8, Table 4-27 | the TCPM issues only the COMMAND codes of Table 4-27 and none that is invalid in the TCPC's present state (SinkVbus while sourcing, SourceVbusDefaultVoltage while sinking, SourceVbusNondefaultVoltage while sinking or not sourcing) |
| UPD-T4 | TcpciTxBuffer | TCPCI 4.4.16, Table 4-40 | the TRANSMIT_BUFFER write has I2C_WRITE_BYTE_COUNT equal to the bytes written, at most 30 (DEVICE_CAPABILITIES_2.LongMessage = 0), a whole message (2 bytes + 4 per data object), and TRANSMIT follows a written message |
| UPD-T5 | TcpciTransmit | TCPCI 4.4.15, Table 4-39 | the reserved bits B7..6 and B3 of TRANSMIT are zero |
| UPD-T6 | TcpciRoleControl | TCPCI 4.4.5.2, Table 4-16 | with ROLE_CONTROL.DRP set CC1 and CC2 are both Rp or both Rd |
| UPD-T7 | TcpciRxRead | TCPCI 4.4.14, Table 4-37 | the TCPM reads no more than READABLE_BYTE_COUNT bytes of the RECEIVE_BUFFER after the count |
