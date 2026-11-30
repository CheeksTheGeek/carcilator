<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# PCIe 6.0 Flit Mode rule catalogue

Generated from `pcie_flit::check::Rule` by `crates/pcie-flit/tests/catalogue.rs` (`PFLIT_WRITE_CATALOGUE=1`); the test fails if this file and
the enum disagree. `ID` is stable. `Source` cites the PCI Express Base Specification Revision 6.0 (section, table, page); `defined here`
marks a number or a reading the specification leaves open. Every row has a negative scenario in `crates/pcie-flit/tests/negatives.rs`
that must report exactly that ID. Families: TL = Transaction Layer TLP grammar and header content, PL = TLP placement in flits,
DL = Data Link Layer flits / sequence numbers / replay, FC = flow control, LP = L0p, NG = Flit Mode bring-up.

| ID | Name | Source | Rule |
|----|------|--------|------|
| TL-01 | ReservedType | 2.2.1.2 Table 2-5 pp.123-130 | a transmitter uses a Reserved Type[7:0] encoding (the table rows marked Reserved) |
| TL-02 | PayloadLength | 2.2.1.2 grammar p.122, Table 2-5 Data Payload column, Table 2-4 | the data payload has a DW count other than Length (1024 for Length 0), or a payload follows a Type that carries none |
| TL-03 | NopReservedFields | 2.2.1.2 p.122 (all fields other than Type are Reserved for NOP), 2.2.2 (Reserved fields) | a NOP TLP has a non-zero byte after its Type byte |
| TL-04 | IoNeedsOhcA2 | 2.2.5.2 p.152 | an I/O request has no OHC-A2 |
| TL-05 | CfgNeedsOhcA3 | 2.2.5.2 p.152, 2.2.7.2 p.168 | a Configuration request has no OHC-A3 |
| TL-06 | CplNeedsOhcA5 | 2.2.9.2 p.199 | a Completion with a status other than Successful or with Lower Address[1:0] other than 00b has no OHC-A5 |
| TL-07 | IoCfgShape | 2.2.7.2 Figures 2-41, 2-42 p.169 | an I/O or Configuration request does not have TC = 0 and Length = 1 |
| TL-08 | BeFirstZero | 2.2.5.1 p.150 (kept by 2.2.5.2) | a Memory request of more than 1 DW has First DW BE = 0000b |
| TL-09 | BeLastLen1 | 2.2.5.1 p.150 (kept by 2.2.5.2) | a Memory request of 1 DW has Last DW BE other than 0000b |
| TL-10 | BeLastZero | 2.2.5.1 p.150 (kept by 2.2.5.2) | a Memory request of more than 1 DW has Last DW BE = 0000b |
| TL-11 | BeNotContiguous | 2.2.5.1 p.151 | a Memory request that is not a QW-aligned 2 DW request and is longer than 1 DW enables non-contiguous bytes |
| TL-12 | OhcBHvReserved | 2.2.1.2 OHC-B p.133 | OHC-B Hints Valid is the Reserved value 10b |
| TL-13 | OhcBReservedBits | 2.2.1.2 OHC-B p.133 | OHC-B carries non-zero Reserved content (PH / ST bits that HV says are not valid) |
| TL-14 | OhcBWrongType | 2.2.1.2 p.133 (OHC-B only for Memory Address Routed Requests) | OHC-B on a TLP that is not a Memory request |
| TL-15 | IdeNeedsMacTrailer | 2.2.1.2 TS encodings p.131, p.133 | a TLP with OHC-C indicating IDE (Sub-Stream other than 0111b) has TS other than 101b / 110b |
| TL-16 | OhcCReservedNonIde | 2.2.1.2 Segment Rules p.134 | OHC-C on a non-IDE TLP has non-zero Stream ID, PR_Sent_Counter, K or T |
| TL-17 | IdeCplRsv | 2.2.1.2 p.134 | an IDE Completion has the RSV bit Set |
| TL-18 | IdeReqNeedsSegment | 2.2.1.2 Segment Rules p.135 | an IDE Request other than a Configuration Request has the RSV bit Clear |
| TL-19 | PasidReservedWhenInvalid | 2.2.1.2 OHC-A1 / OHC-A4 p.132 | ER or PMR is Set while PV is Clear |
| TL-20 | NwOnlyTranslation | 2.2.1.2 OHC-A1 p.132 | the NW flag is Set on a TLP that is not a Translation Request (Memory Read with AT = 01b) |
| TL-21 | DsvClearSegment | 2.2.1.2 Segment Rules p.135, 2.2.8 p.172 | a Destination Segment other than 00h with DSV Clear |
| TL-22 | RootPortCfgDsv | 2.2.1.2 Segment Rules p.135 | a Configuration request from a Root Port has no OHC-A3 with DSV Set |
| TL-23 | OhcEOrder | 2.2.11 p.204 | OHC-E is not populated in order from the first DW (an entry follows a No Entry DW) |
| TL-24 | OhcENotSmallest | 2.2.11 p.204 | a larger OHC-E than needed is used (E2 with one entry, E4 with two or fewer) |
| TL-25 | OhcEReservedCode | 2.2.11 p.204 | OHC-E byte 0 bits 7:4 hold a Reserved code (0010b..1111b) |
| TL-26 | EcrcMismatch | 2.7.1 pp.253-254 | TS = 001b but the trailer is not the ECRC of the TLP |
| TL-27 | IntxTc0 | 2.2.8.1 p.173 | an Assert_INTx / Deassert_INTx message does not use TC0 |
| TL-28 | MalformedTlpBytes | 2.2.1.2 grammar p.122, 2.2.10.1 p.199 | raw TLP bytes do not decode (prefix without a header, truncated, size mismatch) |
| PL-01 | TooManyTlpsInHalf | 4.2.3.4.1 p.357 | more than 8 non-NOP TLPs, partial ones included, in a flit half |
| PL-02 | NopRunShort | 4.2.3.4.1 p.357 | a NOP run stopped before the next 4 DW aligned boundary or the flit boundary |
| PL-03 | SuffixAfterNop | 2.2.1.2 Table 2-5 p.128 | a Local Suffix directly follows a NOP |
| PL-04 | TlpAfterStatus | 4.2.3.4.1 p.357 | a TLP follows the TLP that Flit_Status nullified or poisoned in the same flit; only NOP TLPs may |
| DL-01 | IdleFlitContent | 4.2.3.4.2 Table 4-16 p.360 | an IDLE flit does not carry NOP TLPs in all 236 bytes and a NOP2 DLLP |
| DL-02 | NopFlitTlBytes | 4.2.3.4.2 Table 4-16 p.360 | a NOP flit carries a portion of a non-NOP TLP |
| DL-03 | PayloadFlitNeedsTlp | 4.2.3.4.2 Table 4-16 p.360 | a Payload flit carries no portion of a non-NOP TLP |
| DL-04 | PayloadSeqZero | 4.2.3.4.2 Table 4-16 p.360, 4.2.3.4.2.1 Flit Sequence Number Rules p.366 | a Payload flit with Replay Command 00b has Flit Sequence Number 0 |
| DL-05 | NopExplicitSeq | 4.2.3.4.2 Table 4-16, 4.2.3.4.2.1 p.366 | an Explicit Sequence Number NOP flit does not carry NEXT_TX_FLIT_SEQ_NUM - 1 (1023 before any payload flit) |
| DL-06 | ReservedFlitUsage | 4.2.3.4.2 Table 4-17 p.360 | a transmitter uses a Reserved Flit Usage |
| DL-07 | ReservedFlitStatus | 4.2.3.4.2 Table 4-19 p.362 | a transmitter uses the Reserved Flit_Status 11b |
| DL-08 | PriorPayloadBit | 4.2.3.4.2 Table 4-17 p.360 | Prior Flit was Payload does not reflect whether the previous flit transmitted was a Payload flit |
| DL-09 | SeqGap | 4.2.3.4.2.1 Flit Sequence Number Rules p.366 | a new Payload flit does not carry the next sequence number (1023 rolls over to 1) |
| DL-10 | ReplayStart | 4.2.3.4.2.1.2 Flit Replay Transmit Rules p.370 | a replay does not begin on an Explicit Sequence Number flit that follows a non-explicit flit |
| DL-11 | HandshakeRhythm | 4.2.3.4.2.1.2 Flit Replay Command Rules p.369 | in the Sequence Number Handshake Phase the transmitter did not alternate three Explicit Sequence Number flits and one Ack / Nak flit |
| DL-12 | ExplicitRunLength | 4.2.3.4.2.1.3 p.370 | in the Normal Flit Exchange Phase an Explicit Sequence Number run was not exactly three flits (up to six after a replay timeout reset) |
| DL-13 | NakRunLength | 4.2.3.4.2.1.3 p.370 | a Nak was sent fewer than three consecutive times |
| DL-14 | AckBeyondSent | 4.2.3.4.2.1.4 p.372 | an Ack / Nak acknowledges a flit that the partner has not sent |
| DL-15 | TlpBeforeFcInit | 3.4.1 p.270, 4.2.3.4.2.1.2 p.369 | a Payload flit was sent before the Port received all six InitFC1 DLLPs of VC0 |
| DL-16 | IdleAfterNonIdle | 4.2.3.4.2 p.359 | an IDLE flit follows a non-IDLE flit while the Link is in L0 |
| DL-17 | NewFlitDuringReplay | 4.2.3.4.2.1 REPLAY_IN_PROGRESS Rules p.367 | a new Payload flit was sent while a replay was in progress |
| DL-18 | ReplayOrder | 4.2.3.4.2.1.7 Rule 0 p.380 | replayed flits are not in consecutive increasing sequence order |
| DL-19 | ReplayTlBytes | 4.2.3.4.2.1 Transmitter Rules p.366 | a replayed flit carries TLP bytes different from the original transmission |
| DL-20 | ReplayStatus | 3.6.2.3 p.300, 4.2.3.4.2.1 p.367 | a replayed flit carries a Flit_Status different from the original |
| DL-21 | MaxUnacked | 4.2.3.4.2.1 MAX_UNACKNOWLEDGED_FLITS p.367 | a new Payload flit was sent with more than MAX_UNACKNOWLEDGED_FLITS flits outstanding |
| DL-22 | ReservedDllpType | 3.5 Table 3-4 p.279, 3.6.2.3 p.300 | a transmitter sent a Reserved or Non-Flit Mode DLLP type |
| FC-01 | InitFcOrder | 3.4.1 p.271 | the InitFC DLLPs of a VC were not sent in the order dedicated P, NP, Cpl, shared P, NP, Cpl |
| FC-02 | InitFcInterval | 3.4.1 pp.271, 273 (34 us) | an InitFC DLLP of a VC was not repeated within 34 us |
| FC-03 | AdvEncoding | 3.4.1 Table 3-2 p.271-272 | the credit advertisement of a VC breaks Table 3-2 (value 0 with a finite scale, Merged outside shared Completions, scale 00b with credits, infinite shared with finite dedicated) |
| FC-04 | ZeroSharedVc0 | 3.4.1 Table 3-2 note 7 p.272 | Zero shared credits advertised for Posted or Non-Posted on VC0 |
| FC-05 | UpdateInfiniteNonZero | 2.6.1 p.240 | an UpdateFC / Optimized_Update_FC carries non-zero credit fields for a credit type advertised as infinite |
| FC-06 | UpdateScaleMismatch | 2.6.1 p.240 | the HdrScale / DataScale of an UpdateFC differs from the one advertised at initialisation |
| FC-07 | CreditLimitRegress | 2.6.1.1 CREDIT_LIMIT p.244 | an UpdateFC moves a credit limit backwards (credits withdrawn) |
| FC-08 | UpdateInterval | 4.2.3.4.2 p.362 | no UpdateFC DLLP for a VC within 10 us |
| FC-09 | TxGateShared | 2.6.1.1 Equations 2-7, 2-8 p.245 | a TLP without the Dedicated prefix was sent although the shared credits did not permit it |
| FC-10 | TxGateDedicated | 2.6.1.1 Equations 2-10, 2-11 pp.245-246 | a TLP marked as using dedicated credits was sent although the dedicated credits did not permit it |
| LP-01 | L0pResponseLate | 4.2.6.7 p.446 | an L0p Ack / Nak was sent later than 1 us after the request (plus the link latency) |
| LP-02 | L0pEarlyRerequest | 4.2.6.7 p.446 | a new L0p request was sent before the previous one was answered or 2 us elapsed |
| LP-03 | L0pSpacing | 4.2.6.7 p.447 | a new L0p request was sent less than 1 us after the last resize completed |
| LP-04 | L0pDownsizeHwDisable | 4.2.6.7 p.446 | a down-size L0p request was sent while Hardware Autonomous Width Disable is set |
| LP-05 | L0pNakPriority | 4.2.6.7 p.446 | a high priority L0p request was Nak'ed |
| LP-06 | L0pNakNotDownsize | 4.2.6.7 p.446 | an L0p request that is not for a lower width than the current width was Nak'ed |
| LP-07 | L0pArbitration | 4.2.6.7 p.446 | the Port that lost the arbitration of simultaneous L0p requests did not Ack the winner |
| LP-08 | L0pRespPayload | 4.2.6.7 Table 4-44 p.448 | the Response Payload of an L0p Ack / Nak differs from the width of the request |
| LP-09 | L0pWidthIllegal | 4.2.6.7 p.445, Table 4-44 | an L0p request for a reserved width, a width above the configured width or the current width |
| LP-10 | L0pResponseWithoutRequest | 4.2.6.7 p.446 | an L0p Ack / Nak without an outstanding request |
| LP-11 | L0pReservedEncoding | 4.2.6.7.1 Table 4-44 p.449 | a transmitter sent a Link Management DLLP with a reserved Link Mgmt Type, L0p.Cmd or width |
| LP-12 | L0pNotNegotiated | 4.2.6.7 p.445 | an L0p DLLP was sent although L0p was not negotiated (Flit Mode and the L0p capability bits) |
| NG-01 | FeatureInterval | 3.3 p.269 (34 us) | no Data Link Feature DLLP within 34 us while in DL_Feature |
| NG-02 | ScaledFcClearInFm | 3.3 Table 3-1 p.269 | Scaled Flow Control is Clear in the Feature Supported field of a Flit Mode Port |
| NG-03 | FeatureAckPremature | 3.3 p.269 | Feature Ack was Set before a Data Link Feature DLLP was received |
| NG-04 | FeatureSupportedChanged | 3.3 p.269 | the Feature Supported field changed while in DL_Feature |
