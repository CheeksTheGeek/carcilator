# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""The authoring data of docs/ref/pcie-versions.md (consumed by gen.py).

TOPICS: a topic is a section heading looked up by title (`rx`) in each revision of the Base Specification (the clause of a rule in that
revision); `explicit` pins a clause where the title differs or the heading is not numbered.
RULES: which rule ids (a regex, full match) belong to which topic, the revision that introduced them (`intro`), the revision in which
they cease to exist (`gone`), an `anchor` (one characteristic sentence of the rule, checked against every revision by gen.py) and the
`chg` list: (revision, what changed, regex of the text that shows it[, "removed": the text is in the previous revision and not in
this one]). `kind`: base (a rule of the Base Specification), pipe (a rule of the PIPE interface specification: only the Base revision
that first needs the feature is recorded), vendor (a rule of a vendor interface guide: the Base revision of the underlying feature),
model (defined by this model).
"""
import os

HERE = os.path.dirname(os.path.abspath(__file__))


def load_ids():
    ids = []
    with open(os.path.join(HERE, "ids.txt")) as f:
        for l in f:
            l = l.rstrip("\n")
            if l:
                ids.append(l.split("|")[1])
    return ids


TOPICS = []
RULES = []


def topic(key, title, rx, **explicit):
    TOPICS.append({"key": key, "title": title, "rx": rx, "explicit": {int(k[1:]): v for k, v in explicit.items()}})


def rule(ids, topic, intro, anchor=None, **kw):
    d = {"ids": ids, "topic": topic, "intro": intro, "anchor": anchor}
    d.update(kw)
    RULES.append(d)


def vtopic(key, title, clause="n/a"):
    TOPICS.append({"key": key, "title": title, "rx": r"^\x00never$", "explicit": {r: clause for r in (10, 20, 30, 40, 50, 60)}})


def ftopic(key, title, c60):
    """A topic that exists only in 6.0 (Flit Mode): the 6.0 clause is given."""
    TOPICS.append({"key": key, "title": title, "rx": r"^\x00never$", "explicit": {60: c60}})


topic("tl_be", "First/Last DW byte enable rules", r"^First/Last DW Byte Enable")
topic("tl_ecrc", "ECRC rules", r"^ECRC Rules$")
topic("tl_intx", "INTx interrupt signaling rules", r"^INTx Interrupt Signaling", r10="2.7.1")
topic("dlf", "Data Link Feature exchange", r"^Data Link Feature Exchange$")

# ------------------------------------------------------------------------------------------------------------------------------
# Physical layer: lane level (specphy checker)
# ------------------------------------------------------------------------------------------------------------------------------
topic("lane128", "Lane level encoding, 128b/130b", r"^Lane Level Encoding$")
topic("osblk", "Ordered Set blocks", r"^Ordered Set Blocks$")
topic("datablk", "Data blocks / framing tokens", r"^(Data Blocks|Framing Tokens)$")
topic("eios", "Electrical Idle sequences (EIOS, EIEOS)", r"^Electrical Idle (Sequences|Exit Ordered Set)", r10="4.2.1.2")
topic("sds", "Start of Data Stream Ordered Set", r"^Start of Data Stream Ordered Set")
topic("skp8", "SKP Ordered Set for 8b/10b", r"^SKP Ordered Set for 8b/10b", r10="4.2.7", r20="4.2.7")
topic("skp128", "SKP Ordered Set for 128b/130b", r"^SKP Ordered Set for 128b/130b")
topic("skpsched", "Clock tolerance compensation: transmitter rules", r"^Rules for Transmitters$")
topic("ts", "Training Sequences", r"^Training Sequence")
topic("eqproc", "Link Equalization Procedure", r"^Link Equalization Procedure")
topic("width", "Link width and Lane sequence negotiation", r"^Link Width and Lane Sequence Negotiation")
topic("lbk", "Loopback (LTSSM state)", r"^Loopback$", r20="4.2.6.10", r30="4.2.6.10", r40="4.2.6.10")
topic("cmp8", "Compliance Pattern, 8b/10b", r"^Compliance Pattern( in 8b/10b Encoding)?$")
topic("mcmp8", "Modified Compliance Pattern, 8b/10b", r"^Modified Compliance Pattern( in 8b/10b Encoding)?$")
topic("cmp128", "Compliance Pattern, 128b/130b", r"^Compliance Pattern in 128b/130b")
topic("mcmp128", "Modified Compliance Pattern, 128b/130b", r"^Modified Compliance Pattern in 128b/130b")
topic("jit", "Jitter Measurement Pattern", r"^Jitter Measurement Pattern")
topic("rec_idle", "Recovery.Idle", r"^Recovery\.Idle$")
topic("rec_eq", "Recovery.Equalization", r"^Recovery\.Equalization$")
topic("precode", "Precoding", r"^Precoding$")
topic("rtlane", "Training Sequences (Retimer bits of TS1/TS2)", r"^Training Sequences$")


# ---- 128b/130b framing (introduced with 8.0 GT/s, Base 3.0)
S3 = dict(kind="base")
rule(r"PHY-SYNC-0[12]", "lane128", "3.0", r"Sync Header")
rule(r"PHY-BLK-0[13]", "lane128", "3.0", r"Start of Data Stream|SDS Ordered Set")
rule(r"PHY-BLK-02", "datablk", "3.0", r"Start of Data Stream|SDS Ordered Set")
rule(r"PHY-EDS-0[123]", "datablk", "3.0", r"End of Data Stream|EDS token")
rule(r"PHY-TOK-0[1234]", "datablk", "3.0", r"STP Token|SDP Token|EDB Token")
rule(r"PHY-OS-0[123]", "osblk", "3.0", r"Ordered Set block|Ordered Set Blocks")
rule(r"PHY-SDS-01", "sds", "3.0", r"SDS Ordered Set")
rule(r"PHY-SDS-02", "rec_idle", "4.0", r"Control SKP Ordered Set")
rule(r"PHY-SKP-0[1-3]", "skp128", "3.0", r"SKP Ordered Set for 128b/130b|Standard SKP Ordered Set")
rule(r"PHY-SKP-04", "skpsched", "3.0", r"370 to 375 blocks")
rule(r"PHY-SKP-05", "skp128", "4.0", r"Control SKP Ordered Set")
rule(r"PHY-SKP-06", "skp8", "1.0", r"1180")
rule(r"PHY-SKP-0[78]", "skpsched", "1.0", r"1180", explicit={10: "4.2.7"})
rule(r"PHY-TS-0[1-3]", "ts", "3.0", r"Reject Coefficient|Equalization Control")
rule(r"PHY-TS-04", "precode", "5.0", r"Transmitter Precoding")
rule(r"PHY-TS-05", "ts", "4.0", r"Retimer Equalization Extend")
rule(r"PHY-EQ-01", "rec_eq", "3.0", r"Equalization Control")
rule(r"PHY-EI-01", "eios", "1.0", r"Electrical Idle")
rule(r"PHY-WID-01", "width", "1.0", r"x8, x12, x16, and x32 Links", chg=[("6.0", "x12 and x32 are no longer Link widths (Link widths x1, x2, x4, x8, x16)", r"x8, x12, x16, and x32 Links", "removed")])

# ---- loopback, compliance patterns
rule(r"PHY-LBK-01", "lbk", "1.0", r"Loopback bit")
rule(r"PHY-LBK-0[234]", "lbk", "2.0", r"16 consecutive TS1")
rule(r"PHY-LBK-0[5678]", "lbk", "5.0", r"Lane under test")
topic("cmp8b", "Compliance Pattern and Modified Compliance Pattern, 8b/10b", r"^(Compliance Pattern( in 8b/10b Encoding)?|Modified Compliance Pattern in 8b/10b Encoding)$")
rule(r"PHY-CMP-0[1234]", "cmp128", "3.0", r"Compliance Pattern in 128b/130b|36 blocks")
rule(r"PHY-CMP-05", "mcmp128", "3.0", r"Modified Compliance Pattern in 128b/130b|Error_Status")
rule(r"PHY-CMP-06", "jit", "4.0", r"Jitter Measurement Pattern")
rule(r"PHY-CMP-07", "cmp8", "1.0", r"Compliance Pattern", chg=[("2.0", "the Modified Compliance Pattern is added (Polling.Compliance entered from Polling.Active)", r"Modified Compliance Pattern")])
rule(r"PHY-CMP-08", "mcmp8", "2.0", r"Modified Compliance Pattern")
rule(r"PHY-RT-0[12]", "rtlane", "4.0", r"Retimer Present")
rule(r"PHY-RT-0[34]", "rt_osmod", "4.0", r"Retimer Present")

# ---- retimers (Base 4.0 first defines them)
topic("rt_fwd", "Retimer forwarding rules", r"^Forwarding Rules$")
topic("rt_osmod", "Retimer Ordered Set modification rules", r"^Ordered Set Modification Rules$")
topic("rt_eidle", "Retimer Electrical Idle entry rules", r"^Electrical Idle Entry Rules$")
topic("rt_eq", "Retimer Execution mode Link Equalization rules", r"^Link Equalization Rules$")
topic("rt_force", "Retimer Force Timeout", r"^Force Timeout$")
topic("rt_loop", "Retimer Slave / Follower Loopback", r"^(Slave|Follower) Loopback$")
topic("rt_clb", "Retimer CompLoadBoard rules", r"^CompLoadBoard Rules$")
topic("rt_sw", "Retimer switching between modes", r"^Switching Between Modes$")
topic("rt_lat", "Retimer latency limit", r"^Maximum Limit on Retimer Latency$")
rule(r"PHY-RTX-01|PHY-RTX-12|PHY-RTX-21", "rt_fwd", "4.0", r"Execution mode")
rule(r"PHY-RTX-04", "rt_eq", "4.0", r"Phase 3 Passive|Phase 3 Active")
rule(r"PHY-RTX-0[235]", "rt_eq", "4.0", r"Phase 3 Active|Retimer Equalization Extend")
rule(r"PHY-RTX-0[6789]|PHY-RTX-18", "rt_force", "4.0", r"Force Timeout")
rule(r"PHY-RTX-10|PHY-RTX-11", "rt_loop", "4.0", r"Slave Loopback|Follower Loopback")
rule(r"PHY-RTX-1[345]|PHY-RTX-19|PHY-RTX-20", "rt_clb", "4.0", r"CompLoadBoard")
rule(r"PHY-RTX-1[67]", "rt_sw", "4.0", r"Switching Between Modes")
rule(r"PHY-RTF-0[1-3]|PHY-RTF-0[4-7]|PHY-RTF-09|PHY-RTF-1[01]|PHY-RTF-13", "rt_osmod", "4.0", r"Ordered Set Modification Rules")
rule(r"PHY-RTF-08", "rt_osmod", "5.0", r"Enhanced Link Behavior Control")
rule(r"PHY-RTF-12", "rt_eidle", "4.0", r"Electrical Idle Entry Rules")
rule(r"PHY-RTF-14", "rt_fwd", "4.0", r"Forwarding Rules")
rule(r"PHY-RTF-15", "rt_lat", "4.0", r"Retimer latency shall be less than",
     chg=[("5.0", "a 32.0 GT/s row (256 Symbol Times) is added", r"Maximum Latency 32 32 64 128 256"),
          ("6.0", "a 64.0 GT/s row (512 Symbol Times) is added", r"Maximum Latency 32 32 64 128 256 512")])
rule(r"PHY-RTF-16", "rt_lat", "4.0", r"Retimer Latency Limit SRIS",
     chg=[("5.0", "32.0 GT/s rows are added to the SRIS table", r"Retimer Latency Limit SRIS"),
          ("6.0", "64.0 GT/s rows are added to the SRIS table", r"Retimer Latency Limit SRIS")])

# ---- 6.0: Flit Mode, 1b/1b, PAM4, L0p
topic("flit_os", "Ordered sets and Control SKP at 64.0 GT/s (1b/1b)", r"^Ordered Set Blocks at 64\.0 GT/s")
topic("flit_fec", "Flit Mode operation: FEC and CRC", r"^Flit Mode Operation$|^Bytes in Flit Layout$", r60="4.2.3.4")
topic("flit_dlp", "Flit Mode: DLP bytes, sequence numbers, replay", r"^Bytes in Flit Layout$", r60="4.2.3.4")
topic("ts1b", "Training Sequences at 64.0 GT/s (1b/1b)", r"^Training Sequences$", r60="4.2.5.1")
topic("skp1b", "SKP Ordered Set for 1b/1b", r"^SKP Ordered Set for 1b/1b")
topic("l0p", "L0p Overview / rules", r"^L0p Overview$")

topic("pam4", "Compliance / jitter / toggle patterns, 1b/1b", r"^Compliance Pattern in 1b/1b Encoding$")
topic("eios1b", "Electrical Idle sequences (EIOS) at 64.0 GT/s", r"^Electrical Idle Sequences", r60="4.2.5.3")
rule(r"PHY6-L0P-11", "eios1b", "6.0", r"L0p")
rule(r"PHY6-L0P-(0[1-9]|10|12)", "l0p", "6.0", r"L0p")
rule(r"PHY6-FLT-.*", "flit_fec", "6.0", r"Flit Mode")
rule(r"PHY6-DLP-.*", "flit_dlp", "6.0", r"Flit Mode")
ftopic("f_osins", "Ordered Set insertion in the Flit Mode data stream", "4.2.3.4.5")
rule(r"PHY6-SKP-0[12]", "f_osins", "6.0", r"1b/1b")
rule(r"PHY6-SKP-03", "skp1b", "6.0", r"1b/1b")
rule(r"PHY6-SKP-0[456]", "skp1b", "6.0", r"1b/1b")
ftopic("f_ts0", "TS0 / 1b/1b training sets: NRZ levels", "4.2.3.1.2")
rule(r"PHY6-TS-03", "f_ts0", "6.0", r"1b/1b")
rule(r"PHY6-TS-06", "ts1b", "6.0", r"1b/1b", explicit={60: "4.2.5.1"}, clause_waive=True)
rule(r"PHY6-TS-0[1245]", "ts1b", "6.0", r"1b/1b")
rule(r"PHY6-EQ-01", "ts1b", "6.0", r"TS0")
rule(r"PHY6-EQ-02", "rec_eq", "6.0", r"TS0")
rule(r"PHY6-OS-.*", "flit_os", "6.0", r"1b/1b")
rule(r"PHY6-EI-01", "eios1b", "6.0", r"1b/1b")
ftopic("f_jit1b", "Jitter Measurement and Toggle Patterns, 1b/1b", "4.2.16")
rule(r"PHY6-CMP-01", "pam4", "6.0", r"1b/1b")
rule(r"PHY6-CMP-02", "f_jit1b", "6.0", r"1b/1b")


# ------------------------------------------------------------------------------------------------------------------------------
# ------------------------------------------------------------------------------------------------------------------------------
# ------------------------------------------------------------------------------------------------------------------------------
# Flit Mode checker (pcie-flit): Flit Mode exists from Base 6.0
# ------------------------------------------------------------------------------------------------------------------------------
ftopic("f_hdr", "Flit Mode TLP header, Type encodings, OHC", "2.2.1.2")
ftopic("f_be", "Flit Mode byte enable rules", "2.2.5.2")
ftopic("f_req", "Flit Mode request rules (I/O, Configuration)", "2.2.7.2")
ftopic("f_cpl", "Flit Mode completion rules", "2.2.9.2")
ftopic("f_ide", "Flit Mode IDE / segment rules (OHC-C)", "2.2.1.2")
ftopic("f_ohce", "OHC-E rules", "2.2.11")
ftopic("f_fc", "Flit Mode flow control (shared / dedicated credits)", "2.6.1")
ftopic("f_fcinit", "Flit Mode flow control initialisation", "3.4.1")
ftopic("f_flit", "Flit layout, DLP, sequence numbers", "4.2.3.4.2")
ftopic("f_place", "Flit TLP placement", "4.2.3.4.1")
ftopic("f_feat", "Data Link Feature exchange in Flit Mode", "3.3")
ftopic("f_dllp", "Flit Mode DLLP formats", "3.5")
rule(r"TL-0[1-3]|TL-28", "f_hdr", "6.0", r"OHC-A1|Flit Mode TLP|Flit Mode")
rule(r"TL-04", "f_be", "6.0", r"OHC-A2|OHC-A3")
rule(r"TL-05|TL-07", "f_req", "6.0", r"OHC-A2|OHC-A3")
rule(r"TL-06", "f_cpl", "6.0", r"OHC-A5")
rule(r"TL-08|TL-09|TL-10|TL-11", "tl_be", "1.0", r"1st DW BE|First DW BE|first DW Byte Enables", note="Flit Mode form of 2.2.5.1; the non-Flit rule is the same text since Base 1.0 (the Flit checker is not run below 6.0)")
rule(r"TL-1[234]", "f_hdr", "6.0", r"OHC-B")
rule(r"TL-1[5678]|TL-2[12]", "f_ide", "6.0", r"Destination Segment|OHC-C")
rule(r"TL-19|TL-20", "f_hdr", "6.0", r"OHC-A1|OHC-A4")
rule(r"TL-2[345]", "f_ohce", "6.0", r"OHC-E")
rule(r"TL-26", "tl_ecrc", "1.0", r"ECRC", note="ECRC rules of 2.7.1 (2.10.2 in 1.0); Flit Mode adds the TS encodings")
rule(r"TL-27", "tl_intx", "1.0", r"Assert_INTx", note="INTx messages use TC0 in every revision (2.2.8.1)")
rule(r"PL-03", "f_hdr", "6.0", r"Flit Mode")
rule(r"PL-0[124]", "f_place", "6.0", r"Flit Mode")
rule(r"DL-0[1-9]|DL-1[0-9]|DL-2[01]", "f_flit", "6.0", r"Flit Sequence Number|Flit Mode")
rule(r"DL-22", "f_dllp", "6.0", r"Flit Mode")
rule(r"FC-0[1-4]", "f_fcinit", "6.0", r"dedicated credit|Shared Credit|shared credit")
rule(r"FC-0[5-7]|FC-09|FC-10", "f_fc", "6.0", r"Shared Credit|shared credit|dedicated credit")
rule(r"FC-08", "f_flit", "6.0", r"Optimized_Update_FC")
rule(r"LP-.*", "l0p", "6.0", r"L0p")
rule(r"NG-0[134]", "dlf", "4.0", r"Data Link Feature")
rule(r"NG-02", "f_feat", "6.0", r"Scaled Flow Control", note="Scaled Flow Control and the Feature Supported field exist from 4.0; the Flit Mode rule that Scaled Flow Control is Clear is 6.0 only")


# ------------------------------------------------------------------------------------------------------------------------------
# Transaction Layer rules shared by CHK-TL (PG213 AXI4-Stream checker), PT-TL / RT-TL (Avalon-ST checkers)
# ------------------------------------------------------------------------------------------------------------------------------
topic("tl_req", "Memory, I/O and Configuration request rules", r"^Memory, I/O, and Configuration Request Rules$", r10="2.7.4")
topic("tl_cpl", "Completion rules", r"^Completion Rules$", r10="2.7.5")
topic("tl_split", "Request handling rules (Split Completions)", r"^Request Handling Rules$", r10="2.7.6.2")
topic("tl_msg", "Message request rules", r"^Message Request Rules$", r10="2.8.1")
topic("tl_cmn", "Common packet header fields (Length, Max_Payload_Size, Max_Read_Request_Size)", r"^Common Packet Header Fields$", r10="2.7.1")
topic("tl_addr", "Address based routing rules (4 KB boundary, 32-bit addresses)", r"^Address.Based Routing Rules$", r10="2.7.4.1")
topic("tl_tag", "Transaction ID / Tag field", r"^Transaction Descriptor . Transaction ID Field$", r10="2.4.2", r50="2.2.6.2")
topic("tl_pfx", "TLP Prefix rules", r"^TLP Prefix Rules$")
topic("tl_cfgrq", "Configuration requests", r"^Memory, I/O, and Configuration Request Rules$", r10="2.2.3")
topic("tl_cto", "Completion Timeout Mechanism", r"^Completion Timeout Mechanism$", r10="2.12")
topic("tl_ido", "Attribute field", r"^Transaction Descriptor . Attributes Field$", r10="2.4.3")

rule(r"CHK-TL:(LastBeOnSingleDw|BeZeroOnMultiDw|BeNotContiguous)", "tl_be", "1.0", r"1st DW Byte Enables|First DW Byte Enables")
rule(r"CHK-TL:IoAddr32", "tl_req", "1.0", r"I/O Read Requests and I/O Write Requests use the format shown in Figure 2-11",
     note="Base 1.0 states it by the format of its Figure 2-11 (a 3 DW header with Address[31:2]); from 2.0 the sentence is 'I/O Requests route by address, using 32-bit Addressing'")
rule(r"CHK-TL:(IoCfgLength|IoCfgTcAttr)", "tl_req", "2.0", r"TC\[2:0\] must be 000b",
     note="Base 1.0 has no such list of restrictions for I/O and Configuration requests: the restrictions are first written in 2.0")
rule(r"CHK-TL:(AtomicLength|AtomicAlign)", "tl_req", "3.0", r"AtomicOp", kind="base",
     note="AtomicOp Requests (FetchAdd, Swap, CAS) are an ECN to 2.1 that Base 3.0 contains; Base 1.0 and 2.0 have no AtomicOp TLP type")
rule(r"CHK-TL:MsgRule", "tl_msg", "1.0", r"Set_Slot_Power_Limit",
     chg=[("3.0", "LTR and OBFF messages join the fixed-definition messages (TC0, routing, no payload)", r"OBFF")])
rule(r"CHK-TL:(RqReadTooLarge|RqWriteTooLarge|CcTooLarge)", "tl_cmn", "1.0", r"Max_Payload_Size")
rule(r"CHK-TL:CplTimeout", "tl_cto", "1.0", r"Completion Timeout timer must expire",
     note="observed on the AXI4-Stream interface (Checker::set_cto): the upper bound of the Completion Timeout range; the limit changes with the revision (Limits::cto_bounds_us)")
rule(r"CHK-TL:RxTooLarge", "tl_cmn", "1.0", r"Max_Payload_Size",
     chg=[("6.0", "the limit is named Rx_MPS_Limit (Max_Payload_Size or the programmed Rx limit)", r"Rx_MPS_Limit")])
rule(r"CHK-TL:Rq4kCrossing", "tl_addr", "1.0", r"4096|4 KB|4KB")
rule(r"CHK-TL:(CplDwordCount|CplKind)", "tl_cpl", "1.0", r"Byte Count|Lower Address|Completion Status")
rule(r"CHK-TL:(SplitByteCount|SplitLowerAddr|CplFirstByteCount|CplFirstLowerAddr|CplNoDataFields)", "tl_cpl", "2.0", r"Byte Count|Lower Address",
     note="the Completion header of Base 1.0 (the 4/29/02 initial release; Figure 2-17, PDF page 76) has no Byte Count and no Lower Address field (the DWs are Reserved): the fields and the rules of their values are first written in 2.0")
rule(r"CHK-TL:CplTcAttr", "tl_cpl", "1.0", r"Completion headers must supply the same values for the Requester ID, Tag, Attribute")
rule(r"CHK-TL:SplitRcb", "tl_split", "1.0", r"parameter, R, which determines the naturally aligned address boundaries|Read Completion Boundary",
     chg=[("2.0", "the parameter R (64 B or 128 B for a Root Complex, 128 B for every other element) becomes the Read Completion Boundary (RCB), a Link Control bit", r"Read Completion Boundary")])
rule(r"CHK-TL:CplStatusReserved", "tl_cpl", "1.0", r"Configuration Request Retry Status",
     chg=[("6.0", "Configuration Request Retry Status (CRS) is renamed Request Retry Status (RRS)", r"RRS")])

# Xilinx PG213 interface rules of the CHK-TL checker (AXI4-Stream framing, descriptors, tags, credits): no text in the Base Specification
vtopic("pg213", "PG213 AXI4-Stream user interface (no Base text)")
rule(r"CHK-TL:(TvalidDrop|TvalidMidPacket|Stable.*|X.*|BadSampleShape|Tkeep.*|Descriptor.*|BadRequestType|BadDwordCount|LengthMismatch|GapNotNull|AddrOffsetRange|SopMismatch|EopMismatch|Straddle.*|TuserUnusedNonZero|ParityError|AtomicMsgBeNotOnes|ByteEn.*|CfgEncoding|Discontinue.*|RqDiscontinue.*|NpWithoutCredit|NpReqCountRange|ClientTagReuse|CoreTagReuse|RqNpWhileTagAvZero|TagVld.*|SeqNumUnissued|RcRequestCompleted|UnterminatedPacket)", "pg213", "1.0",
     kind="vendor", note="Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision)")


# ------------------------------------------------------------------------------------------------------------------------------
# Avalon-ST interface checkers of the Intel P-tile (PT-*) and R-tile (RT-*)
# ------------------------------------------------------------------------------------------------------------------------------
topic("tl_sriov", "SR-IOV (Virtual Functions)", r"^SR-IOV Architectural Overview$|^SR-IOV Extended Capability$")
topic("tl_flr", "Function Level Reset", r"^Function.Level Reset \(FLR\)$")
topic("tl_ptm", "Precision Time Measurement", r"^Precision Time Measurement")
topic("tl_rp", "Type 1 header: bus numbers and memory window", r"^Type 1 Configuration Space Header$")
vtopic("avst", "Intel Avalon-ST user interface (no Base text)")
AV = dict(kind="vendor", note="Intel Avalon-ST interface rule, no Base text; the Base revision does not change it")
rule(r"(?:PT|FT)-(FR-(0[1-6]|09|1[0-2])|RD-.*|RX-0[1-3]|CR-.*|ID-0[14]|TE-.*|IN-.*|CF-01|ST-.*|FL-0[2-5]|FL-0[789]|ER-.*|MP-02|CI-.*|RP-01|HP-01|AE-01|PA-.*|BP-(0[1-5]|0[89]|10))", "avst", "1.0", **AV)
# RT-CR-10 (credit gating, restarted at every initialisation) and RT-HP-02 (Command Completed), RT-PT-02 / 04 (PTM), RT-BP-06 / 07 (ECRC) have Base text
rule(r"RT-(FR-(0[1-4789]|1[01])|RD-.*|RX-.*|CR-0[1-9]|ID-01|IN-.*|RC-.*|FL-0[2-5]|FL-0[78]|MP-01|CI-.*|RP-01|HP-01|AE-.*|PA-.*|PM-.*|RS-.*|PT-03|BP-(0[1-5]|0[89]))", "avst", "1.0", **AV)
GV = dict(kind="vendor", note="Intel GTS AXI Streaming interface rule, no Base text; the Base revision does not change it")
rule(r"GT-(AX-0[1-3567]|RX-.*|RD-.*|CR-.*|ID-01|FL-0[1245]|CS-.*|ST-.*|SH-.*|RS-.*)", "avst", "1.0", **GV)
rule(r"(?:PT|FT)-FR-07|RT-FR-06|GT-AX-04", "tl_cmn", "1.0", r"Length", note="the data DW count equals the Length field (Length 0 = 1024 DW) in every revision")
rule(r"(?:PT|FT)-FR-08|RT-FR-05", "tl_pfx", "3.0", r"TLP Prefix", note="TLP Prefixes are an ECN to 2.1 contained in Base 3.0")
rule(r"(?:PT|FT)-RX-04|(?:PT|FT|GT)-ID-03|RT-ID-03|(?:PT|FT)-CF-02", "tl_cmn", "1.0", r"Max_Payload_Size")
rule(r"(?:PT|FT|GT)-ID-02|RT-ID-02", "tl_tag", "1.0", r"Tag",
     chg=[("4.0", "10-bit Tags: Tag[9:0]; the Requester may use 10 bit tags when enabled", r"10-Bit Tag")])
rule(r"(?:PT|FT)-ID-0[56]|(?:PT|FT)-MP-01|RT-ID-0[45]", "tl_tag", "4.0", r"10-Bit Tag")
rule(r"(PT|RT|FT|GT)-TL-01", "tl_be", "1.0", r"1st DW Byte Enables|First DW Byte Enables")
rule(r"(PT|RT|FT|GT)-TL-02", "tl_addr", "1.0", r"4096|4 KB|4KB")
rule(r"(PT|RT|FT|GT)-TL-03", "tl_req", "2.0", r"TC\[2:0\] must be 000b", note="Base 1.0 has no such list of restrictions: first written in 2.0")
rule(r"(PT|RT|FT|GT)-TL-04", "tl_req", "3.0", r"AtomicOp")
rule(r"(PT|RT|FT|GT)-TL-05", "tl_msg", "1.0", r"Set_Slot_Power_Limit",
     chg=[("3.0", "LTR and OBFF messages join the fixed-definition messages", r"OBFF")])
rule(r"(PT|RT|FT|GT)-TL-06", "tl_cpl", "1.0", r"Configuration Request Retry Status",
     chg=[("6.0", "Configuration Request Retry Status (CRS) is renamed Request Retry Status (RRS)", r"RRS")])
rule(r"(PT|RT|FT|GT)-TL-07", "tl_split", "1.0", r"naturally aligned address boundaries|Read Completion Boundary")
rule(r"(PT|RT|FT|GT)-TL-08", "tl_cpl", "1.0", r"Completion headers must supply the same values for the Requester ID, Tag, Attribute")
rule(r"(PT|RT|FT)-FL-01|GT-FL-03", "tl_flr", "2.0", r"Function Level Reset")
rule(r"(PT|RT|FT)-FL-06|(PT|RT|FT)-VF-0[1-4]", "tl_sriov", "4.0", r"Virtual Function", eff="3.0", note="SR-IOV: companion specification before Base 4.0; applied from 3.0 (see CS-SRIOV-01)")
rule(r"(PT|RT|FT)-RP-0[23]", "tl_rp", "1.0", r"Type 1 Configuration Space Header")
rule(r"RT-PT-01", "tl_ptm", "4.0", r"Precision Time Measurement")
topic("ptm_ctl", "PTM Control register (PTM Enable)", r"^PTM Control Register")
topic("ptm_req", "PTM Requester role", r"^PTM Requester Role$")
rule(r"RT-PT-02", "ptm_ctl", "4.0", r"PTM Enable")
rule(r"RT-PT-04", "ptm_req", "4.0", r"PTM Master Time")
topic("fcr", "Flow Control Rules (Transmitter gating)", r"^Flow Control Rules$", r60="2.6.1")
rule(r"RT-CR-10", "fcr", "1.0", r"Transmitter gating")
topic("hpcc", "Hot-Plug Command Completed", r"^Command Completed Events$", r10="5.8.11")
rule(r"RT-HP-02", "hpcc", "1.0", r"Command Completed")
rule(r"(PT|RT|FT)-BP-0[67]", "tl_ecrc", "1.0", r"ECRC")


# ------------------------------------------------------------------------------------------------------------------------------
# Configuration space rules (pcie4-carc cfgrules)
# ------------------------------------------------------------------------------------------------------------------------------
topic("c_hdr", "Type 0/1 common configuration space", r"^Type 0/1 Common Configuration Space$")
topic("c_pm", "PCI Power Management capability structure", r"^PCI Power Management Capability Structure$", r20="7.6")
topic("c_msi", "MSI and MSI-X capability structures", r"^MSI (and MSI-X )?Capability Structures?$")
topic("c_pcie", "PCI Express capability structure", r"^PCI Express Capability Structure$", r10="5.8")
topic("c_devctl", "Device Control register", r"^Device Control Register$|^Device Control Register \(Offset 08h\)$")
topic("c_linkcap", "Link Capabilities register", r"^Link Capabilities Register")
topic("c_linkcap2", "Link Capabilities 2 register", r"^Link Capabilities 2 Register")
topic("c_linkstat", "Link Status register", r"^Link Status Register")
topic("c_linkctl2", "Link Control 2 register", r"^Link Control 2 Register")
topic("c_devctl2", "Device Control 2 register", r"^Device Control 2 Register")
topic("c_msix", "MSI-X capability and table structure", r"^MSI-X Capability and Table Structure$|^MSI and MSI-X Capability Structures$")
topic("c_ext", "Extended capabilities in configuration space", r"^Extended Capabilities in Configuration Space$")
topic("c_dsn", "Device Serial Number extended capability", r"^Device Serial Number Extended Capability", r10="5.9.3", r20="7.9.3")
topic("c_ari", "ARI extended capability", r"^ARI Extended Capability$", r30="7.8.7", r40="7.8.7")
topic("c_sriov", "SR-IOV extended capability", r"^SR-IOV Extended Capability$")
topic("c_flr", "Function Level Reset", r"^Function.Level Reset \(FLR\)$")
rule(r"CS-HDR-0[1-46]|CS-CAP-01", "c_hdr", "1.0", r"Header Type|Capabilities Pointer")
topic("c_bar", "Base Address Registers", r"^Base Address Registers")
rule(r"CS-HDR-05", "c_bar", "1.0", r"Base Address Register", explicit={10: "5.5.2"})
rule(r"CS-PM-01", "c_pm", "1.0", r"No_Soft_Reset")
rule(r"CS-MSI-01", "c_msi", "1.0", r"MSI Capability", explicit={10: "5.7"})
rule(r"CS-PCIE-01", "c_pcie", "1.0", r"Capability Version", chg=[("2.0", "Capability Version is 2h (1h in 1.0); software must accept higher versions", r"hardwired to 2h")])
rule(r"CS-PCIE-0[23]", "c_devctl", "1.0", r"Extended Tag Field Enable|Phantom Functions",
     chg=[("2.0", "Initiate Function Level Reset (bit 15) is added to Device Control (FLR Capable in Device Capabilities)", r"Initiate Function Level Reset")])
rule(r"CS-PCIE-04", "c_linkcap", "1.0", r"Maximum Link Speed|Maximum Link Width",
     chg=[("2.0", "Maximum Link Speed 0010b = 5.0 GT/s", r"0010b"),
          ("3.0", "ASPM Optionality Compliance bit; Maximum Link Speed 0011b = 8.0 GT/s", r"ASPM Optionality Compliance")])
rule(r"CS-PCIE-05", "c_linkcap2", "3.0", r"Supported Link Speeds Vector",
     note="Link Capabilities 2 exists from 2.0 (cross-Link equalization / Retimer fields come later); the Supported Link Speeds Vector first appears in 3.0")
rule(r"CS-PCIE-06", "c_linkstat", "1.0", r"Current Link Speed|Negotiated Link Width")
rule(r"CS-PCIE-07", "c_linkctl2", "2.0", r"Target Link Speed")
rule(r"CS-PCIE-08", "c_devctl2", "2.0", r"Completion Timeout Value",
     chg=[("4.0", "10-Bit Tag Requester Enable (bit 12) is added to Device Control 2", r"10-Bit Tag Requester Enable")])
rule(r"CS-MSIX-01", "c_msix", "2.0", r"MSI-X")
topic("c_exth", "PCI Express Extended Capability Header", r"^PCI Express Extended Capability Header$", r10="5.9.1", r20="7.9.1", r30="7.9.1")
rule(r"CS-EXT-01", "c_exth", "1.0", r"Next Capability Offset")
rule(r"CS-EXT-02", "c_dsn", "1.0", r"Device Serial Number")
rule(r"CS-EXT-03", "c_ari", "3.0", r"Alternative Routing-ID")
rule(r"CS-SRIOV-0[123]", "c_sriov", "4.0", r"First VF Offset", eff="3.0", note="SR-IOV is a companion specification (2007) before it is in the Base text of 4.0; cores built to Base 3.0 (PG023-era) implement it, so the checkers apply the rule from 3.0")
rule(r"CS-FLR-01", "c_flr", "2.0", r"Function Level Reset")


# ------------------------------------------------------------------------------------------------------------------------------
# PIPE interface rules (PIPE Rev 7.1): not Base rules; only the Base revision that first needs the feature is recorded
# ------------------------------------------------------------------------------------------------------------------------------
vtopic("pipe_if", "PIPE interface (Rev 7.1), no Base text")
topic("pipe_det", "Receiver detection (Detect LTSSM state)", r"^Detect$", r10="4.2.6.1")
topic("pipe_rate", "Link data rate negotiation", r"^Link Data Rate Negotiation$", r10="4.2.4.7")
topic("pipe_l1ss", "L1 PM Substates", r"^L1 PM Substates$")
topic("pipe_eq", "Link Equalization Procedure (PIPE equalization registers)", r"^Link Equalization Procedure")
topic("pipe_mrg", "Lane Margining at Receiver", r"^Lane Margining at Receiver$")
topic("pipe_beacon", "Beacon", r"^Beacon$", r40="4.2.7.8", r50="4.2.7.8", r60="4.2.7.8")
PI = dict(kind="pipe")
topic("dq", "Detect.Quiet", r"^Detect\.Quiet$")
topic("pa", "Polling.Active", r"^Polling\.Active$")
rule(r"PIPE-POL-01", "pa", "2.0", r"after a 24 ms timeout the next state is", note="the Polling.Active timeout is a Base LTSSM rule observed on the PIPE pins (like PIPE-DET-04): 24 ms from Base 2.0; Base 1.0 has none, so the rule does not exist there")
rule(r"PIPE-DET-04", "dq", "1.0", r"Detect\.Active after a (64|12) ms timeout",
     chg=[("2.0", "the Detect.Quiet timeout is 12 ms (64 ms in 1.0) and Electrical Idle being broken also leaves the state", r"Detect\.Active after a 12 ms timeout"),
          ("6.0", "Electrical Idle Exit (not Electrical Idle broken) on any Lane leaves Detect.Quiet", r"12 ms timeout or if Electrical Idle Exit is detected")])
rule(r"PIPE-(RST-0[12]|STA-0[123]|PWR-0[1234]|RATE-0[13]|DET-0[123]|EI-01|DV-02|RX-0[123]|MB-0[1-8]|EB-0[234]|LPB-0[12]|LNK-01)", "pipe_if", "1.0",
     note="PIPE interface rule; no Base text and no Base revision dependency", **PI)
rule(r"PIPE-DV-0[13]", "pipe_if", "3.0", note="TxDataValid / RxDataValid cadence: needed from 8.0 GT/s (128b/130b with a PCLK narrower than the data), Base 3.0", **PI)
rule(r"PIPE-RATE-02", "pipe_rate", "1.0", r"2\.5 GT/s|2\.5 Gb/s",
     chg=[("2.0", "5.0 GT/s is a defined rate (Rate encoding 01b)", r"5\.0 GT/s"),
          ("3.0", "8.0 GT/s is a defined rate (Rate encoding 10b)", r"8\.0 GT/s"),
          ("4.0", "16.0 GT/s is a defined rate", r"16\.0 GT/s"),
          ("5.0", "32.0 GT/s is a defined rate", r"32\.0 GT/s"),
          ("6.0", "64.0 GT/s is a defined rate", r"64\.0 GT/s")], **PI)
rule(r"PIPE-BCN-0[12]", "pipe_beacon", "1.0", r"Beacon", note="the Beacon text moves from the electrical chapter (4.3) to the LTSSM L2 state after 3.0; the mechanism is optional in every revision", **PI)
rule(r"PIPE-ASY-0[12]", "pipe_l1ss", "4.0", r"L1 PM Substates", **PI)
rule(r"PIPE-REG-(0[1-9]|1[0-2]|16)", "pipe_eq", "3.0", r"Equalization Control", **PI)
rule(r"PIPE-REG-1[345]", "pipe_mrg", "4.0", r"Lane Margining", **PI)
