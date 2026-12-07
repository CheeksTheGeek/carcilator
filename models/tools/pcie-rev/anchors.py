# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Per-rule evidence of docs/ref/pcie-versions.md (consumed by gen.py).

Every rule that has Base Specification text has its own entry here: `rx`, a regex that matches the rule's OWN normative sentence (not the first
mention of its feature) in the revision that introduces the rule and in no earlier revision. gen.py stores the matched sentence as the rule's
quote and the regex as its `anchor`, and fails when two rules end up on one sentence (or one regex) unless the spec sentence genuinely covers
both and they are listed together in SHARED, with the reason.

An entry may also carry (overriding the group assignment of spec.py): `intro` / `eff` (the per-rule reading of the revision), `chg` (the
rule's own change entries: (revision, what, regex[, "removed"])), `note`, `explicit` (clause per revision), `clause_waive`.
"""

A = {}
SHARED = []   # (ids, reason)


def a(rid, rx, **kw):
    assert rid not in A, rid
    A[rid] = dict(rx=rx, **kw)


def feature(ids, rx, why, **kw):
    """PIPE / interface-guide rules without a Base sentence of their own: `rx` matches the Base text that first mentions the feature."""
    for i in ids:
        a(i, None, feature=rx, why=why, **kw)


def amend(rid, **kw):
    A[rid].update(kw)


def shared(ids, rx, why, **kw):
    for i in ids:
        a(i, rx, **kw)
    SHARED.append((tuple(ids), why))


# ==============================================================================================================================
# Lane checker (specphy): 128b/130b framing, Ordered Sets, tokens
# ==============================================================================================================================
a("PHY-SYNC-01", r"There are two valid Sync Header encodings: 10b and 01b")
a("PHY-SYNC-02", r"All Lanes of a multi-Lane Link must transmit Blocks with the same Sync Header simultaneously")
a("PHY-BLK-01", r"the Transmitter sends one EIEOS followed by one SDS Ordered Set on all configured Lanes")
a("PHY-BLK-02", r"Following the final EIEOS, an SDS Ordered Set is transmitted to help the receiver perform de-skew")
a("PHY-BLK-03", r"A Data Stream starts with the first Symbol of the Data Block that follows an SDS Ordered Set")
a("PHY-EDS-01", r"To end a Data Stream:\W+Transmit an EDS Token in the last DW of the current Data Block")
a("PHY-EDS-02", r"Receiving a Data Block on any Lane when the previous block contained an EDS Token is a")
a("PHY-EDS-03", r"since it must be transmitted in the last DW of a Block")
a("PHY-TOK-01", r"A Frame CRC or Frame Parity mismatch is a Framing Error")
a("PHY-TOK-02", r"The IDL Token must be transmitted on all Lanes when not transmitting a TLP, DLLP, or other Framing Token")
a("PHY-TOK-03", r"If the TLP is nullified, an EDB Token must be transmitted immediately following the TLP")
a("PHY-TOK-04", r"The TLP Length field is the total amount of information transferred")
a("PHY-OS-01", r"the 130 bits of the Electrical Idle Exit Ordered Set \(EIEOS\) are a unique bit pattern")
a("PHY-OS-02", r"An Ordered Set Block contains a Sync Header followed by one Ordered Set")
a("PHY-OS-03", r"Table 4-8: Electrical Idle Ordered Set \(EIOS\) for 8\.0 GT/s and Above Data Rates Symbol Numbers Value Description 0-15 66h EIOS Identifier and Payload")
a("PHY-SDS-01", r"SDS Ordered Set \(for 8\.0 GT/s and Above Data Rate\) Symbol Number Value Description 0 E1")
a("PHY-SKP-01", r"0 through \(4\*N - 1\) AAh SKP Symbol")
a("PHY-SKP-02", r"Bit\[6:0\] = LFSR\[22:16\]")
a("PHY-SKP-03", r"The Data Parity bit in Table 4-15 is the even parity of the payload of all the Data Blocks")
a("PHY-SKP-04", r"A SKP Ordered Set must be scheduled for transmission at an interval between 370 to 375 blocks")
a("PHY-TS-01", r"This bit is the even parity of all bits of Symbols 6, 7, and 8 and bits 6:0 of Symbol 9")
a("PHY-TS-02", r"a valid DC Balance Symbol of DFh or 20h before de-scrambling for Symbol 14")
a("PHY-TS-03", r"clear the Reject Coefficient Values bit to 0b")
a("PHY-TS-05", r"Bit 7 . Retimer Equalization Extend")
a("PHY-EQ-01", r"the Phase information is transmitted using the Equalization Control \(EC\) field in the TS1 Ordered Sets")
a("PHY-SDS-02", r"sends one Control SKP Ordered Set followed immediately by one SDS")
a("PHY-WID-01", r"supports x1, x2, x4, x8, x12, x16, and x32 Lane widths")
a("PHY-LBK-01", r"Loopback is entered whenever two consecutive TS1 or TS2 ordered-sets are received with the loopback bit set")
a("PHY-LBK-02", r"The loopback master must transmit 16 consecutive TS1 Ordered Sets with the Data Rate field")
a("PHY-LBK-03", r"The loopback master sends an EIOS for components that support only the 2\.5 GT/s data rate and eight consecutive sets of EIOSs")
a("PHY-LBK-04", r"The loopback slave must send an EIOS and immediately go to Electrical Idle for 2 ms")
a("PHY-LBK-05", r"If the highest common data rate is 32\.0 GT/s, the equalization_done_32GT_data_rate variable is 0b, and the equalization procedure is to be executed, the 16 consecutive TS1 Ordered Sets transmitted on the Lane under test prior to the data rate change to the highest common data rate must have the bits listed below as follows:.{0,6}The Enhanced Link Behavior Control bits must be set to 01b")
a("PHY-LBK-06", r"If Loopback\.Entry was entered from Recovery\.Equalization, the EC field of the transmitted TS1 Ordered Sets must be set to 00b")
a("PHY-LBK-07", r"A Loopback Slave that entered Loopback\.Active from Recovery\.Equalization must transmit")
a("PHY-LBK-08", r"not under test if the transmit_modified_compliance_pattern_in_loopback variable is set to 1b")
a("PHY-TS-04", r"Bit 6 Transmitter Precoding on")
a("PHY-EI-01", r"Before a transmitter enters Electrical Idle, it must send the Electrical Idle ordered-set")
a("PHY-SKP-05", r"The rules for generating and checking the Margin CRC and Margin Parity are described in Section 4\.2\.1\.3")
a("PHY-SKP-06", r"K28\.0 SKP Skip Used for compensating for different bit rates")
a("PHY-SKP-07", r"The skip ordered-set shall be scheduled for insertion at an interval between 1180 and 1538 Symbol Times")
a("PHY-SKP-08", r"Scheduled SKIP ordered-sets shall be transmitted if a packet or ordered-set is not already in progress")
a("PHY-CMP-01", r"One block with a Sync Header of 01b followed by a 128-bit unscrambled payload of 64 1\W+s")
a("PHY-CMP-02", r"P: Indicates the 4-bit encoding of the Transmitter preset being used")
a("PHY-CMP-03", r"The compliance pattern consists of the following repeating sequence of 36 Blocks")
a("PHY-CMP-04", r"The payload in each Data Block is the output of the scrambler in that Lane")
a("PHY-CMP-05", r"255 sets of the following sequence")
a("PHY-CMP-06", r"The jitter measurement pattern consists of repeating the following Block")
a("PHY-CMP-07", r"The compliance pattern consists of the sequence of 8b/10b symbols K28\.5, D21\.5, K28\.5, and D10\.2 repeating")
a("PHY-CMP-08", r"The Modified Compliance Pattern consists of the same basic Compliance Pattern sequence")
a("PHY-RT-01", r"Assert Bit 4 . Retimer Present in 2\.5 GT/s data rate")
a("PHY-RT-02", r"Retimer Equalization Extend bit is always set to 0b when transmitted by an Upstream Port or Downstream Port")
a("PHY-RT-04", r"must also receive the eight consecutive TS2 Ordered Sets with identical Retimer Present \(Symbol 5 bit 4\) when the data rate is 2\.5 GT/s")

# ---- 64.0 GT/s (1b/1b): Flit Mode PHY rules of the lane checker (Base 6.0)
a("PHY6-OS-01", r"Voltage level 0 for 32 UI")
a("PHY6-SKP-01", r"A Control SKP Ordered Set must immediately follow the SDS Ordered Set sequence marking the start of the Data Stream")
a("PHY6-SKP-02", r"Ordered Set insertion interval once Data Stream starts in terms of")
a("PHY6-SKP-03", r"Only Control SKP Ordered Sets are transmitted in 1b/1b Encoding")
a("PHY6-SKP-04", r"The Payload Type and Parity fields are replicated four times, spaced more than 16 bits apart")
a("PHY6-SKP-05", r"Else: \{ Even Parity of LFSR\[22:0\], LFSR\[22:0\] \}")
a("PHY6-SKP-06", r"Parity Port sets this bit with Port Parity")
a("PHY6-FLT-01", r"A valid Flit is one that passes the CRC check after performing the FEC correction")
a("PHY6-FLT-02", r"FEC Uncorrectable Error in Flit . When set to 1b indicates either a CRC mismatch or one of the three FEC")
a("PHY6-DLP-01", r"An IDLE Flit uses the sequence number of 0 along with the appropriate Replay Command \(00b\)")
a("PHY6-TS-01", r"TS0, TS1 and TS2 Ordered Sets consist of the first 8 symbols of the Ordered Set being replicated in the second 8 symbols")
a("PHY6-TS-02", r"transmit the even byte parity of Symbols 0-6 \(pre-scrambling\) in Symbols 7 and 15 with scrambling")
a("PHY6-TS-03", r"All Symbols in TS0 are NRZ-based")
a("PHY6-TS-04", r"1 0111b 2\.5, 5\.0, 8\.0, 16\.0, 32\.0, and 64\.0 GT/s supported")
a("PHY6-TS-05", r"1100b Assert Loopback and Compliance Receive bits")
a("PHY6-TS-06", r"As a Receiver in Recovery\.Idle, this Byte is only used to check for PAD \(F7h\)")
a("PHY6-EQ-01", r"8\.0 GT/s or higher data rates, the Phase information is transmitted using the Equalization Control \(EC\) field in the TS0 or TS1 Ordered Sets")
a("PHY6-EQ-02", r"Equalization Control \(EC\) 00b Phase 0 \(used during Phase 0 & 1\)")
a("PHY6-EI-01", r"When using 1b/1b encoding, an EIOS is an Ordered Set block")
a("PHY6-CMP-01", r"The Compliance Pattern consists of the following repeating sequence of 137 Blocks")
a("PHY6-CMP-02", r"The High Swing Toggle Pattern minimizes the breakout channel ISI impact")
a("PHY6-L0P-01", r"the Lanes that are being turned off will send an EIOSQ instead")
a("PHY6-L0P-02", r"When the Link is in L0p, at least one Lane in each direction must be active")
a("PHY6-L0P-03", r"The Lanes that sent an EIOSQ go to Electrical Idle after the EIOSQ is sent")
a("PHY6-L0P-04", r"any Lane that goes to electrical idle must be in electrical idle for a minimum time of TTX-IDLE-MIN")
a("PHY6-L0P-05", r"Transmit TS1 Ordered Sets meeting the requirements for TS1 Ordered Sets in")
a("PHY6-L0P-06", r"an SDS Ordered Set must be transmitted on all the Lanes that will be activated \(not in those that are already active\)")
a("PHY6-L0P-07", r"The non-requesting Port waits for detection of Electrical Idle exit on the lanes to be activated")
a("PHY6-L0P-08", r"If eight consecutive TS1 or TS2 Ordered sets are received on all Lanes that are to be activated")
a("PHY6-L0P-09", r"After receiving eight consecutive TS2 Ordered Sets and sending at least 16 TS2 Ordered sets")
a("PHY6-L0P-10", r"Else If the Link will enter a low-power state, an EIOSQ must be transmitted on all the active Lanes")
a("PHY6-L0P-11", r"Table 4-33 Electrical Idle Ordered Set \(EIOS\)")
shared(["PHY6-OS-02", "PHY6-L0P-12"], r"In 1b/1b encoding, the Transmitter must send two back to back SDS when the conditions to send an SDS are met",
       "one sentence defines the 64.0 GT/s SDS (OS-02: its form) and its use on a lane being activated (L0P-12: the same SDS, nothing else added)")

# ---- Retimers (Base 4.0): LTSSM (retltssm) and forwarding (retfwd)
shared(["PHY-RT-03", "PHY-RTF-06"], r"If the Retimer supports 16\.0 GT/s, then when operating at 2\.5 GT/s,\s+the Retimer must set the Two Retimers Present bit",
       "one sentence of the Ordered Set modification rules gives both the lane-level rule (a Retimer's TS2 at 2.5 GT/s: Two Retimers Present only together with Retimer Present) and the forwarding rule")
a("PHY-RTX-01", r"with the EC field equal to 10b, when using 128b/130b encoding, then the Retimer enters Execution mode Equalization")
a("PHY-RTX-02", r"set to 1b when the Upstream Pseudo Port state is Phase 2 Active")
a("PHY-RTX-03", r"the next state is Phase 3 when the Downstream Pseudo Port has completed Phase 3 Active")
a("PHY-RTX-04", r"The transmitter switches to Forwarding mode when the Upstream Pseudo Port exits Phase 3")
a("PHY-RTX-05", r"Else, next state is Force Timeout after a timeout of 22 ms with a tolerance of -0 ms and \+1\.0 ms")
a("PHY-RTX-06", r"is transmitted by both Pseudo Ports at the current data rate for a minimum of 1\.0 ms")
a("PHY-RTX-07", r"the Transmitters on all Lanes of the opposite Pseudo Port send an EIOSQ and are then placed in Electrical Idle")
a("PHY-RTX-08", r"The Transmitters of both Pseudo Ports must be in Electrical Idle for at least 6 .s, before forwarding data")
a("PHY-RTX-09", r"the RT_next_data_rate is set to the RT_error_data_rate, and the RT_error_data_rate is set to 2\.5 GT/s")
a("PHY-RTX-10", r"The other Pseudo Port that is not the loopback slave, places its Transmitter in Electrical Idle, and ignores any data on its Receivers")
a("PHY-RTX-11", r"Maintain the Transmitter in Electrical Idle\W+Set the data rate to 2\.5 GT/s")
a("PHY-RTX-12", r"then the Retimer enters Execution mode Slave Loopback")
a("PHY-RTX-13", r"determines there are no Receivers attached on any Lanes")
a("PHY-RTX-14", r"except that the Setting is not set to Setting #1")
a("PHY-RTX-15", r"If the Transmitter is transmitting at a rate other than 2\.5 GT/s the Transmitter sends eight consecutive EIOS")
a("PHY-RTX-16", r"the Retimer must ensure that at least 16 TS1 Ordered Sets and at most 64 TS1 Ordered Sets are transmitted between the last EIEOS")
a("PHY-RTX-17", r"the Retimer must ensure a Transmitter does not send two SKP Ordered Sets in a row")
a("PHY-RTX-18", r"Else after a 48 ms timeout, the RT_next_data_rate is set to 2\.5 GT/s")
a("PHY-RTX-19", r"each consecutive entry into CompLoadBoard advances the pattern")
a("PHY-RTX-20", r"the Lane\(s\) where Electrical Idle exit was detected on Pseudo Port B")
a("PHY-RTX-21", r"followed by a period of Electrical Idle, for less than 5 ms")
a("PHY-RTF-01", r"The Retimer shall not modify any fields except those specifically allowed/required for modification in this specification")
a("PHY-RTF-02", r"FS: the Retimer shall overwrite the FS field in TS1 Ordered Sets transmitted in both directions")
a("PHY-RTF-03", r"Transmitter Preset: the Retimer shall overwrite the Transmitter Preset field in TS1 Ordered Sets")
a("PHY-RTF-04", r"The Retimer must set the Data Rate Supported bits of the Data Rate Identifier Symbol consistent with the data rates advertised")
a("PHY-RTF-05", r"Retimer Present: When operating at 2\.5 GT/s, the Retimer must set the Retimer Present bit of all forwarded TS2 and EQ TS2 Ordered Sets to 1b")
a("PHY-RTF-07", r"the Loopback bit must be cleared to 0b when forwarding training sets")
a("PHY-RTF-08", r"the Retimer must set the Enhanced Link Behavior Control bits of all forwarded TS1, TS2, EQ TS1 and EQ TS2")
a("PHY-RTF-09", r"Parity: the Retimer shall overwrite the Parity bit of forwarded TS1 Ordered Sets")
a("PHY-RTF-10", r"The Retimer is permitted to adjust the length of SKP Ordered Sets transmitted in both directions")
a("PHY-RTF-11", r"overwrite the 8\.0 GT/s Transmitter Preset field in EQ TS2 Ordered Sets in the Downstream direction")
a("PHY-RTF-12", r"If an EIOS is received on a Lane, then the EIOSQ is forwarded on that Lane and only that Lane places its Transmitter in Electrical Idle")
a("PHY-RTF-13", r"The Retimer must modify the First Retimer Data Parity, or the Second Retimer Data Parity, of the Control SKP Ordered Set")
a("PHY-RTF-14", r"Forwarded Symbols must always be de-skewed when more than one Lane is forwarding Symbols")
a("PHY-RTF-15", r"Retimer latency shall be less than the following limit, when not operating in SRIS",
  chg=[("5.0", "a 32.0 GT/s row (256 Symbol Times) is added", r"Maximum Latency 32 32 64 128 256"),
       ("6.0", "a 64.0 GT/s row (512 Symbol Times) is added", r"Maximum Latency 32 32 64 128 256 512")])
a("PHY-RTF-16", r"Retimer latency must be less than the following limit for the current supported Max_Payload_Size, with SRIS",
  chg=[("5.0", "a 32.0 GT/s column is added to the SRIS table", r"Retimer Latency Limit SRIS.{0,2}\(Symbol times\) Max_Payload_Size 2\.5 GT/s 5\.0 GT/s 8\.0 GT/s 16\.0 GT/s 32\.0 GT/s 128 Bytes"),
       ("6.0", "a 64.0 GT/s column is added to the SRIS table", r"Retimer Latency Limit SRIS.{0,2}\(Symbol times\) Max_Payload_Size 2\.5 GT/s 5\.0 GT/s 8\.0 GT/s 16\.0 GT/s 32\.0 GT/s 64\.0 GT/s 128 Bytes")])


# ==============================================================================================================================
# Flit Mode checker (pcie-flit): TL, PL, DL, FC, LP, NG
# ==============================================================================================================================
a("TL-01", r"TLP Header Base with size indicated by Type\[7:0\] field")
a("TL-02", r"TLP data payload of 0 to 1024 ?DW")
a("TL-03", r"All header fields other than the Type field are Reserved for NOP TLPs")
a("TL-04", r"OHC-A2 IO Requests Y")
a("TL-05", r"Configuration Requests must include OHC-A3")
a("TL-06", r"When OHC-A5 is not present it is implied that the Completion Status is Successful")
a("TL-07", r"For IO Requests, the rules for the formation and processing of Header Fields are the same as in Non-Flit Mode")
a("TL-12", r"10b: Reserved\W+11b: PH")
a("TL-13", r"PH\[1:0\], ST\[15:0\] not valid . fields Reserved")
a("TL-14", r"OHC-B must be included with the appropriate PH, ST, AMA and AV values")
a("TL-15", r"In FM, indicates a TLP that includes OHC-C but is not an IDE TLP")
a("TL-16", r"the Sub-Stream\[3:0\] field must be 0111b, and the Stream ID, PR_Sent_Counter, K and T fields/bits are Reserved")
a("TL-17", r"For IDE Completion TLPs, the Requester Segment field is Reserved and the RSV bit must be Clear")
a("TL-18", r"In Flit Mode, IDE Requests .{0,30}other than Configuration Requests must include Requester Segment in OHC-C")
a("TL-19", r"When OHC-A1 is present, the PASID, PMR and ER fields are valid if and only if the PV bit is Set")
a("TL-20", r"The NW bit is No Write \(NW\), for Translation Requests only")
a("TL-21", r"The Destination Segment Valid \(DSV\) bit, when Set, indicates that the Destination Segment field is valid")
a("TL-22", r"All Configuration Requests transmitted by a Root Port in Flit Mode")
a("TL-23", r"OHC-E must be populated in order, starting with the first DW")
a("TL-24", r"Transmitters must use the smallest possible OHC-E and avoid unnecessary No Entry DWs")
a("TL-25", r"0010b-1111b - Reserved - Receivers must handle as No Entry")
a("TL-26", r"a Transaction Layer end-to-? ?end 32-bit CRC \(ECRC\) can be placed in the TLP Digest field at the end of a TLP")
a("TL-27", r"All Assert_INTx and Deassert_INTx interrupts Requests must use TC0")
a("TL-28", r"In Flit Mode, TLP Prefix types are determined using the Type\[7:0\] field")
a("PL-01", r"The following rules apply for the non-NOP TLPs in each Flit half")
a("PL-02", r"NOP TLPs must be scheduled till the next 4DW aligned boundary within the Flit or the Flit boundary, whichever is earlier")
a("PL-03", r"Suffixes are defined as a placeholder for future use")
a("PL-04", r"A TLP that gets nullified through the Flit_Status field in the DLP Bytes described below is ignored by the Receiver")
a("DL-01", r"IDLE NOP TLPs across all 236 Bytes All 0s")
a("DL-02", r"NOP Flit NOP TLPs across all 236 Bytes Flit Usage = 00b")
a("DL-03", r"Payload A portion of at least one non-NOP Flit Usage = 01b")
a("DL-05", r"Flit Sequence Number 56 = NEXT_TX_FLIT_SEQ_NUM - 1 if Replay Command is 00b")
a("DL-07", r"Receivers are permitted to check for the following Flit errors:\W+Reserved value of Flit Usage\W+Reserved encoding of Flit_Status field in a Flit_Marker")
a("DL-08", r"Prior Flit was DLP0: 0b Prior flit was a NOP Flit or IDLE Flit")
a("DL-09", r"After the Transmitter applies the Replay Command to a Payload Flit with an implicit Flit Sequence Number")
a("DL-10", r"The Transmitter must only begin replaying Flits from the TX Retry Buffer when sending an Explicit Sequence Number Flit")
a("DL-11", r"The Transmitter alternates between sending three consecutive Explicit Sequence Number Flit and one Ack Flit or Nak Flit while in this phase")
a("DL-12", r"Exactly three consecutive Explicit Sequence Number Flits must be sent unless either of the following are true")
a("DL-13", r"CONSECUTIVE_TX_NAK_FLITS 3-bit unsigned counter which tracks how many consecutive Nak Flits have been sent by the Transmitter")
a("DL-14", r"If \(N - ACKD_FLIT_SEQ_NUM\) mod 1023 > 0")
a("DL-15", r"In Flit Mode, transmit the following six InitFC1 DLLPs for VCx in the following relative order")
a("DL-17", r"REPLAY_IN_PROGRESS is cleared if either of the following conditions are true")
a("DL-18", r"The Transmitter may send up to six consecutive Explicit Sequence Number Flits if the CONSECUTIVE_TX_EXPLICIT_SEQ_NUM_FLITS counter")
a("DL-19", r"When a Flit is replayed, the DLP information is likely to be different from the original value")
a("DL-20", r"each of those Flits must also be poisoned or nullified through Flit_Status")
a("DL-21", r"If \(NEXT_TX_FLIT_SEQ_NUM - ACKD_FLIT_SEQ_NUM\) mod 1023 > MAX_UNACKNOWLEDGED_FLITS")
a("DL-22", r"The defined encodings are shown in . Table 3-4")
a("FC-01", r"In Flit Mode, transmit the following six InitFC2 DLLPs for VCx in the following relative order")
a("FC-02", r"The three \(or six\) InitFC1 DLLPs must be transmitted at least once every 34 .s")
a("FC-03", r"In Flit Mode infinite is indicated with Scale Factor 00b HdrCredits 00h")
a("FC-04", r"When only a single VC is supported, there is a single .shared. credit pool and VC0 is initialized with zero dedicated credits")
a("FC-05", r"If UpdateFC DLLPs or Optimized_Update_FCs are sent, the credit value fields must be Clear and must be ignored by the Receiver")
a("FC-06", r"If Scaled Flow Control is activated, the HdrScale and DataScale fields in the UpdateFCs must match the values advertised during initialization", intro="4.0", eff="6.0",
  explicit={"r40": "2.6.1", "r50": "2.6.1"}, note="the sentence is Base 4.0 text (Scaled Flow Control, UpdateFC DLLPs); the Flit checker applies it in Flit Mode, which exists from 6.0")
a("FC-07", r"On receipt of an UpdateFC releasing shared credit from VC\[i\]")
a("FC-08", r"Update FCPs or Optimized_Update_FCs for each enabled type of non-infinite FC credit must be scheduled for transmission at least once every 30 .s")
a("FC-09", r"Shared Flow Control Usage Limit Enable is Clear and, for each type of information in the TLP,.{0,4}Equation 2-8 is satisfied")
a("FC-10", r"In Flit Mode, the TLP is transmitted with a Flit Mode Local TLP Prefix with the Dedicated Flow Control bit Set")
a("LP-01", r"A Port must respond to an L0p request within 1 .s of receiving a valid Flit with the request")
a("LP-02", r"has not received a response within 2 .s of issuing the request")
a("LP-03", r"At least 1 .s has elapsed after the last link width resizing has completed")
a("LP-04", r"Must not request any down-size")
a("LP-05", r"The Link partner must Ack priority L0p Requests if it is not requesting an L0p width change")
a("LP-06", r"A Port is permitted to Nak an L0p Request for a lower width than the current width if L0p\.Priority is not set")
a("LP-07", r"The Port that does not win must Ack the request to the winning Port through the proper L0p response")
a("LP-08", r"L0p Request Ack Response Payload - Reflects the value of L0p Link Width of the corresponding command")
a("LP-09", r"The Link Mgmt Type field is 00h, the L0p\.Cmd field contains L0p Request and the L0p Link Width field contains a reserved value")
a("LP-10", r"If the requesting Port did not receive an Ack for the L0p request, but sees the Link Partner sending the EIOSQ")
a("LP-11", r"Reserved if Link Mgmt Type is other than 00h")
a("LP-12", r"If the Link is operating in Flit Mode and this bit is Set, this Port is permitted to send L0p Request DLLPs")
a("NG-01", r"While in DL_Feature, at least one Data Link Feature DLLP has been received with the Feature Ack bit Set")
a("NG-02", r"Must be Set if Flit Mode is enabled")
a("NG-03", r"The Feature Ack bit is set to indicate that the transmitting Port has received a Data Link Feature DLLP")
a("NG-04", r"Remote Data Link Feature Supported Valid . This bit RO indicates that the Port has received a Data Link Feature DLLP in state DL_Feature")

shared(["PHY6-DLP-02", "DL-04"], r"Flit Sequence Number != 00b if Replay Command is 00b",
       "the Payload Flit row of Table 4-16 states the sequence-number rule once; the lane checker (PHY6-DLP-02) and the Flit checker (DL-04) check the same row")
shared(["PHY6-DLP-03", "DL-06"], r"In the Table above, a Transmitter must not use the Reserved encodings",
       "one sentence after Tables 4-16 and 4-17 forbids every Reserved encoding (Flit Usage included); PHY6-DLP-03 and DL-06 are the lane-level and Flit-level checks of it")
shared(["PHY6-DLP-04", "DL-16"], r"All subsequent Flits after the first valid non-IDLE\s+Flit are non-IDLE Flits while the Link is in L0",
       "one sentence: after the first valid non-IDLE flit no IDLE flit while in L0; checked at the lane (PHY6-DLP-04) and at the Flit layer (DL-16)")


# ==============================================================================================================================
# Transaction Layer rules shared by CHK-TL (PG213 AXI4-Stream), PT-TL / RT-TL (Avalon-ST) and the Flit checker
# ==============================================================================================================================
BE_FIRST = r"If the Length field for a Request indicates a length of greater than 1 ?DW, this field must not (be inactive \(must not )?equal 0000b"
shared(["TL-08", "CHK-TL:BeZeroOnMultiDw", "PT-TL-01", "FT-TL-01", "GT-TL-01", "RT-TL-01"], BE_FIRST,
       "the First DW BE rule (a Request of more than 1 DW must not have First DW BE = 0000b) is one sentence; the Flit checker (TL-08), the AXI4-Stream checker and the Avalon-ST byte enable class (PT-TL-01, RT-TL-01) all check it",
       nth=0)
a("TL-10", BE_FIRST, nth=1)
shared(["TL-09", "CHK-TL:LastBeOnSingleDw"], r"If the Length field for a Request indicates a length of 1 ?DW, this field must (be inactive \(must )?equal 0000b",
       "one sentence: a 1 DW Request has Last DW BE = 0000b; checked by the Flit checker (TL-09) and the AXI4-Stream checker")
shared(["TL-11", "CHK-TL:BeNotContiguous"], r"must enable only bytes that are contiguous with the data between the first and last DW of the Request",
       "one sentence: the contiguous Byte Enables rule; checked by the Flit checker (TL-11) and the AXI4-Stream checker", intro="2.0")
a("CHK-TL:IoCfgLength", r"Length\[9:0\] must be 00 0000 0001b")
shared(["CHK-TL:IoCfgTcAttr", "PT-TL-03", "FT-TL-03", "GT-TL-03", "RT-TL-03"], r"TC\[2:0\] must be 000b",
       "the restrictions of I/O and Configuration Requests (TC, Attr) are one list; the AXI4-Stream checker and the Avalon-ST I/O and Configuration class check it")
a("CHK-TL:IoAddr32", r"I/O Read Requests and I/O Write Requests use the format shown in Figure 2-11",
  chg=[("2.0", "the I/O Request address rule is written as a sentence", r"I/O Requests route by address, using 32-bit Addressing")])
shared(["CHK-TL:AtomicLength", "PT-TL-04", "FT-TL-04", "GT-TL-04", "RT-TL-04"], r"For AtomicOp Requests, architected operand sizes and their associated Length field values are specified in Table 2-13",
       "the AtomicOp operand size rule is one sentence; the AXI4-Stream checker and the Avalon-ST AtomicOp class check it")
a("CHK-TL:AtomicAlign", r"For AtomicOp Requests, the Address must be naturally aligned with the operand size")
shared(["CHK-TL:MsgRule", "PT-TL-05", "FT-TL-05", "GT-TL-05", "RT-TL-05"], r"The Set_Slot_Power_Limit message includes a one DW data payload",
       "the fixed-definition Message rule; the AXI4-Stream checker and the Avalon-ST Message class check it")
a("CHK-TL:RqReadTooLarge", r"The Device must not generate read requests with size exceeding the set value")
shared(["CHK-TL:RqWriteTooLarge", "PT-ID-03", "FT-ID-03", "GT-ID-03", "RT-ID-03"], r"The data payload of a TLP must not exceed the length specified by the value in the Max_Payload_Size field",
       "the Max_Payload_Size rule for transmitted payloads is one sentence; the AXI4-Stream checker and the Avalon-ST transmit checks check it")
shared(["CHK-TL:Rq4kCrossing", "PT-TL-02", "FT-TL-02", "GT-TL-02", "RT-TL-02"], r"Address/Length combination which causes a Memory Space access to cross a 4-?K",
       "the 4 KB boundary rule is one sentence; the AXI4-Stream checker and the Avalon-ST address class check it")
a("CHK-TL:CcTooLarge", r"Completions must not include more data than permitted by the Max_Payload_Size")
a("CHK-TL:CplDwordCount", r"The final Completion must end with the address specified in the Request plus the length specified by the Request")
a("CHK-TL:SplitByteCount", r"the Byte Count value for each successive Completion is the value indicated by the preceding Completion minus the number of bytes returned with the preceding Completion")
a("CHK-TL:SplitLowerAddr", r"For any subsequent Completions, the Lower Address field will always be zero except for Completions generated by a Root Complex with an RCB value of 64 bytes")
shared(["CHK-TL:CplStatusReserved", "PT-TL-06", "FT-TL-06", "GT-TL-06", "RT-TL-06"], r"Completions with a Reserved Completion Status value are treated as if the Completion Status was Unsupported Request",
       "the Completion Status rule is one sentence; the AXI4-Stream checker and the Avalon-ST completion field class check it")
a("CHK-TL:CplNoDataFields", r"For all other types of Completions, the Byte Count (field|value) must be 4",
  note="the Byte Count half of the rule; the Lower Address half is the next bullet ('set to all 0's for all types of Completions other than Memory Read Completions' in 2.0, 'all remaining types' from 3.0)")
shared(["CHK-TL:SplitRcb", "PT-TL-07", "FT-TL-07", "GT-TL-07", "RT-TL-07"], r"There is a parameter, R, which determines the naturally aligned address boundaries on which a Read Request may be serviced with multiple Completions",
       "the Read Completion Boundary rule is one sentence; the AXI4-Stream checker and the Avalon-ST split class check it")
a("CHK-TL:CplFirstByteCount", r"For each Memory Read Completion, the Byte Count field must indicate the remaining number of bytes required to complete the Request including the number of bytes returned with the Completion")
a("CHK-TL:CplFirstLowerAddr", r"For the first \(or only\) Completion, the Completer can generate this field from the least significant 5 bits of the address of the Request")
shared(["CHK-TL:CplTcAttr", "PT-TL-08", "FT-TL-08", "GT-TL-08", "RT-TL-08"], r"Completion headers must supply the same values for the Requester ID, Tag, Attribute and Traffic Class as were supplied in the header of the corresponding Request",
       "the completion-versus-request rule is one sentence; the AXI4-Stream checker and the Avalon-ST completion-versus-request class check it")
a("CHK-TL:CplKind", r"Completions are used only where required, for example, to return read data, or to acknowledge Completion of I/O and Configuration Write Transactions")
shared(["CHK-TL:RxTooLarge", "PT-RX-04", "FT-RX-04"], r"Receivers must check for violations of this rule", nth=0,
       why="the Receiver's check of the Max_Payload_Size rule is one sentence (the first \"Receivers must check for violations of this rule\" of 2.7.3 / 2.2.2, which follows the payload-size bullet); the AXI4-Stream checker (received payload) and the P-tile RX check it")

a("CHK-TL:CplTimeout", r"The Completion Timeout timer must expire if a Request is not completed in 50 ms",
  chg=[("2.0", "the Completion Timeout becomes programmable in ranges A to D (Device Control 2 Completion Timeout Value, Device Capabilities 2 Completion Timeout Ranges Supported): the upper bound follows the programmed range",
        r"Values available if Range A \(50 .s to 10 ms\) programmability range is supported")])
# ---- Avalon-ST rules with Base text (P-tile PT-*, R-tile RT-*)
shared(["PT-FR-07", "FT-FR-07", "GT-AX-04", "RT-FR-06"], r"For TLPs, that include data, the value in the Length field and the actual amount of data included in the TLP must be equal",
       "one sentence: the data DW count equals the Length field; the P-tile and R-tile checkers each check it")

amend("PT-TL-01", chg=[("2.0", "the contiguous Byte Enables rule is added to the byte enable class (non-QW-aligned Memory Requests of 2 DW and Requests of 3 DW or more)", r"must enable only bytes that are contiguous")])
amend("GT-TL-01", chg=[("2.0", "the contiguous Byte Enables rule is added to the byte enable class (non-QW-aligned Memory Requests of 2 DW and Requests of 3 DW or more)", r"must enable only bytes that are contiguous")])
amend("FT-TL-01", chg=[("2.0", "the contiguous Byte Enables rule is added to the byte enable class (non-QW-aligned Memory Requests of 2 DW and Requests of 3 DW or more)", r"must enable only bytes that are contiguous")])
amend("RT-TL-01", chg=[("2.0", "the contiguous Byte Enables rule is added to the byte enable class (non-QW-aligned Memory Requests of 2 DW and Requests of 3 DW or more)", r"must enable only bytes that are contiguous")])
shared(["PT-FR-08", "FT-FR-08", "RT-FR-05"], r"A TLP that contains a TLP Prefix must have an underlying TLP Header",
       "one sentence: a TLP Prefix is followed by a TLP Header; the P-tile and R-tile checkers each check the prefix word")
shared(["PT-ID-02", "FT-ID-02", "GT-ID-02", "RT-ID-02"], r"Requester ID and Tag combined form a global identifier for each Transaction within a Hierarchy",
       "one sentence: Requester ID and Tag identify a Transaction; the P-tile and R-tile checkers each check Tag uniqueness and range")
shared(["PT-ID-05", "FT-ID-05", "RT-ID-05"], r"must handle 10-Bit Tag values correctly, regardless of their 10-Bit Tag Requester Enable bit setting",
       "one sentence: a Completer reflects the 10-bit Tag; the P-tile and R-tile checkers each check it")
shared(["PT-ID-06", "FT-ID-06", "RT-ID-04", "PT-MP-01", "FT-MP-01"], r"Requesters that do not support 10-Bit Tag Requester capability must set Tag\[9:8\] to 00b",
       "one sentence: a Requester without the 10-Bit Tag Requester capability (disabled, or a port that has none) keeps Tag[9:8] clear; checked by P-tile (PT-ID-06, PT-MP-01) and R-tile (RT-ID-04)")
a("PT-CF-02", r"Defined encodings for this field are: 000b 128B max payload size 001b 256B max payload size 010b 512B max payload size 011b 1024B max payload size 100b 2048B max payload size 101b 4096B max payload size 110b Reserved 111b Reserved",
  explicit={"r10": "5.8.4", "r20": "7.8.4", "r30": "7.8.4", "r40": "7.5.3.4", "r50": "7.5.3.4", "r60": "7.5.3.4"},
  note="the Max_Payload_Size and Max_Read_Request_Size encodings of Device Control (101b = 4096 B, 110b and 111b Reserved): the tl_cfg bits the checker decodes; link speed and width are the Link Status encodings")
a("FT-CF-02", r"Defined encodings for this field are: 000b 128B max payload size 001b 256B max payload size 010b 512B max payload size 011b 1024B max payload size 100b 2048B max payload size 101b 4096B max payload size 110b Reserved 111b Reserved",
  explicit={"r10": "5.8.4", "r20": "7.8.4", "r30": "7.8.4", "r40": "7.5.3.4", "r50": "7.5.3.4", "r60": "7.5.3.4"},
  note="the Max_Payload_Size and Max_Read_Request_Size encodings of Device Control (101b = 4096 B, 110b and 111b Reserved): the tl_cfg bits the checker decodes; link speed and width are the Link Status encodings")
SHARED.append((("PT-CF-02", "FT-CF-02"), "one sentence: the Max_Payload_Size and Max_Read_Request_Size encodings of Device Control; the P-tile and F-tile checkers each check the tl_cfg bits against them"))
shared(["PT-FL-01", "FT-FL-01", "GT-FL-03", "RT-FL-01"], r"the Function must complete the FLR within 100 ms",
       "one sentence: the FLR completes within 100 ms; the P-tile and R-tile checkers each check the flr_completed handshake")
shared(["PT-FL-06", "FT-FL-06", "RT-FL-06"], r"VFs must support Function Level Reset \(FLR\)",
       "one sentence: VFs support FLR; the P-tile and R-tile checkers each check the VF FLR handshake")
shared(["PT-VF-01", "FT-VF-01", "RT-VF-01"], r"The InitialVFs and TotalVFs fields .{0,60}are used to discover the maximum number of VFs",
       "one sentence: TotalVFs bounds the VFs of a PF; checked by P-tile and R-tile")
shared(["PT-VF-02", "FT-VF-02", "RT-VF-02"], r"The NumVFs field .{0,40}defines the number of VFs that are enabled when VF Enable is Set in the associated PF",
       "one sentence: NumVFs enabled with VF Enable; checked by P-tile and R-tile")
shared(["PT-VF-03", "FT-VF-03", "RT-VF-03"], r"each Enabled VF must respond to PCIe Memory transactions addressing the memory space associated with that VF",
       "one sentence: an enabled VF; checked by P-tile and R-tile on the received side")
shared(["PT-VF-04", "FT-VF-04", "RT-VF-04"], r"VF Routing ID Algorithm",
       "one table of the VF Routing ID algorithm; checked by P-tile and R-tile (a completion names the function that sent the request)")
shared(["PT-RP-02", "FT-RP-02", "RT-RP-02"], r"equal to the bus number assigned to secondary PCI bus",
       "one sentence: Type 0 configuration requests reach the bus below the Root Port; checked by P-tile and R-tile")
shared(["PT-RP-03", "FT-RP-03", "RT-RP-03"], r"I/O Limit I/O Base 1Ch Memory Limit Memory Base 20h",
       "one figure line: the Type 1 header Memory Base / Limit; checked by P-tile and R-tile")
a("RT-PT-01", r"PTM Requesters are permitted to request PTM Master Time only when PTM is enabled",
  explicit={"r40": "6.22.3.1", "r50": "6.22.3.1", "r60": "6.21.3.1"},
  note="the guide pin ptm_manual_update_i (one coreclkout_hip clock) directs the PTM Requester to request PTM Master Time; the Base sentence states the condition (PTM enabled) and leaves the mechanism implementation specific")
a("RT-PT-02", r"PTM Enable . When Set, this Function is permitted to (RW )?participate in the PTM mechanism",
  note="the checker reads PTM Enable of the PTM Control register (7.9.15.3 in 6.0) and fires when the guide pin ptm_manual_update_i is asserted while it is clear; the PTM Extended Capability and its Control register are first in Base 4.0 (PTM is an ECN to 3.1)")
a("RT-PT-04", r"Once each component has historical timestamps from the preceding dialog, the component associated with the Upstream Port can combine its timestamps",
  note="the master time of a PTM dialogue is t2' - ((t4 - t1) - (t3 - t2)) / 2 (Equation 6-2 in 6.0); the +-50 ns bound on its error in the common clock scheme is the Intel guide's (4.3.2), not a Base figure")
a("RT-CR-10", r"The Transmitter gating function must determine if sufficient credits have been advertised to permit the transmission of a given TLP",
  chg=[("2.0", "CREDITS_CONSUMED is written out as Set to all 0's at interface initialization: the consumed count restarts at every Flow Control initialization (the checker restarts its count at every rise of tx_*crdt_init_o)", r"Set to all 0.s at interface initialization")],
  note="the application's credit gating against the credits the IP grants through update_o; a TX credit initialisation (the link retrained, the IP initialises its credits again) restarts both counts: 2.6.1.1 CREDITS_CONSUMED")
a("RT-HP-02", r"Command Completed . This bit is set when the hot plug (RW1C )?controller completes an issued command|The Command Completed status bit is Set as an indication to host software that the Hot-\s?Plug Controller has processed",
  chg=[("2.0", "No Command Completed Support (Slot Capabilities) is added: a slot may not generate Command Completed at all (the checker expects the pulse of a controller that does)", r"No Command Completed Support")],
  note="a Slot Control write that changes an indicator, the power controller or the electromechanical interlock is a hot plug command that the controller completes (Command Completed in Slot Status, sys_cmd_cpled_int_i on the interface); the 5000 cycle limit is the checker's [I]")
shared(["PT-BP-06", "RT-BP-06"], r"The polynomial used has coefficients expressed as 04C1 1DB7h",
       "one sentence: the ECRC the IP checks with Strip ECRC (and removes from the payload) is the TLP Digest of the ECRC Rules; the P-tile and R-tile checkers each check the digest against it")
amend("PT-BP-06", note="TLP Bypass with Strip ECRC: the digest removal and the ECRC check of the IP; the ECRC itself (polynomial, seed) is Base, the option and the forwarding are the guide's")
amend("RT-BP-06", note="TL Bypass with Strip ECRC: the digest removal and the ECRC check of the IP; the ECRC itself (polynomial, seed) is Base, the option and the forwarding are the guide's")
shared(["PT-BP-07", "FT-BP-07", "RT-BP-07"], r"supports neither data poisoning nor ECRC checking, the device must ignore the TLP Digest|Receiver of the TLP does not support ECRC checking, the Receiver must ignore the TLP Digest",
       "one sentence: a Receiver that does not check ECRC ignores the TLP Digest (here the IP in bypass mode without Strip ECRC passes it to the application as data); the P-tile and R-tile checkers each check it")
amend("PT-BP-07", note="TLP Bypass without Strip ECRC: the IP does not check the digest (Base: a Receiver that does not support ECRC checking must ignore the TLP Digest); that the digest stays in the payload is the guide's")
amend("FT-BP-07", note="TLP Bypass: the IP does not check the digest (Base: a Receiver that does not support ECRC checking must ignore the TLP Digest); that the digest stays in the payload is the guide's")
amend("RT-BP-07", note="TL Bypass without Strip ECRC: the IP does not check the digest (Base: a Receiver that does not support ECRC checking must ignore the TLP Digest); that the digest stays in the payload is the guide's")


# ==============================================================================================================================
# Configuration space rules (pcie4-carc cfgrules). The register definitions are tables and figures of the text extracts: the anchor
# is the text of the row or sentence that defines the register or field the rule checks.
# ==============================================================================================================================
# Base 1.0 to 3.0 do not describe the Header Type, Vendor ID and Device ID registers (the figure of the header only places them): they are those of PCI 2.3,
# which the first sentence of 5.5 adopts; the register text is first written out in 4.0 (7.5.1.1.x)
shared(["CS-HDR-01", "CS-HDR-02"], r"All registers and fields not described in this section are assumed to have the exact same definition as in PCI 2\.3",
       "Base 1.0 adopts the PCI 2.3 definition of every register of the header it does not describe (Header Type with the Multi-Function Device bit, Vendor ID, Device ID); 4.0 writes the two registers out")
amend("CS-HDR-01", chg=[("4.0", "the Header Type register is written out (Header Layout 000 0000b for Type 0, Multi-Function Device bit 7)", r"For Functions that implement a Type 0 Configuration Space header the encoding 000 0000b must be used")])
amend("CS-HDR-02", chg=[("4.0", "the Vendor ID and Device ID registers are written out (HwInit; Vendor ID FFFFh indicates that no Function is present)", r"a value of FFFFh indicates that no Function is present")])
a("CS-HDR-03", r"Special Cycle Enable . Does not apply to PCI Express\. Must (RO )?be hardwired to 0",
  note="the first of the Command bits that do not apply to PCI Express and are hardwired to 0 (Special Cycle Enable, Memory Write and Invalidate, VGA Palette Snoop, IDSEL Stepping, Fast Back-to-Back Enable)")
a("CS-HDR-04", r"Capabilities List . Indicates the presence of an extended (RO )?capability list item\. Since all PCI Express devices are required to implement the PCI Express capability structure, this bit must be set to 1")
a("CS-HDR-05", r"The PCI Express-specific interpretation of registers specific to Type 0 PCI 2\.3 Configuration Space Header is defined in this section",
  chg=[("2.0", "the Base Address Register text is written (Prefetchable bit, 64-bit addressing, 128 B minimum range)", r"A PCI Express Function requesting Memory Space through a BAR must set the BAR.s Prefetchable bit")],
  note="Base 1.0 adopts the PCI 2.3 Base Address Registers (the memory/IO type bits and the size encoding are PCI 2.3's); the PCI Express additions are first written in 2.0")
a("CS-HDR-06", r"The Interrupt Pin is a read-only register that identifies the legacy interrupt message\(s\) the device \(or device function\) uses")
a("CS-CAP-01", r"The PCI Express Capability List register enumerates the PCI Express Capability Structure in the PCI 2\.3 configuration space capability list",
  clause_waive=True, explicit={"r10": "5.8.1", "r20": "7.8.1", "r30": "7.8.1", "r40": "7.5.3.1", "r50": "7.5.3.1", "r60": "7.5.3.1"},
  chg=[("4.0", "the Capabilities Pointer is written out: the Power Management and PCI Express capability structures must be in the linked list; the bottom two bits are Reserved", r"these structures must be included somewhere in the linked list")])
a("CS-PM-01", r"Functional context is required to be maintained by Functions in the D3hot state if the No_Soft_Reset field in the PMCSR is Set", intro="2.0", chg=[],
  note="the rule checks PM version 011b and No_Soft_Reset, both first written in Base 2.0 (1.0 has capability version 010b and no No_Soft_Reset bit)")
a("CS-MSI-01", r"Definition of register structure associated with MSI is compatible with PCI 2\.3 specification",
  chg=[("2.0", "the MSI Capability structure is defined by reference to the PCI Local Bus Specification 3.0 (MSI-X is added)", r"MSI and the MSI Capability structures are defined in the PCI Local Bus Specification")])
a("CS-PCIE-01", r"Capability Version . Indicates PCI-SIG defined PCI Express RO capability structure version number")
a("CS-PCIE-02", r"Max_Read_Request_Size . This field sets maximum Read (RW )?Request size for the Device as a Requester\..{0,520}?Default value of this field is 010b")
a("CS-PCIE-03", r"Extended Tag Field Enable . When set, this bit enables a (RW )?device to use an 8-bit Tag field as a requester")
a("CS-PCIE-04", r"Maximum Link Width . This field indicates the maximum width RO of the given PCI Express Link")
a("CS-PCIE-05", r"For software to determine the supported Link speeds for components where the Link Capabilities 2 register is either not implemented")
a("CS-PCIE-06", r"Negotiated Link Width . This field indicates the negotiated RO width of the given PCI Express Link")
a("CS-PCIE-07", r"The Target Link Speed field in the Link Control 2 register sets the upper bound for the Link speed")
a("CS-PCIE-08", r"Completion Timeout Ranges Supported . This field indicates HwInit device Function support")
a("CS-MSIX-01", r"Message Signaled Interrupt \(MSI/MSI-X\) Two similar but separate mechanisms that enable a Function to request service")
a("CS-EXT-01", r"Enhanced Capability Header with a Capability ID of FFFFh and a Next Capability Offset of 0h")
a("CS-EXT-02", r"Device Serial Number Enhanced Capability Header")
a("CS-EXT-03", r"Software issues a configuration probe using the Bus Number captured by the Device and the Function Number derived from the ARI Capability register")
a("CS-SRIOV-01", r"TotalVFs \(RO\) InitialVFs \(RO\)")
a("CS-SRIOV-02", r"This field may change value when the lowest-numbered PF.s ARI Capable Hierarchy value changes")
a("CS-SRIOV-03", r"The value chosen for the System Page Size must be one of the Supported Page Sizes")
a("CS-FLR-01", r"FLR modifies the Function state described by this specification as follows")


# ==============================================================================================================================
# PIPE interface rules (PIPE Rev 7.1). A PIPE rule has no Base sentence unless the Base text defines the behaviour at the pins
# (Detect.Quiet, the Beacon, equalization coefficients, L1 substates, Lane Margining); the others are PIPE protocol (handshakes, register
# sequencing): for those `feature` records the Base text that first mentions the feature the rule needs, which dates `intro`.
# ==============================================================================================================================
a("PIPE-DET-04", r"Detect\.Active after a (64|12) ms timeout")
a("PIPE-POL-01", r"Otherwise, after a 24 ms timeout the next state is")
a("PIPE-BCN-01", r"Beacon 30 kHz.500 MHz signal used to exit L2")
a("PIPE-BCN-02", r"a downstream port must be able to receive a wakeup signal referred to as a Beacon")
a("PIPE-ASY-01", r"Both Upstream and Downstream Ports are permitted to deactivate mechanisms for electrical idle \(EI\) exit detection and Refclk activity detection if implemented, however both ports must maintain common mode")
a("PIPE-REG-01", r"the EC field is set to 01b, and the FS, LF, and Post-cursor Coefficient fields of each Lane are set to values corresponding to the Lane.s current Transmitter settings")
a("PIPE-REG-03", r"and the FS, LF, and Post-cursor Coefficient fields are set to values corresponding to the Transmitter Preset field")
a("PIPE-REG-07", r"Transmitter Preset Encoding")
a("PIPE-REG-08", r"reject the request if any of following conditions are violated")
a("PIPE-REG-13", r"Lane Margining at Receiver begins when a margin command is received, the Link is operating at 16\.0 GT/s Data Rate or higher, and the Link is in L0 state")
a("PIPE-REG-14", r"The .Margin Type. field together with a valid .Receiver Number.\(s\), associated with the .Margin Type. encoding, and specific .Margin Payload. field define various commands used for margining")
a("PIPE-REG-15", r"Margin Commands and Corresponding Responses")
feature(["PIPE-REG-02", "PIPE-REG-04", "PIPE-REG-05", "PIPE-REG-06", "PIPE-REG-09", "PIPE-REG-10", "PIPE-REG-11", "PIPE-REG-12", "PIPE-REG-16"],
        r"Equalization Control",
        "PIPE register handshake of the equalization procedure (write_ack / write_committed sequencing, RxEqEval / RxEqInProgress, LocalPresetIndex): the PIPE specification defines it, Base defines only the equalization it serves")
feature(["PIPE-ASY-02"], r"L1 PM Substates",
        "the MAC side of the AsyncPowerChangeAck handshake is PIPE protocol (the PHY holds PhyStatus of a power change between states without PCLK until the MAC acknowledges); Base defines only the L1 PM Substates whose states have no PCLK")
feature(["PIPE-RATE-02"], r"2\.5 GT/s|2\.5 Gb/s", "PIPE Rate / Width encodings: Base defines the data rates, the encodings are PIPE's",
        chg=[("2.0", "5.0 GT/s is a defined rate (Rate encoding 01b)", r"5\.0 GT/s"),
             ("3.0", "8.0 GT/s is a defined rate (Rate encoding 10b)", r"8\.0 GT/s"),
             ("4.0", "16.0 GT/s is a defined rate", r"16\.0 GT/s"),
             ("5.0", "32.0 GT/s is a defined rate", r"32\.0 GT/s"),
             ("6.0", "64.0 GT/s is a defined rate", r"64\.0 GT/s")])


# ---- change entries: the rule's own sentence in the revision that changes it
_CRS = [("6.0", "Configuration Request Retry Status (CRS) is renamed Request Retry Status (RRS)", r"010 Request Retry Status \(RRS\)")]
for _i in ["CHK-TL:CplStatusReserved", "PT-TL-06", "FT-TL-06", "GT-TL-06", "RT-TL-06"]:
    amend(_i, chg=_CRS)
_OBFF = [("3.0", "LTR and OBFF messages join the fixed-definition messages (TC0, routing, no payload)", r"The OBFF Message must use the default Traffic Class designator \(TC0\)")]
for _i in ["CHK-TL:MsgRule", "PT-TL-05", "FT-TL-05", "GT-TL-05", "RT-TL-05"]:
    amend(_i, chg=_OBFF)
amend("CHK-TL:RxTooLarge", chg=[("6.0", "the limit is named Rx_MPS_Limit (Max_Payload_Size or the programmed Rx limit)", r"must not exceed.{0,80}Rx_MPS_Limit")])
_RCB = [("2.0", "the parameter R (64 B or 128 B for a Root Complex, 128 B for every other element) becomes the Read Completion Boundary (RCB), a Link Control bit",
         r"The Read Completion Boundary \(RCB\) parameter determines the naturally aligned address boundaries on which a Read Request may be serviced with multiple Completions")]
for _i in ["CHK-TL:SplitRcb", "PT-TL-07", "FT-TL-07", "GT-TL-07", "RT-TL-07"]:
    amend(_i, chg=_RCB)
amend("CS-PCIE-01", chg=[("2.0", "Capability Version is 2h (1h in 1.0); software must accept higher versions", r"Must be hardwired to 2h for Functions compliant to this specification")])
amend("CS-PCIE-02", chg=[("2.0", "Initiate Function Level Reset (bit 15) is added to Device Control (FLR Capable in Device Capabilities)", r"Initiate Function Level Reset . A write of 1b initiates Function")])
amend("CS-PCIE-03", chg=[])
amend("CS-PCIE-04", chg=[("2.0", "Maximum Link Speed 0010b = 5.0 GT/s", r"0010b 5\.0 GT/s and 2\.5 GT/s Link speeds supported"),
                         ("3.0", "ASPM Optionality Compliance bit; Maximum Link Speed 0011b = 8.0 GT/s", r"ASPM Optionality Compliance . This bit must be set to 1b in HwInit all Functions")])
amend("CS-PCIE-08", chg=[("4.0", "10-Bit Tag Requester Enable (bit 12) is added to Device Control 2", r"10-Bit Tag Requester Enable . This bit, in combination with RW the Extended Tag Field Enable bit in the Device Control register")])
amend("PHY-CMP-07", chg=[("2.0", "the Modified Compliance Pattern is added (Polling.Compliance entered from Polling.Active)", r"Enter Modified Compliance . When this bit is set to 1b, the RWS/RsvdP device transmits Modified Compliance Pattern")])
for _i in ["PT-ID-02", "FT-ID-02", "GT-ID-02", "RT-ID-02"]:
    amend(_i, chg=[("4.0", "10-bit Tags: Tag[9:0]; the Requester may use 10 bit tags when enabled", r"are not contiguous with other Tag\[7:0\] bits in the TLP Header")])
