<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# USB4 Logical Layer rule catalogue

Generated from the `usb4_ll::Rule` enum by `crates/usb4-ll/tests/catalogue.rs` (`USB4LL_WRITE_CATALOGUE=1`); the test fails if this file and the enum disagree.
`ID` is stable. `Source` is `USB4 <section>` = USB4 Specification 2.0 (November 2025), `RT <section>` = USB4 Re-Timer Specification 2.0, or `defined here` (README.md section 8).
Every row has a negative test (`crates/usb4-ll/tests/neg*.rs`) that must report that ID.

| ID | Name | Source | Rule |
|----|------|--------|------|
| U4L-E1 | UnknownBits | defined here (README 1); USB4 4.3 | no pin of an active lane (kind other than electrical idle) and no sideband level is x or z |
| U4L-E2 | UnitKind | defined here (README 1) | a lane unit has a kind the generation in force allows: Gen 2 / Gen 3 blocks, chunks and the START_RS_FEC marker, Gen 4 Sets, LFPS; never a Gen 4 Set at Gen 2 / Gen 3 or the reverse |
| U4L-E3 | IllegalTrit | USB4 4.3.2.5; defined here (README 1) | a Gen 4 Set carries only the trits 0t, 1t and 2t (the encoding 11b is not a trit) |
| U4L-S1 | SbFraming | USB4 4.1.1.1 | every sideband Symbol is a start bit (0b), eight payload bits and a stop bit (1b) |
| U4L-S2 | SbBitTime | USB4 3.3 Table 3-32 (SBX_UI) | the sideband unit interval is 970 ns .. 1030 ns: every pulse is an integer number of UIs of that size |
| U4L-S3 | SbSymbolGap | USB4 4.1.1.2 (tSBInterSymbolGap), Table 4-73 | the gap between the stop bit of a Symbol and the start bit of the next Symbol of the same Transaction is at most 1 ms |
| U4L-S4 | SbComplement | USB4 4.1.1.2.1, 4.1.1.2.2 | the Complement LSE / CELSE Symbol of an LT / ELT Transaction is the bitwise complement of the LSE / ELSE Symbol |
| U4L-S5 | SbCrc | USB4 4.1.1.2.5, App. A.3 | the 16-bit CRC of an AT / RT Transaction covers the STX and Data Symbols (poly 8005h, init FFFFh, reflected) and the Transaction has data |
| U4L-S6 | SbStuffing | USB4 4.1.1.2.5, 4.1.1.2.6.4 | a Data or CRC Symbol equal to DLE (FEh) is preceded by an extra FEh; a Transaction ends with DLE ETX (40h); no Transaction exceeds 66 Data Symbols (5 Symbols for a Broadcast RT) |
| U4L-S7 | SbStx | USB4 Tables 4-7, 4-9, 4-13 | the STX Symbol fields: AT ReturnBounce 0, Recipient 1, Bounce 0, Responder 0; Broadcast RT Broadcast 1, Index 0, CmdNotResp 1; Addressed RT Broadcast 0 |
| U4L-S8 | SbLtFields | USB4 Tables 4-3, 4-5, 4.1.1.2.1 | LT: ELT bit 0, LSESymbol one of the defined values, LSELane 0 for LT_LRoff and 1 for LT_SwitchRx2Tx / LT_SwitchAck; ELT: only OpDone and Recovery |
| U4L-S9 | SbBroadcastParams | USB4 Tables 4-10, 4-11 | Broadcast RT parameters: reserved bits 0, TBT3-CompatibleSpeed 0, USB4 1, SelectedGen one of Gen 2 / Gen 3 / Gen 4, SSCAlwaysOn 0 for Gen 4 |
| U4L-S10 | SbCmdResponseTime | USB4 4.1.1.2.6.1, 4.1.1.2.6.2, Table 4-73 (tCmdResponse) | an AT / Addressed RT Command is answered within tCmdResponse (50 ms) |
| U4L-S11 | SbResponseFields | USB4 Tables 4-15, 4-16, 4-17 | an AT / RT Response echoes REG and WnR of its Command, a read returns LEN bytes with LEN no larger than requested or the register size, a write response carries one result code (00h / 01h) and LEN = register size or 0 |
| U4L-S12 | SbCmdExclusive | USB4 4.1.1.2.6, Table 4-73 (tATTimeout) | no new AT Command is sent while a Response is awaited; an unanswered Command is repeated no earlier than tATTimeout (100 ms) unless two Commands arrived from its target |
| U4L-S13 | SbCmdLength | USB4 Table 4-15 | a Command reads / writes at most 64 bytes and a write carries exactly LEN Data Symbols |
| U4L-I1 | InitUfpEarlyHigh | USB4 4.1.2.2, Table 4-73 (tConnectRx) | a Device Router drives SBTX high only after SBRX has been high for tConnectRx (25 us) |
| U4L-I2 | InitReadLinkConfig | USB4 4.1.2.3 | a Router reads the Link Configuration register (register 12) of its Link Partner in Phase 3 before it sends the Broadcast RT of Phase 4 |
| U4L-I3 | InitBroadcastInterval | USB4 4.1.2.4 step 2, Table 4-73 (tLaneParams) | Broadcast RT Transactions are sent every tLaneParams (1 ms .. 5 ms in Lane Initialization) |
| U4L-I4 | InitPhase4Gate | USB4 4.1.2.4 step 2, Table 4-73 (tLTPhase4) | a transmitter starts only after at least tLTPhase4 (25 ms) of Broadcast RT Transactions, at least two sent and one received |
| U4L-I5 | InitDecision | USB4 4.1.2.3 Table 4-30, 4.1.2.4 Tables 4-10, 4-11 | the Broadcast RT parameters (SelectedGen, RS-FEC, Lane Enabled, Enable3Tx / Enable3Rx) are the decision of Table 4-30 for the two Link Configuration registers |
| U4L-I6 | InitLtResume | USB4 4.1.2.4 step 3b | at Gen 2 / Gen 3 an LT_Resume Transaction with the lane number is sent for every lane that transmits, and for no other lane |
| U4L-I7 | InitLfpsHandshake | USB4 4.1.2.4 step 4, Table 4-73 (tStopLFPS1) | at Gen 4 Lane 0 sends LFPS and stops within tStopLFPS1 after it received LFPS and sent at least 16 LFPS cycles after that detection; no other lane transmits before the TS1 phase |
| U4L-I8 | InitPreData | USB4 3.4.1 Table 3-33 (tPreData), 4.1.2.4 step 4d | after the last LFPS cycle the transmitter is in electrical idle for tPreData (80 ns .. 120 ns) before the first Gen 4 TS1 |
| U4L-I9 | LfpsShape | USB4 3.4.1 Table 3-33 | an LFPS cycle has tPeriod 20 ns .. 80 ns and a duty cycle of 45 % .. 55 % |
| U4L-C1 | SyncHeader | USB4 4.3.1.2, 4.4.2 (ALE) | a Gen 2 Symbol starts with sync bits 01b (data) or 10b (Ordered Set), a Gen 3 Symbol with 0101b or 1010b |
| U4L-C2 | SlosContent | USB4 4.2.1.3.4.1 Tables 4-35 .. 4-38 | SLOS1 / SLOS2 carry the PRBS11 bit pattern of their tables, are never scrambled and are sent in their entirety (32 Symbols at Gen 2, 16 at Gen 3) |
| U4L-C3 | TsFields | USB4 4.2.1.3.4.2 Table 4-39 | TS1 / TS2: TSID 10 0110b / 01 1001b, SCR 00 1111 0010b, Lane Bonding Target and Target 2 equal and 000b / 001b, Lane Number equal to the lane, reserved bits 31:29 zero |
| U4L-C4 | OsContent | USB4 4.3.1.3 Tables 4-47 .. 4-56, 4-68, 4-69 | every other Ordered Set has the contents of its table (SCR 0F2h / 30Dh as defined) and no other Ordered Set value is sent (OSE) |
| U4L-C6 | FecBlock23 | USB4 4.3.1.6 | an RS-FEC block is a code word of RS(198,194): 12 Symbol payloads, 12 sync bits XORed with 333h and four redundancy bytes; the transmitter does not send blocks the decoder has to correct |
| U4L-C7 | FecStart23 | USB4 4.3.1.6.1 Table 4-58 | RS-FEC encoding starts after the START_RS_FEC bit sequence 0F0F0F0Fh, directly after the last SLOS2 and before the first TS1; RS-FEC is on at Gen 4 always and at Gen 2 / Gen 3 only when Phase 3 enabled it |
| U4L-C9 | Skip23 | USB4 4.4.3 Table 4-68 | no SKIP Ordered Set is sent in Training.LOCK1 or Training.LOCK2 |
| U4L-C10 | DeskewSend | USB4 4.4.4 Table 4-69, 4.4.1.1 | on a Symmetric Link the first thing after the last TS2 is the de-skew Ordered Set (once at Gen 2, twice at Gen 3) on both lanes in the same place, followed by Transport Layer bytes |
| U4L-C11 | StartOfData23 | USB4 4.4.1.1 | the first bytes after the last TS2 of a Gen 2 / Gen 3 link are an Idle Packet (this model's Transport Layer sends Idle Packets only, defined here), a Transport Layer header or an Ordered Set other than SLOS, TS1, TS2 |
| U4L-T1 | TrainLock1 | USB4 4.2.1.3.2.1 Table 4-32 transitions 1, 4, 5 | a lane sends at least two complete SLOS1 before it leaves Training.LOCK1 for LOCK2 |
| U4L-T2 | TrainLock2 | USB4 Table 4-32 transition 2 | a lane sends at least two complete SLOS2 before it sends its first TS1 |
| U4L-T3 | TrainTs1Count | USB4 Table 4-32 transition 3 | a lane sends at least 32 TS1 (Gen 2) / 16 TS1 (Gen 3) before its first TS2 |
| U4L-T4 | TrainTs2Count | USB4 Table 4-32 transition 6 | a lane sends at least 16 TS2 (Gen 2) / 8 TS2 (Gen 3) before it leaves Training.TS2 for CL0 |
| U4L-T5 | TrainOrder | USB4 Figure 4-11, Table 4-32 | the Training sub-states follow LOCK1, LOCK2, TS1, TS2, CL0: a lane that starts Training sends SLOS1 first; TS1 follows SLOS2; TS2 follows TS1 |
| U4L-D1 | TxSkew | USB4 Table 3-2, Table 3-22 (LANE_TO_LANE_SKEW), CTS TD 4.020 | the enabled transmitters of one Port start together and send their De-skew Ordered Sets / De-skew Block with a lane-to-lane skew of at most 26 ns |
| U4L-D2 | SpuriousTraining | USB4 4.2.1.4, 4.4.2 Table 4-67, 4.4.4 (CTS TD 4.043) | a Lane Adapter in CL0 goes to Training (Gen 2 / Gen 3) or a Port starts Gen 4 Link Recovery only for a defined cause: an SLOS or a Link error received, or a Connection Manager request; a skew within the 44 ns the receiver has to tolerate is no cause |
| U4L-D3 | TrainAbort | USB4 4.2.1.3.3, Table 4-73 (tTrainingAbort1, tTrainingAbort2) | a Port that does not reach CL0 disconnects (SBTX low for tDisconnectTx) no earlier than tTrainingAbort1 (1 s from CLd) / tTrainingAbort2 (100 ms otherwise) after Training began, and does disconnect (no later than 3/2 of it, defined here) |
| U4L-D4 | TrainTimeout | USB4 4.4.2 Table 4-67 (TE), Table 4-73 (tTrainingError) | a Gen 2 / Gen 3 Adapter that entered Training from CL0 / CL1 / CL2 and is not in CL0 tTrainingError (480 us .. 700 us) after sending its first SLOS1 goes back to Training.LOCK1 |
| U4L-G1 | Ts4Cursor | USB4 Tables 4-41 .. 4-44 (Cursor) | the Gen 4 Training Sequence header starts with Cursor 7E0h in PAM2 |
| U4L-G2 | Ts4Indication | USB4 Tables 4-41 .. 4-44 | the Indication of a Gen 4 TS is a defined value (TS1 1h / 2h, TS2 3h / 4h, TS3 5h / 6h, TS4 F0h) and the field after it is its bitwise complement |
| U4L-G3 | Ts4Counter | USB4 Tables 4-41 .. 4-44 (Counter) | the Counter of TS1 .. TS3 is 0Fh; the Counter of TS4 is followed by its bitwise complement |
| U4L-G4 | Ts4Pam2 | USB4 4.2.1.3.5 | the header of a Gen 4 TS uses PAM2 only (0t and 2t) |
| U4L-G5 | Ts4Body | USB4 4.2.1.3.5 Table 4-40, Table 4-66, Figure 4-15 | the TS body is PRBS11 (TS1, PAM2) / PRTS7 (TS2 .. TS4, PAM3) of the transmitter's seed, advancing 448 positions per Training Sequence and loaded at TS1 / TS2 entry |
| U4L-G6 | Ts4Order | USB4 4.2.1.3.2.2 Figure 4-12, Table 4-34 | Gen 4 Training goes TS1, TS2, TS3, TS4, CL0, with Indications 1h / 2h, 3h / 4h, 5h / 6h and only increasing |
| U4L-G7 | Ts4Count | USB4 Table 4-34 transitions 1 .. 3 | a transmitter sends at least 16 TS1 with Indication 2h, 16 TS2 with Indication 4h and 16 TS3 with Indication 6h before it leaves each sub-state |
| U4L-G8 | Ts4Seq | USB4 Table 4-44, 4.2.1.3.2.2 Table 4-33 | the TS4 Counter is 0h until tSSCActivated after SSC activation, then 1h, 2h, ... Fh one per TS4 on every enabled lane at once; CL0 starts after TS4 with Counter Fh |
| U4L-G9 | SscTiming | USB4 Table 4-33, Table 4-73 (tActivateSSC, tSSCActivated) | SSC is activated within tActivateSSC of the first trit of the first TS4 and the Counter stays 0h for tSSCActivated (2 us .. 5 us) after activation |
| U4L-G10 | DeskewBlock4 | USB4 4.4.1.2, 4.4.4 Table 4-70 | the first RS-FEC block after TS4(Fh) is the De-skew Block: DESKEW.0 .. DESKEW.17 per transmitter then DESKEW.17 |
| U4L-G11 | FecBlock4 | USB4 4.3.2.3, 4.3.2.4 | a Gen 4 RS-FEC block is a code word of RS(504,480) over GF(2^11), distributed Set by Set over the active transmitters; the transmitter does not send blocks the decoder has to correct |
| U4L-G12 | ControlSym4 | USB4 4.3.2.5 step 4, 4.3.2.6, App. F | a control Symbol is one of the Symbols of Table F-1 (trits 6:4 = 111t); every Ordered Set of a block is four identical control Symbols |
| U4L-G13 | Scrambling4 | USB4 4.3.2.7, 4.3.2.8 Table 4-66 | Gen 4 CL0 traffic is scrambled (PRTS19 and PRBS11 of the transmitter's seed) and pre-coded from the first trit after TS4(Fh) |
| U4L-L1 | ClReqBackToBack | USB4 4.2.1.6.1.2 | a requesting Adapter sends CL1_REQ / CL2_REQ back to back until a response Ordered Set arrives; CL2_REQ only when no CL2 objection, CL1_REQ otherwise |
| U4L-L2 | ClAckCount | USB4 4.2.1.6.1.2 | a responding Adapter sends CL2_ACK / CL1_ACK 375 times, CL0s_ACK and CL_NACK 16 times, back to back |
| U4L-L3 | ClOffCount | USB4 4.2.1.6.1.2 | after a CLx_ACK the requester sends 375 CL_OFF back to back and then shuts its transmitter down |
| U4L-L4 | ClRequestTime | USB4 4.2.1.6.1.2, Table 4-73 (tCLxRequest) | the first CLx_ACK / CL_NACK is sent within tCLxRequest (14 us Host Router, 2 us Device Router) of the request |
| U4L-L5 | ClResponseTime | USB4 4.2.1.6.1.2, Table 4-73 (tCLxResponse) | the first CL_OFF is sent within tCLxResponse (800 ns) of the ACK |
| U4L-L6 | ClTxOff | USB4 4.2.1.6.1.2, Table 4-73 (tTxOff) | the transmitter is in electrical idle within tTxOff (100 ns Gen 2 / Gen 3, 150 ns Gen 4) after the last CL_OFF / ACK |
| U4L-L7 | ClRetry | USB4 4.2.1.6.1.2, Table 4-73 (tCLxRetry) | after a CL_NACK no new request for tCLxRetry (1.5 us) |
| U4L-L9 | ClLfpsExit | USB4 4.2.1.6.5, Table 4-73 (tLFPSDuration, tPreData) | a Gen 2 / Gen 3 exit LFPS burst has at least 16 cycles from the initiator and at least 5 cycles (at most tLFPSDuration) as a response |
| U4L-R1 | RecoveryTiming | USB4 4.4.7, Table 4-73 (tRecoveryResponse, tRecoveryTxOff) | after the first ELT_Recovery the other Port sends its ELT_Recovery within tRecoveryResponse (200 us, measured to the first bit) and each Port turns its transmitters off within tRecoveryTxOff (150 us) of the last bit of the partner's ELT_Recovery |
| U4L-R2 | RecoveryAbort | USB4 4.4.7, Table 4-73 (tRecoveryAbort) | a Port whose Link is not in CL0 tRecoveryAbort (10 ms) after it sent ELT_Recovery drives SBTX low (Disconnect) |
| U4L-R3 | RecoveryGen | USB4 4.4.7 | ELT_Recovery is sent only on a Gen 4 Link in CL0 (Gen 4 Link Recovery is not applicable to Gen 2 / Gen 3 Links) |
| U4L-R4 | RecoveryRxErr | USB4 4.4.7, 4.4.2 Table 4-67 (RDE, DBE, OSE), Table 4-73 (tRecoveryRxErr) | a Port that detects an uncorrectable RS-FEC block at Gen 4 initiates a Gen 4 Link Recovery and sends the last bit of its ELT_Recovery within tRecoveryRxErr (150 us) of the error |
| U4L-R5 | RecoveryTlPause | USB4 4.4.7, Equation 4-12 (tRecoveryTLPause = PENDING_HP_TIMER - 7 us, 13 us) | the Port that starts a Gen 4 Link Recovery because of an error stops scheduling Transport Layer Packets other than Idle Packets within tRecoveryTLPause (13 us) of the initiation |
| U4L-H1 | Cl4OffCount | USB4 4.2.1.6.2.2, 4.3.2.6.1 | a Gen 4 CLx entry sends 126 CL_OFF Ordered Sets with Index 0t and a CLx State of 1t or 2t, the same on every active transmitter, before the transmitter goes off |
| U4L-H2 | Cl4TxOff | USB4 4.2.1.6.2.2, Table 4-73 (tTxOff) | every Gen 4 transmitter is in electrical idle within tTxOff (150 ns) after its last CL_OFF Ordered Set |
| U4L-H3 | Cl4OffIndex | USB4 4.2.1.6.2.2, 4.3.2.6.1 | with N Re-timers on the Link a Gen 4 CLx entry sends, after the 126 CL_OFF with Index 0t, 126 CL_OFF with Index 1t, 2t .. Nt in this order, each run with the same CLx State |
| U4L-H4 | Cl4LfpsEnable | USB4 4.2.1.6.2.2, Table 4-73 (tEnterLFPS1) | a Port whose transmitters went off for a CLx state enables LFPS transmission tEnterLFPS1 (400 ns .. 500 ns) after shutting down Lane 0, never earlier |
| U4L-H5 | Cl0sExitOs | USB4 4.2.1.6.5.1.2 steps 1, 3 .. 5 (CL0s Phase, Table 4-64) | the CL0s (RX) Port answers a CL0s exit with 24 CL0s_EXIT Ordered Sets at the beginning of an RS-FEC block per phase, in the order 00t (LFPS), 01t (TS1 with 2h), 02t (TS2 with 4h), 10t (TS3 with 5h), each only after the event it answers |
| U4L-H6 | Cl0sExitTime | USB4 4.2.1.6.5.1.2, Table 4-73 (tTrainingTransition, tWarmUpCL0s), CTS TD 4.104 steps 13 .. 22 | the first CL0s_EXIT of a phase is sent within tTrainingTransition (7 us Host Router, 1 us Device Router) of the event it answers, Phase 01t within tWarmUpCL0s (50 us) + tTrainingTransition |
| U4L-H7 | ClxLfpsStop | USB4 4.2.1.6.5.1.2 step 1, 4.2.1.6.5.4 step 1, Table 4-73 (tStopLFPS2) | the LFPS of a CLx / CL0s exit stops when 16 cycles were sent after the partner's LFPS was detected (CL0s exit: 16 cycles and CL0s_EXIT 00t received) and no later than tStopLFPS2 (2 us) after |
| U4L-H8 | ClxWarmUp | USB4 4.2.1.6.5.4 step 1, Table 4-73 (tWarmUpCL1, tWarmUpCL2) | the Port that exits CL1 / CL2 because it detected LFPS sends its first LFPS within tWarmUpCL1 (21 us) / tWarmUpCL2 (250 us) of the first LFPS cycle it received |
| U4L-H9 | Cl0sTxTrain | USB4 4.2.1.6.5.1.2 steps 3 .. 8 | the Port that exits CL0s sends TS1 with Indication 2h, TS2 with 4h only after CL0s_EXIT 01t, TS3 with 5h after 02t, TS4 with Counter 0 after 10t, each within tTrainingTransition of the Ordered Set |
| U4L-H10 | ExitTimeout | USB4 4.2.1.6.5.1.2, 4.2.1.6.5.4, 4.4.2 Table 4-67 (TE), Table 4-73 (tTrainingError, tTrainingAbort2) | a Port whose Gen 4 CLx exit has not reached CL0 tTrainingError (480 us .. 700 us) after the exit started initiates a Gen 4 Link Recovery (Enable Gen 4 Link Recovery = 1) or disconnects after tTrainingAbort2 (= 0); neither earlier nor, by 3/2 of the minimum (defined here), later |
| U4L-A1 | AsymUnbond | USB4 4.2.2.5.2 step 2, 4.2.2.6.1 step 2 (UNBOND Ordered Set) | an asymmetric transition starts with an RS-FEC block of 120 UNBOND Ordered Sets and 6 Redundancy Sets; every block after it is distributed over one lane less |
| U4L-A2 | AsymClOff | USB4 4.2.2.5.2 step 3, 4.2.2.6.1 step 3 | the switching transmitter then sends CL_OFF with the CLx State 1t (the run of 126, and one run per Re-timer, is checked by U4L-H1, U4L-H3, U4L-H2) and goes off |
| U4L-A3 | AsymSwitch | USB4 4.2.2.5, Table 4-73 (tSwitchAck) | LT_SwitchRx2Tx follows the CL_OFF run of the switching lane; the partner answers with LT_SwitchAck no earlier than tSwitchAck (1 ms) and no later than 10 ms after it |
| U4L-A4 | AsymNewTx | USB4 4.2.2.5.1 step 4, Table 4-73 (tActivateNewTx) | the first LFPS cycle of the new transmitter is tActivateNewTx (1 ms) or more after the LT_SwitchAck Transaction was sent |
| U4L-A5 | AsymDeskew | USB4 4.2.2.5.1 steps 11 .. 13, 4.4.4 | after TS4 with Counter Fh the new transmitter sends the De-skew Block on all transmitters at a block start, with the new lane carrying its share |
| U4L-A6 | AsymReg12 | USB4 Table 4-20 Asymmetric Decision (ECN Updating Sideband Register 12 on Asymmetric Transitions) | after an asymmetric transition Link Configuration register 12 reports Asymmetric Decision (Tx) / (Rx) from the Negotiated Link Width, not from Lane Initialization |
| U4L-A7 | AsymAbort | USB4 4.2.2.5, 4.2.2.5.1 (tTrainingAbort1) | a transition that has not delivered its De-skew Block tTrainingAbort1 (1 s) after the UNBOND Ordered Set ends in a Disconnect, never earlier |
| U4L-K2 | RxcAbort | USB4 8.3 SET_RX_COMPLIANCE | after SET_RX_COMPLIANCE the Port is in RX Compliance mode and the transition from Training to CLd on the timeouts of 4.2.1.3.3 is disabled until SBRX has been low for tDisconnectRx |
| U4L-K3 | RxcData | USB4 8.3 SET_RX_COMPLIANCE, Table 8-68 | the Completion Data of a Gen 4 Link has the Receiver State 000b, 001b or 010b in bits 3:0 and zero in bits 31:4; a Gen 2 or Gen 3 Link has no Completion Data |
| U4L-K4 | RxcState | USB4 Table 4-34 transitions 1 .. 2, Table 8-68 (order defined here) | Receiver State 001b (ready for PAM3) follows an operation and 010b (ready for SSC activation) follows the operation with Transmitter State 010b or 011b |
| U4L-K5 | RxcLfps | USB4 8.3 SET_RX_COMPLIANCE | a Gen 4 Port that received SET_RX_COMPLIANCE enables its receivers without the LFPS handshake: it sends no LFPS |
| U4L-X3 | RtLaneLatency | Re-Timer Specification 2.0, 1.1 / 3.1 (tLatency2, tLatency3, tLatency4), Table 4-6 | an on-board Re-timer Channel transmits a bit within tLatency (50 ns Gen 2, 30 ns Gen 3 and Gen 4) after receiving it |
| U4L-X4 | RtLaneForward | Re-Timer Specification 2.0, 4.2.3.2 | in the Forwarding state a Re-timer Channel forwards traffic from its receiver to its transmitter and neither modifies the logical level of a bit or trit nor adds nor discards any |
| U4L-X5 | RtLaneTxOff | Re-Timer Specification 2.0, 4.2.4.1.2 step 1, Table 4-6 (tRtTxOff) | on the Gen 4 CL_OFF Ordered Set with the Index the Router gave to the Re-timer, the Re-timer shuts its transmitters down 50 .. 150 ns after forwarding the first trit of the first such Ordered Set |
| U4L-X1 | RetimerIndex | Re-Timer Specification 2.0, 4.1.1.4.1 | a Re-timer forwards a Broadcast RT Transaction to its other USB4 Port with the Index field incremented by one and the parameters unchanged, and stores the incremented Index for the receiving Port |
| U4L-X2 | RetimerAddressed | Re-Timer Specification 2.0, 4.1.1.4.2 | an Addressed RT Command with Index 0 or the Index of the receiving Port is answered and not forwarded; any other Index is forwarded unchanged without a response; a Response with Index 0 is consumed, any other is forwarded |
| U4L-K1 | CompPattern | USB4 8.3.2.2.1 Table 8-66 | after SET_TX_COMPLIANCE the transmitter sends the pattern the Pattern field names (PRBS31 / 15 / 9 / 7, SQ2 / 4 / 32 / 128, PRBS11, PRTS7, PRTS19, STAIRS112, SQ224): every value obeys the recurrence / period of the pattern |
