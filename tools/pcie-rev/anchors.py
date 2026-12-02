# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Per-rule evidence of docs/ref/pcie-versions.md (consumed by gen.py).

Every rule that has Base Specification text has its own entry here: `rx`, a regex that matches the rule's OWN normative sentence (not the first
mention of its feature) in the revision that introduces the rule and in no earlier revision. gen.py stores the matched sentence as the rule's
quote and the regex as its `anchor`, and fails when two rules end up on one sentence (or one regex) unless the spec sentence genuinely covers
both and they are listed together in SHARED, with the reason.

An entry may also carry (overriding the group assignment of spec.py): `intro` / `eff` (the per-rule reading of the revision), `chg` (the
rule's own change entries: (revision, what, regex[, "removed"])), `note`, `late_ok` (the text exists only in a figure or table the extract
does not carry, or in a later wording: the anchor first matches after `intro`), `explicit` (clause per revision), `clause_waive`.
"""

A = {}
SHARED = []   # (ids, reason)


def a(rid, rx, **kw):
    assert rid not in A, rid
    A[rid] = dict(rx=rx, **kw)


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
a("PHY-OS-03", r"Electrical Idle Ordered Set \(EIOS\) for 8\.0 GT/s and Above Data Rates Symbol Numbers Value", late_ok=True)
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
a("PHY-LBK-05", r"the equalization procedure is only performed on the Lane under test")
a("PHY-LBK-06", r"If Loopback\.Entry was entered from Recovery\.Equalization, the EC field of the transmitted TS1 Ordered Sets must be set to 00b")
a("PHY-LBK-07", r"A Loopback Slave that entered Loopback\.Active from Recovery\.Equalization must transmit")
a("PHY-LBK-08", r"not under test if the transmit_modified_compliance_pattern_in_loopback variable is set to 1b")
a("PHY-TS-04", r"A precoding request must be made by setting Transmitter Precode Request in the EQ TS2")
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
a("PHY6-DLP-02", r"Explicit Sequence Number Flit A Payload Flit or NOP Flit with Replay Command 00b")
a("PHY6-DLP-03", r"Receivers are permitted to check for the following Flit errors:\W+Reserved value of Flit Usage")
a("PHY6-DLP-04", r"IDLE Flits are only sent after the Control SKP Ordered Set following the SDS Ordered Set Sequence")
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
a("PHY-RTF-14", r"Lane De-skew is achieved on all Lanes that received two consecutive TS1")
a("PHY-RTF-15", r"Retimer latency shall be less than the following limit, when not operating in SRIS",
  chg=[("5.0", "a 32.0 GT/s row (256 Symbol Times) is added", r"Maximum Latency 32 32 64 128 256"),
       ("6.0", "a 64.0 GT/s row (512 Symbol Times) is added", r"Maximum Latency 32 32 64 128 256 512")])
a("PHY-RTF-16", r"Retimer latency must be less than the following limit for the current supported Max_Payload_Size, with SRIS",
  chg=[("5.0", "32.0 GT/s columns are added to the SRIS table", r"Retimer Latency Limit SRIS"),
       ("6.0", "64.0 GT/s columns are added to the SRIS table", r"Retimer Latency Limit SRIS")])
