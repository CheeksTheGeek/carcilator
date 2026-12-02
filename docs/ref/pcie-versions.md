<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. GENERATED from crates/pcie-rev (data.rs, limits.rs) by `cargo run -p pcie-rev --example gen_doc`; do not edit. Data summarised from the PCI Express Base Specification revisions 1.0 to 6.0 (PCI-SIG) with short cited quotes only; the specification text is licensed and is not reproduced. -->

# PCIe Base Specification version history of every PCIe rule

Every rule ID of the PCIe catalogues (lane, Retimer, Flit, PIPE, TL, P-tile, R-tile, configuration space) has an entry below: the Base revision that introduced it,
its clause in each revision, and the later revisions that changed its text, limit or applicability. The checkers take a `spec_rev` setting (`pcie_rev::SpecRev`, default 6.0,
behaviour at the default identical to before): a rule that did not exist at the chosen revision is off, a limit that changed takes the revision's value.

Revisions read: Base 1.0, 2.0, 3.0, 4.0, 5.0 (full text extracts in `/mnt/ssd/carc-models-specs/pcie-base/versions/`) and 6.0 (`.../tl/pcie6.txt`). Base 1.1 and the 2.1 / 3.1 / 4.0a-type point releases are not in the text set: `spec_rev 1.1` is rejected, a Gen1 core built to 1.1 is checked at 1.0 and the gap is a decision below; an ECN that a later full revision contains (AtomicOp, TLP Prefix, LTR, OBFF: ECNs to 2.1, in 3.0) is dated at the revision that contains it.

Evidence: `tools/pcie-rev/gen.py` looks the rule's section up by heading title in the text of each revision (the clause columns), checks the rule's OWN normative sentence (`anchor`, one regex per rule in `tools/pcie-rev/anchors.py`) against every revision (the quote column is the first match in the introducing revision; the generator fails if the anchor is absent there or present earlier, unless the rule is marked as having its text in a later wording, a table or a figure; it also fails when two rules end on the same sentence unless the specification sentence genuinely covers both and they are declared as sharing it: the changes column then says `shares its sentence with ...`). A PIPE or interface-guide rule has no Base sentence of its own: where Base defines the behaviour at the pins (Detect.Quiet, Beacon, equalization coefficients, L1 substates, Lane Margining) it is anchored like a Base rule, otherwise the quote column shows `feature` evidence, the Base text that first mentions the feature the rule needs (it dates `from`, it is not the rule's text) and checks the text of every change entry in the revision it names (a removal: present in the previous revision, absent in this one). `tools/pcie-rev/sect.py` is the manual probe.

Notation: `-` = the rule does not exist in that revision. `kind`: **base** = a rule of the Base Specification; **pipe** = a rule of the PIPE interface specification (Rev 7.1), only the Base revision that first needs the feature is recorded; **vendor** = a rule of an interface guide (Xilinx PG213, Intel Avalon-ST), the revision of the underlying feature, 1.0 where the rule has no Base text; pipe and vendor rules are never switched by `spec_rev` (their `from` is informational); **model** = defined by this model.

## Summary

| revision | rules introduced (all kinds) | of which Base rules |
|---|---|---|
| 1.0 | 262 | 70 |
| 2.0 | 19 | 19 |
| 3.0 | 52 | 37 |
| 4.0 | 71 | 66 |
| 5.0 | 6 | 6 |
| 6.0 | 108 | 108 |

518 rules in total; 24 carry at least one change entry.

## Limits that differ between revisions (`SpecRev::limits`)

| limit | 1.0 | 2.0 | 3.0 | 4.0 | 5.0 | 6.0 | source |
|---|---|---|---|---|---|---|---|
| highest data rate (GT/s) | 2.5 | 5 | 8 | 16 | 32 | 64 | Link Data Rate Negotiation: 4.2.4.7 (1.0), 4.2.4.8 (2.0), 4.2.4.9 (3.0, 4.0), 4.2.4.10 (5.0), 4.2.5.10 (6.0); "5.0 GT/s" first in 2.0, "8.0 GT/s" in 3.0, "16.0 GT/s" in 4.0, "32.0 GT/s" in 5.0, "64.0 GT/s" in 6.0 |
| Detect.Quiet timeout (ms) | 64 | 12 | 12 | 12 | 12 | 12 | Detect.Quiet: 4.2.6.1.1 (1.0 to 5.0), 4.2.7.1.1 (6.0); 1.0 "Next state is Detect.Active after a 64 ms timeout", 2.0 "after a 12 ms timeout or if Electrical Idle is broken" |
| Polling.Active timeout (ms) | none | 24 | 24 | 24 | 24 | 24 | Polling.Active: 4.2.6.2.2 (1.0), 4.2.6.2.1 (2.0 to 5.0), 4.2.7.2.1 (6.0); 2.0 "after a 24 ms timeout the next state is" |
| Completion Timeout must not expire before | 10 ms | 50 us | 50 us | 50 us | 50 us | 50 us | Completion Timeout Mechanism: 2.12 (1.0) / 2.8 (2.0 on); 1.0 "must not expire ... in less than 10 ms", 2.0 Device Control 2 "Default range: 50 us to 50 ms" |
| Completion Timeout must expire by (ms) | 50 | 50 | 50 | 50 | 50 | 50 | 1.0 "must expire if a Request is not completed in 50 ms"; 6.0 Flit Mode Functions "40 ms to 50 ms" (Device Control 2, 7.5.3.16) |
| Completion Timeout ranges A to D programmable | false | true | true | true | true | true | Device Control 2 / Device Capabilities 2: 7.8.16 (2.0); "Range A: 50 us to 10 ms" first in 2.0 |
| Tag bits a Requester can use | 8 | 8 | 8 | 10 | 10 | 10 | Extended Tag Field Enable (8 bit) in every revision; "10-Bit Tag Requester Enable" first in 4.0 (Device Control 2 bit 12) |
| PCI Express Capability Version | 1 | 2 | 2 | 2 | 2 | 2 | PCI Express Capabilities Register: 5.8.2 (1.0) 7.8.2 (2.0, 3.0) 7.5.3.2 (4.0 on); 1.0 "Must be 1h for this specification", 2.0 "hardwired to 2h" |
| SKP Ordered Set interval at 8b/10b (Symbol Times) | 1180 to 1538 | 1180 to 1538 | 1180 to 1538 | 1180 to 1538 | 1180 to 1538 | 1180 to 1538 | Clock Tolerance Compensation: 4.2.7 (1.0 on); "scheduled for insertion at an interval between 1180 and 1538 Symbol Times" in every revision |
| SKP Ordered Set interval at 128b/130b (blocks) | none | none | 370 to 375 | 370 to 375 | 370 to 375 | 370 to 375 | Clock Tolerance Compensation: 4.2.7.3 (3.0 on); "370 to 375 blocks when using 128b/130b encoding" first in 3.0 |
| x12 and x32 are Link widths | true | true | true | true | true | false | Link Width and Lane Sequence Negotiation: 4.2.4.8 (1.0) .. 4.2.4.11 (5.0); "x8, x12, x16, and x32 Links" present in 1.0 to 5.0, absent in 6.0 |

Data rates (`SPEC_RATES`, 0.1 GT/s): 2.5 from 1.0, 5 from 2.0, 8 from 3.0, 16 from 4.0, 32 from 5.0, 64 from 6.0.

Message codes of the fixed-definition rule (`MSG_CODES`; Tables 2-xx "Message Codes"): all of INTx, PM, error, Unlock, Set_Slot_Power_Limit are 1.0; LTR (0x10) from 3.0, OBFF (0x12) from 3.0.

## Lane checker: 8b/10b, 128b/130b, training sets, loopback, compliance, Retimer lane rules

Source: `crates/pcievhost/src/specphy` (`checker.rs`, `checker8.rs`, `retfwd.rs`, `retltssm.rs`), `docs/ref/pcie-phy/rules.md`. 90 rules.

| id | kind | from | 1.0 | 2.0 | 3.0 | 4.0 | 5.0 | 6.0 | quote of the introducing text | changes |
|---|---|---|---|---|---|---|---|---|---|---|
| PHY-BLK-01 | base | 3.0 | - | - | 4.2.2.1 | 4.2.2.1 | 4.2.2.1 | 4.2.2.1 | " When using 128b/130b encoding, the Transmitter sends one EIEOS followed by one SDS Ordered Set on all configured Lanes." |  |
| PHY-BLK-02 | base | 3.0 | - | - | 4.2.2.3 | 4.2.2.3 | 4.2.2.3 | 4.2.2.3 | "Following the final EIEOS, an SDS Ordered Set is transmitted to help the receiver perform de-skew and to indicate the transition from Ordered Sets to " |  |
| PHY-BLK-03 | base | 3.0 | - | - | 4.2.2.1 | 4.2.2.1 | 4.2.2.1 | 4.2.2.1 | "A Data Stream starts with the first Symbol of the Data Block that follows an SDS Ordered Set." |  |
| PHY-CMP-01 | base | 3.0 | - | - | 4.2.10 | 4.2.10 | 4.2.10 | 4.2.11 | "One block with a Sync Header of 01b followed by a 128-bit unscrambled payload of 64 1’s followed by 64 0’s 2." |  |
| PHY-CMP-02 | base | 3.0 | - | - | 4.2.10 | 4.2.10 | 4.2.10 | 4.2.11 | "55h FFh 00h Symbol 15 00h 55h FFh FFh FFh 55h FFh 00h Key: P: Indicates the 4-bit encoding of the Transmitter preset being used." |  |
| PHY-CMP-03 | base | 3.0 | - | - | 4.2.10 | 4.2.10 | 4.2.10 | 4.2.11 | "Compliance Pattern in 128b/130b Encoding The compliance pattern consists of the following repeating sequence of 36 Blocks 1." |  |
| PHY-CMP-04 | base | 3.0 | - | - | 4.2.10 | 4.2.10 | 4.2.10 | 4.2.11 | "The payload in each Data Block is the output of the scrambler in that Lane (i.e., input data is 0b)." |  |
| PHY-CMP-05 | base | 3.0 | - | - | 4.2.11 | 4.2.11 | 4.2.11 | 4.2.12 | "255 sets of the following sequence: i." |  |
| PHY-CMP-06 | base | 4.0 | - | - | - | 4.2.12 | 4.2.12 | 4.2.13 | "4.2.12 Jitter Measurement Pattern in 128b/130b The jitter measurement pattern consists of repeating the following Block:" |  |
| PHY-CMP-07 | base | 1.0 | 4.2.8 | 4.2.8 | 4.2.8 | 4.2.8 | 4.2.8 | 4.2.9 | "The compliance pattern consists of the sequence of 8b/10b symbols K28.5, D21.5, K28.5, and D10.2 repeating." | 2.0: the Modified Compliance Pattern is added (Polling.Compliance entered from Polling.Active) ("Enter Modified Compliance – When this bit is set to 1b, the RWS/RsvdP device transmits Modified Compliance Pattern if the LTSSM (see enters Polling.Co") |
| PHY-CMP-08 | base | 2.0 | - | 4.2.9 | 4.2.9 | 4.2.9 | 4.2.9 | 4.2.10 | "Modified Compliance Pattern The Modified Compliance Pattern consists of the same basic Compliance Pattern sequence (see Section 4.2.8) with one change" |  |
| PHY-EDS-01 | base | 3.0 | - | - | 4.2.2.3 | 4.2.2.3 | 4.2.2.3 | 4.2.2.3 | " To end a Data Stream: • Transmit an EDS Token in the last DW of the current Data Block, followed in the next block by an EIOS or an EIEOS." |  |
| PHY-EDS-02 | base | 3.0 | - | - | 4.2.2.3 | 4.2.2.3 | 4.2.2.3 | 4.2.2.3 | "Receiving a Data Block on any Lane when the previous block contained an EDS Token is a Framing Error." |  |
| PHY-EDS-03 | base | 3.0 | - | - | 4.2.2.3 | 4.2.2.3 | 4.2.2.3 | 4.2.2.3 | "An EDS Token can be transmitted after an IDL Token in the same Symbol Time, since it must be transmitted in the last DW of a Block." |  |
| PHY-EI-01 | base | 1.0 | 4.2.1.2 | 4.2.4.2 | 4.2.4.2 | 4.2.4.2 | 4.2.4.3 | 4.2.5.3 | "Before a transmitter enters Electrical Idle, it must send the Electrical Idle ordered-set, a K28.5 (COM) followed by three K28.3 (IDL)(see Table 4-4)." |  |
| PHY-EQ-01 | base | 3.0 | - | - | 4.2.6.4.2 | 4.2.6.4.2 | 4.2.6.4.2 | 4.2.7.4.2 | "When operating at the 8.0 GT/s data rate, the Phase information is transmitted using the Equalization Control (EC) field in the TS1 Ordered Sets." |  |
| PHY-LBK-01 | base | 1.0 | 4.2.6.10 | 4.2.6.10 | 4.2.6.10 | 4.2.6.10 | 4.2.6.10 | 4.2.7.10 | "Loopback is entered whenever two consecutive TS1 or TS2 ordered-sets are received with the loopback bit set." |  |
| PHY-LBK-02 | base | 2.0 | - | 4.2.6.10 | 4.2.6.10 | 4.2.6.10 | 4.2.6.10 | 4.2.7.10 | "The loopback master must transmit 16 consecutive TS1 Ordered Sets with the Data Rate field and the Selectable De-emphasis bit (Symbol 4 bit 6) identic" |  |
| PHY-LBK-03 | base | 2.0 | - | 4.2.6.10 | 4.2.6.10 | 4.2.6.10 | 4.2.6.10 | 4.2.7.10 | "Loopback.Exit  The loopback master sends an EIOS for components that support only the 2.5 GT/s data rate and eight consecutive sets of EIOSs for comp" |  |
| PHY-LBK-04 | base | 2.0 | - | 4.2.6.10 | 4.2.6.10 | 4.2.6.10 | 4.2.6.10 | 4.2.7.10 | "The loopback slave must send an EIOS and immediately go to Electrical Idle for 2 ms." |  |
| PHY-LBK-05 | base | 5.0 | - | - | - | - | 4.2.6.10 | 4.2.7.10 | "When perform_equalization_for_loopback is 1b, the equalization procedure is only performed on the Lane under test." |  |
| PHY-LBK-06 | base | 5.0 | - | - | - | - | 4.2.6.10 | 4.2.7.10 | "If Loopback.Entry was entered from Recovery.Equalization, the EC field of the transmitted TS1 Ordered Sets must be set to 00b." |  |
| PHY-LBK-07 | base | 5.0 | - | - | - | - | 4.2.6.10 | 4.2.7.10 | "A Loopback Slave that entered Loopback.Active from Recovery.Equalization must transmit the Modified Compliance Pattern on all Lanes that detected" |  |
| PHY-LBK-08 | base | 5.0 | - | - | - | - | 4.2.6.10 | 4.2.7.10 | "all Lanes that detected Receivers in Detect.Active but are not under test if the transmit_modified_compliance_pattern_in_loopback variable is set to 1" |  |
| PHY-OS-01 | base | 3.0 | - | - | 4.2.2.2 | 4.2.2.2 | 4.2.2.2 | 4.2.2.2 | "Block Alignment During Link training, the 130 bits of the Electrical Idle Exit Ordered Set (EIEOS) are a unique bit pattern that Receivers use to dete" |  |
| PHY-OS-02 | base | 3.0 | - | - | 4.2.2.2 | 4.2.2.2 | 4.2.2.2 | 4.2.2.2 | "Ordered Set Blocks An Ordered Set Block contains a Sync Header followed by one Ordered Set." |  |
| PHY-OS-03 | base | 3.0 | - | - | 4.2.2.2 | 4.2.2.2 | 4.2.2.2 | 4.2.2.2 | "ol alignment 1 K28.3 IDL 2 K28.3 IDL 3 K28.3 IDL Table 4-8: Electrical Idle Ordered Set (EIOS) for 8.0 GT/s and Above Data Rates Symbol Numbers Value " |  |
| PHY-RT-01 | base | 4.0 | - | - | - | 4.2.4.1 | 4.2.4.1 | 4.2.5.1 | "served in other data rates Bit 3 = 0b, Deassert Bit 3 = 1b, Assert Bit 4 – Retimer Present in 2.5 GT/s data rate." |  |
| PHY-RT-02 | base | 4.0 | - | - | - | 4.2.4.1 | 4.2.4.1 | 4.2.5.1 | "The TS1 Ordered Set’s Retimer Equalization Extend bit is always set to 0b when transmitted by an Upstream Port or Downstream Port." |  |
| PHY-RT-03 | base | 4.0 | - | - | - | 4.3.6.7 | 4.3.6.7 | 4.3.6.7 | "Two Retimers Present: If the Retimer supports 16.0 GT/s, then when operating at 2.5 GT/s, the Retimer must set the Two Retimers Present bit of all for" | shares its sentence with PHY-RTF-06 |
| PHY-RT-04 | base | 4.0 | - | - | - | 4.3.6.7 | 4.3.6.7 | 4.3.6.7 | "Implementations with the Retimer Presence Detect Supported bit of the Link Capabilities 2 register set to 1b must also receive the eight consecutive T" |  |
| PHY-RTF-01 | base | 4.0 | - | - | - | 4.3.6.7 | 4.3.6.7 | 4.3.6.7 | "The Retimer shall not modify any fields except those specifically allowed/required for modification in this specification." |  |
| PHY-RTF-02 | base | 4.0 | - | - | - | 4.3.6.7 | 4.3.6.7 | 4.3.6.7 | "FS: the Retimer shall overwrite the FS field in TS1 Ordered Sets transmitted in both directions." |  |
| PHY-RTF-03 | base | 4.0 | - | - | - | 4.3.6.7 | 4.3.6.7 | 4.3.6.7 | "Transmitter Preset: the Retimer shall overwrite the Transmitter Preset field in TS1 Ordered Sets transmitted in both directions." |  |
| PHY-RTF-04 | base | 4.0 | - | - | - | 4.3.6.7 | 4.3.6.7 | 4.3.6.7 | "The Data Rate Identifier: The Retimer must set the Data Rate Supported bits of the Data Rate Identifier Symbol consistent with the data rates advertis" |  |
| PHY-RTF-05 | base | 4.0 | - | - | - | 4.3.6.7 | 4.3.6.7 | 4.3.6.7 | "Retimer Present: When operating at 2.5 GT/s, the Retimer must set the Retimer Present bit of all forwarded TS2 and EQ TS2 Ordered Sets to 1b." |  |
| PHY-RTF-06 | base | 4.0 | - | - | - | 4.3.6.7 | 4.3.6.7 | 4.3.6.7 | "Two Retimers Present: If the Retimer supports 16.0 GT/s, then when operating at 2.5 GT/s, the Retimer must set the Two Retimers Present bit of all for" | shares its sentence with PHY-RT-03 |
| PHY-RTF-07 | base | 4.0 | - | - | - | 4.3.6.7 | 4.3.6.7 | 4.3.6.7 | "Loopback: When optionally supporting Slave Loopback in Execution mode, the Loopback bit must be cleared to 0b when forwarding training sets." |  |
| PHY-RTF-08 | base | 5.0 | - | - | - | - | 4.3.6.7 | 4.3.6.7 | "Enhanced Link Behavior Control: If the Retimer supports 32.0 GT/s, then when operating at 2.5GT/s, the Retimer must set the Enhanced Link Behavior Con" |  |
| PHY-RTF-09 | base | 4.0 | - | - | - | 4.3.6.7 | 4.3.6.7 | 4.3.6.7 | "Parity: the Retimer shall overwrite the Parity bit of forwarded TS1 Ordered Sets." |  |
| PHY-RTF-10 | base | 4.0 | - | - | - | 4.3.6.7 | 4.3.6.7 | 4.3.6.7 | "SKP Ordered Set: The Retimer is permitted to adjust the length of SKP Ordered Sets transmitted in both directions." |  |
| PHY-RTF-11 | base | 4.0 | - | - | - | 4.3.6.7 | 4.3.6.7 | 4.3.6.7 | "The Retimer is permitted to do the following: o overwrite the Transmitter Preset in EQ TS1 Ordered Sets in either direction o overwrite the 8.0 GT/s T" |  |
| PHY-RTF-12 | base | 4.0 | - | - | - | 4.3.6.5 | 4.3.6.5 | 4.3.6.5 | "If an EIOS is received on a Lane, then the EIOSQ is forwarded on that Lane and only that Lane places its Transmitter in Electrical Idle." |  |
| PHY-RTF-13 | base | 4.0 | - | - | - | 4.3.6.7 | 4.3.6.7 | 4.3.6.7 | "Control SKP Ordered Set: The Retimer must modify the First Retimer Data Parity, or the Second Retimer Data Parity, of the Control SKP Ordered Set when" |  |
| PHY-RTF-14 | base | 4.0 | - | - | - | 4.3.6 | 4.3.6 | 4.3.6 | "Lane De-skew is achieved on all Lanes that received two consecutive TS1 or two consecutive TS2 Ordered Sets." |  |
| PHY-RTF-15 | base | 4.0 | - | - | - | 4.3.8.2 | 4.3.8.2 | 4.3.8.2 | "4.3.8.2 Maximum Limit on Retimer Latency Retimer latency shall be less than the following limit, when not operating in SRIS." | 5.0: a 32.0 GT/s row (256 Symbol Times) is added ("ymbol times) 2.5 GT/s 5.0 GT/s 8.0 GT/s 16.0 GT/s 32.0 GT/s Maximum Latency 32 32 64 128 256 4.3.8.3 Impacts on Upstream and Downstream Ports Retimers"); 6.0: a 64.0 GT/s row (512 Symbol Times) is added ("Table 4-66 Retimer Latency Limit not SRIS (Symbol § times) 2.5 GT/s 5.0 GT/s 8.0 GT/s 16.0 GT/s 32.0 GT/s 64.0 GT/s Maximum Latency 32 32 64 128 256 5") |
| PHY-RTF-16 | base | 4.0 | - | - | - | 4.3.8.2 | 4.3.8.2 | 4.3.8.2 | "Retimer latency must be less than the following limit for the current supported Max_Payload_Size, with SRIS." | 5.0: a 32.0 GT/s column is added to the SRIS table ("Table 4-30 Retimer Latency Limit SRIS (Symbol times) Max_Payload_Size 2.5 GT/s 5.0 GT/s 8.0 GT/s 16.0 GT/s 32.0 GT/s 128 Bytes 34 (max) 34 (max) 66 (m"); 6.0: a 64.0 GT/s column is added to the SRIS table ("Table 4-67 Retimer Latency Limit SRIS§(Symbol times) Max_Payload_Size 2.5 GT/s 5.0 GT/s 8.0 GT/s 16.0 GT/s 32.0 GT/s 64.0 GT/s 128 Bytes 34 (max) 34 (") |
| PHY-RTX-01 | base | 4.0 | - | - | - | 4.3.6 | 4.3.6 | 4.3.6 | "If any Lane on the Upstream Pseudo Port receives two consecutive TS1 Ordered Sets with the EC field equal to 10b, when using 128b/130b encoding, then " |  |
| PHY-RTX-02 | base | 4.0 | - | - | - | 4.3.7.2 | 4.3.7.2 | 4.3.7.2 | "If the data rate of operation is 16.0 GT/s, the Retimer Equalization Extend bit of the transmitted TS1 Ordered Sets is set to 1b when the Upstream Pse" |  |
| PHY-RTX-03 | base | 4.0 | - | - | - | 4.3.7.2 | 4.3.7.2 | 4.3.7.2 | "If the data rate of operation is 8.0 GT/s, the next state is Phase 3 when the Downstream Pseudo Port has completed Phase 3 Active." |  |
| PHY-RTX-04 | base | 4.0 | - | - | - | 4.3.7.2 | 4.3.7.2 | 4.3.7.2 | "The transmitter switches to Forwarding mode when the Upstream Pseudo Port exits Phase 3." |  |
| PHY-RTX-05 | base | 4.0 | - | - | - | 4.3.7.2 | 4.3.7.2 | 4.3.7.2 | "Else, next state is Force Timeout after a timeout of 22 ms with a tolerance of -0 ms and +1.0 ms." |  |
| PHY-RTX-06 | base | 4.0 | - | - | - | 4.3.7.2.3 | 4.3.7.2.3 | 4.3.7.2.3 | "The Electrical Idle Exit Pattern described in section 4.3.6.3 is transmitted by both Pseudo Ports at the current data rate for a minimum of 1.0 ms." |  |
| PHY-RTX-07 | base | 4.0 | - | - | - | 4.3.7.2.3 | 4.3.7.2.3 | 4.3.7.2.3 | "xit from Electrical Idle (see Table 4-21) on any Lane then, the Transmitters on all Lanes of the opposite Pseudo Port send an EIOSQ and are then place" |  |
| PHY-RTX-08 | base | 4.0 | - | - | - | 4.3.7.2.3 | 4.3.7.2.3 | 4.3.7.2.3 | "o The Transmitters of both Pseudo Ports must be in Electrical Idle for at least 6 μs, before forwarding data." |  |
| PHY-RTX-09 | base | 4.0 | - | - | - | 4.3.7.2.3 | 4.3.7.2.3 | 4.3.7.2.3 | "If both Paths have placed their Transmitters in Electrical Idle then, the RT_next_data_rate is set to the RT_error_data_rate, and the RT_error_data_ra" |  |
| PHY-RTX-10 | base | 4.0 | - | - | - | 4.3.7.3 | 4.3.7.3 | 4.3.7.3 | "The other Pseudo Port that is not the loopback slave, places its Transmitter in Electrical Idle, and ignores any data on its Receivers." |  |
| PHY-RTX-11 | base | 4.0 | - | - | - | 4.3.7.3 | 4.3.7.3 | 4.3.7.3 | "Maintain the Transmitter in Electrical Idle.  Set the data rate to 2.5 GT/s." |  |
| PHY-RTX-12 | base | 4.0 | - | - | - | 4.3.6 | 4.3.6 | 4.3.6 | "onsecutive TS2 Ordered Sets with the Loopback bit set to 1b then the Retimer enters Execution mode Slave Loopback, and follows Section 4.3.7.3." |  |
| PHY-RTX-13 | base | 4.0 | - | - | - | 4.3.7.1 | 4.3.7.1 | 4.3.7.1 | "If Pseudo Port B’s Receiver detection determines there are no Receivers attached on any Lanes, then the next state for both Pseudo Ports is CompLoadBo" |  |
| PHY-RTX-14 | base | 4.0 | - | - | - | 4.3.7.1 | 4.3.7.1 | 4.3.7.1 | "consecutive entry into CompLoadBoard advances the pattern), except that the Setting is not set to Setting #1 during Polling.Configuration." |  |
| PHY-RTX-15 | base | 4.0 | - | - | - | 4.3.7.1 | 4.3.7.1 | 4.3.7.1 | "Pseudo Port B: o If the Transmitter is transmitting at a rate other than 2.5 GT/s the Transmitter sends eight consecutive EIOS." |  |
| PHY-RTX-16 | base | 4.0 | - | - | - | 4.3.5 | 4.3.5 | 4.3.5 | "When switching between Forwarding and Execution modes, the Retimer must ensure that at least 16 TS1 Ordered Sets and at most 64 TS1 Ordered Sets are t" |  |
| PHY-RTX-17 | base | 4.0 | - | - | - | 4.3.5 | 4.3.5 | 4.3.5 | "4.0 Version 1.0 When switching to and from the Execution Link Equalization mode the Retimer must ensure a Transmitter does not send two SKP Ordered Se" |  |
| PHY-RTX-18 | base | 4.0 | - | - | - | 4.3.7.2.3 | 4.3.7.2.3 | 4.3.7.2.3 | "Else after a 48 ms timeout, the RT_next_data_rate is set to 2.5 GT/s and the RT_error_data_rate is set to 2.5 GT/s, on both Pseudo Ports, and the Reti" |  |
| PHY-RTX-19 | base | 4.0 | - | - | - | 4.3.7.1 | 4.3.7.1 | 4.3.7.1 | "level determined as described in Section 4.2.6.2.2, (i.e., each consecutive entry into CompLoadBoard advances the pattern), except that the Setting is" |  |
| PHY-RTX-20 | base | 4.0 | - | - | - | 4.3.7.1 | 4.3.7.1 | 4.3.7.1 | "o The Transmitter sends the Electrical Idle Exit pattern described in section 4.3.6.3, on the Lane(s) where Electrical Idle exit was detected on Pseud" |  |
| PHY-RTX-21 | base | 4.0 | - | - | - | 4.3.6 | 4.3.6 | 4.3.6 | "followed by a period of Electrical Idle, for less than 5 ms" |  |
| PHY-SDS-01 | base | 3.0 | - | - | 4.2.4.6 | 4.2.4.6 | 4.2.4.7 | 4.2.5.7 | "Table 4-13: SDS Ordered Set (for 8.0 GT/s and Above Data Rate) Symbol Number Value Description 0 E1 SDS Ordered Set Identifier 1-15 55h Body of SDS Or" |  |
| PHY-SDS-02 | base | 4.0 | - | - | - | 4.2.6.4.5 | 4.2.6.4.5 | 4.2.7.4.5 | "o If the data rate is 16.0 GT/s, the Transmitter sends one Control SKP Ordered Set followed immediately by one SDS Ordered Set on all configured Lanes" |  |
| PHY-SKP-01 | base | 3.0 | - | - | 4.2.7.2 | 4.2.7.2 | 4.2.7.2 | 4.2.8.2 | "Table 4-15: SKP Ordered Set with 128b/130b Encoding Symbol Number Value Description 0 through (4*N - 1) AAh SKP Symbol." |  |
| PHY-SKP-02 | base | 3.0 | - | - | 4.2.7.2 | 4.2.7.2 | 4.2.7.2 | 4.2.8.2 | "4*N + 1 00-FFh (i) If LTSSM state is Polling.Compliance: AAh (ii) Else if prior block was a Data Block: Bit[7] = Data Parity Bit[6:0] = LFSR[22:16] (i" |  |
| PHY-SKP-03 | base | 3.0 | - | - | 4.2.7.2 | 4.2.7.2 | 4.2.7.2 | 4.2.8.2 | "The Data Parity bit in Table 4-15 is the even parity of the payload of all the Data Blocks transmitted after scrambling since the last SDS Ordered Set" |  |
| PHY-SKP-04 | base | 3.0 | - | - | 4.2.7.3 | 4.2.7.3 | 4.2.7.3 | 4.2.8.4 | "1180 and 1538 Symbol Times  When using 128b/130b encoding: A SKP Ordered Set must be scheduled for transmission at an interval between 370 to 375 blo" |  |
| PHY-SKP-05 | base | 4.0 | - | - | - | 4.2.7.2 | 4.2.7.2 | 4.2.8.2 | "The rules for generating and checking the Margin CRC and Margin Parity are described in Section 4.2.1.3." |  |
| PHY-SKP-06 | base | 1.0 | 4.2.7 | 4.2.7 | 4.2.7.1 | 4.2.7.1 | 4.2.7.1 | 4.2.8.1 | "ed in Framing and Link Width and Lane ordering negotiations K28.0 SKP Skip Used for compensating for different bit rates for two communicating ports K" |  |
| PHY-SKP-07 | base | 1.0 | 4.2.7 | 4.2.7.1 | 4.2.7.3 | 4.2.7.3 | 4.2.7.3 | 4.2.8.4 | "The skip ordered-set shall be scheduled for insertion at an interval between 1180 and 1538 Symbol Times." |  |
| PHY-SKP-08 | base | 1.0 | 4.2.7 | 4.2.7.1 | 4.2.7.3 | 4.2.7.3 | 4.2.7.3 | 4.2.8.4 | "Scheduled SKIP ordered-sets shall be transmitted if a packet or ordered-set is not already in progress, otherwise they are accumulated and then insert" |  |
| PHY-SYNC-01 | base | 3.0 | - | - | 4.2.2.1 | 4.2.2.1 | 4.2.2.1 | 4.2.2.1 | "There are two valid Sync Header encodings: 10b and 01b." |  |
| PHY-SYNC-02 | base | 3.0 | - | - | 4.2.2.1 | 4.2.2.1 | 4.2.2.1 | 4.2.2.1 | "All Lanes of a multi-Lane Link must transmit Blocks with the same Sync Header simultaneously." |  |
| PHY-TOK-01 | base | 3.0 | - | - | 4.2.2.3 | 4.2.2.3 | 4.2.2.3 | 4.2.2.3 | "A Frame CRC or Frame Parity mismatch is a Framing Error." |  |
| PHY-TOK-02 | base | 3.0 | - | - | 4.2.2.3 | 4.2.2.3 | 4.2.2.3 | 4.2.2.3 | " The IDL Token must be transmitted on all Lanes when not transmitting a TLP, DLLP, or other Framing Token." |  |
| PHY-TOK-03 | base | 3.0 | - | - | 4.2.2.3 | 4.2.2.3 | 4.2.2.3 | 4.2.2.3 | "If the TLP is nullified, an EDB Token must be transmitted immediately following the TLP." |  |
| PHY-TOK-04 | base | 3.0 | - | - | 4.2.2.3 | 4.2.2.3 | 4.2.2.3 | 4.2.2.3 | "The TLP Length field is the total amount of information transferred, including the Framing Token, TLP Prefixes (if any), TLP Header, TLP data payload " |  |
| PHY-TS-01 | base | 3.0 | - | - | 4.2.4.1 | 4.2.4.1 | 4.2.4.1 | 4.2.5.1 | "This bit is the even parity of all bits of Symbols 6, 7, and 8 and bits 6:0 of Symbol 9." |  |
| PHY-TS-02 | base | 3.0 | - | - | 4.2.4.1 | 4.2.4.1 | 4.2.4.1 | 4.2.5.1 | "he appropriate TS Identifier Symbol after de-scrambling, or a valid DC Balance Symbol of DFh or 20h before de-scrambling for Symbol 14, or a valid DC " |  |
| PHY-TS-03 | base | 3.0 | - | - | 4.2.4.1 | 4.2.4.1 | 4.2.4.1 | 4.2.5.1 | "Reflect the new settings in the transmitted TS1 Ordered Sets and clear the Reject Coefficient Values bit to 0b" |  |
| PHY-TS-04 | base | 5.0 | - | - | - | - | 4.2.2.5 | 4.2.2.5 | "A precoding request must be made by setting Transmitter Precode Request in the EQ TS2 or 128b/130b EQ TS2 Ordered sets prior to the transition to Reco" |  |
| PHY-TS-05 | base | 4.0 | - | - | - | 4.2.4.1 | 4.2.4.1 | 4.2.5.1 | "Bit 7 – Retimer Equalization Extend." |  |
| PHY-WID-01 | base | 1.0 | 4.2.4.8 | 4.2.4.9 | 4.2.4.10 | 4.2.4.10 | 4.2.4.11 | 4.2.5.11 | "This version of the Physical Layer supports x1, x2, x4, x8, x12, x16, and x32 Lane widths." | 6.0: x12 and x32 are no longer Link widths (Link widths x1, x2, x4, x8, x16) ("5.0: For x8, x12, x16, and x32 Links, the next Token to be processed begins with the Symbol received in the next DW aligned Lane following the IDL Tok") |

## Lane checker: Flit Mode, 1b/1b, 64.0 GT/s, L0p

Source: `crates/pcievhost/src/specphy` (`checker.rs`, `l0plink.rs`). 37 rules.

| id | kind | from | 1.0 | 2.0 | 3.0 | 4.0 | 5.0 | 6.0 | quote of the introducing text | changes |
|---|---|---|---|---|---|---|---|---|---|---|
| PHY6-CMP-01 | base | 6.0 | - | - | - | - | - | 4.2.14 | "4.2.14 Compliance Pattern in 1b/1b Encoding § The Compliance Pattern consists of the following repeating sequence of 137 Blocks: 1." |  |
| PHY6-CMP-02 | base | 6.0 | - | - | - | - | - | 4.2.16 | "The High Swing Toggle Pattern minimizes the breakout channel ISI impact and avoids pessimism in jitter measurement from Page 1337 6" |  |
| PHY6-DLP-01 | base | 6.0 | - | - | - | - | - | 4.2.3.4 | "An IDLE Flit uses the sequence number of 0 along with the appropriate Replay Command (00b) as described in § Table 4-16." |  |
| PHY6-DLP-02 | base | 6.0 | - | - | - | - | - | 4.2.3.4 | "it Usage = 01b Any valid encoding Flit TLP in the 236 Bytes Flit Sequence Number != 00b if Replay Command is 00b Other Fields = Any valid encoding § T" | shares its sentence with DL-04 |
| PHY6-DLP-03 | base | 6.0 | - | - | - | - | - | 4.2.3.4 | "and bit 31 = 1b (see § Table 4-19) DLP4 is 15:8 DLP5 is 7:0 In the Table above, a Transmitter must not use the Reserved encodings." | shares its sentence with DL-06 |
| PHY6-DLP-04 | base | 6.0 | - | - | - | - | - | 4.2.3.4 | "All subsequent Flits after the first valid non-IDLE Flit are non-IDLE Flits while the Link is in L0." | shares its sentence with DL-16 |
| PHY6-EI-01 | base | 6.0 | - | - | - | - | - | 4.2.5.3 | "When using 1b/1b encoding, an EIOS is an Ordered Set block, as defined in § Table 4-33." |  |
| PHY6-EQ-01 | base | 6.0 | - | - | - | - | - | 4.2.5.1 | "When operating at 8.0 GT/s or higher data rates, the Phase information is transmitted using the Equalization Control (EC) field in the TS0 or TS1 Orde" |  |
| PHY6-EQ-02 | base | 6.0 | - | - | - | - | - | 4.2.7.4.2 | "Bits 3,1 Equalization Control (EC) 00b Phase 0 (used during Phase 0 & 1) 01b Phase 1 (used during Phase 0 & 1) 10b Phase 2 (used dur" |  |
| PHY6-FLT-01 | base | 6.0 | - | - | - | - | - | 4.2.3.4 | "A valid Flit is one that passes the CRC check after performing the FEC correction, if required, and none of the ECC groups in the FEC are rep" |  |
| PHY6-FLT-02 | base | 6.0 | - | - | - | - | - | 4.2.3.4 | "Default is Zero FEC Uncorrectable Error in Flit – When set to 1b indicates either a CRC mismatch or one of the three FEC ROS groups detecting an error" |  |
| PHY6-L0P-01 | base | 6.0 | - | - | - | - | - | 4.2.6.7 | "On the next scheduled SKP Ordered Set interval, the Lanes that are being turned off will send an EIOSQ instead of a SKP Ordered Set." |  |
| PHY6-L0P-02 | base | 6.0 | - | - | - | - | - | 4.2.6.7 | "When the Link is in L0p, at least one Lane in each direction must be active." |  |
| PHY6-L0P-03 | base | 6.0 | - | - | - | - | - | 4.2.6.7 | "The Lanes that sent an EIOSQ go to Electrical Idle after the EIOSQ is sent." |  |
| PHY6-L0P-04 | base | 6.0 | - | - | - | - | - | 4.2.6.7 | "With L0p, any Lane that goes to electrical idle must be in electrical idle for a minimum time of TTX-IDLE-MIN." |  |
| PHY6-L0P-05 | base | 6.0 | - | - | - | - | - | 4.2.6.7 | "Transmit TS1 Ordered Sets meeting the requirements for TS1 Ordered Sets in § Section 4.2.7.4.1 and § Section 4.2.5.3 ." |  |
| PHY6-L0P-06 | base | 6.0 | - | - | - | - | - | 4.2.6.7 | "On an up-size with L0p: The Lanes that will be activated to join the active Lanes, an SDS Ordered Set must be transmitted on all the Lanes that will b" |  |
| PHY6-L0P-07 | base | 6.0 | - | - | - | - | - | 4.2.6.7 | "The non-requesting Port waits for detection of Electrical Idle exit on the lanes to be activated before starting the up-sizing actions." |  |
| PHY6-L0P-08 | base | 6.0 | - | - | - | - | - | 4.2.6.7 | "If eight consecutive TS1 or TS2 Ordered sets are received on all Lanes that are to be activated, the transmitter must transition to sending TS2 Ordere" |  |
| PHY6-L0P-09 | base | 6.0 | - | - | - | - | - | 4.2.6.7 | "After receiving eight consecutive TS2 Ordered Sets and sending at least 16 TS2 Ordered sets after the receipt of one TS2 Ordered Set on all the Lanes " |  |
| PHY6-L0P-10 | base | 6.0 | - | - | - | - | - | 4.2.6.7 | "Else If the Link will enter a low-power state, an EIOSQ must be transmitted on all the active Lanes" |  |
| PHY6-L0P-11 | base | 6.0 | - | - | - | - | - | 4.2.5.3 | "........................................................431 Table 4-33 Electrical Idle Ordered Set (EIOS) for 1b/1b Encoding.........................." |  |
| PHY6-L0P-12 | base | 6.0 | - | - | - | - | - | 4.2.6.7 | "In 1b/1b encoding, the Transmitter must send two back to back SDS when the conditions to send an SDS are met." | shares its sentence with PHY6-OS-02 |
| PHY6-OS-01 | base | 6.0 | - | - | - | - | - | 4.2.3.1.5 | ".0 GT/s§ Data Rate Symbol Numbers Value Description 0-7 00h Voltage level 0 for 32 UI 8 - 15 FFh Voltage level 3 for 32 UI Time = 0 UI Time = 122" |  |
| PHY6-OS-02 | base | 6.0 | - | - | - | - | - | 4.2.3.1.5 | "In 1b/1b encoding, the Transmitter must send two back to back SDS when the conditions to send an SDS are met." | shares its sentence with PHY6-L0P-12 |
| PHY6-SKP-01 | base | 6.0 | - | - | - | - | - | 4.2.3.4.5 | "A Control SKP Ordered Set must immediately follow the SDS Ordered Set sequence marking the start of the Data Stream, irrespective of when the prior Co" |  |
| PHY6-SKP-02 | base | 6.0 | - | - | - | - | - | 4.2.3.4.5 | ".............................................362 Table 4-21 Ordered Set insertion interval once Data Stream starts in terms of number of Flits ......." |  |
| PHY6-SKP-03 | base | 6.0 | - | - | - | - | - | 4.2.8.3 | "Only Control SKP Ordered Sets are transmitted in 1b/1b Encoding." |  |
| PHY6-SKP-04 | base | 6.0 | - | - | - | - | - | 4.2.8.3 | "The Payload Type and Parity fields are replicated four times, spaced more than 16 bits apart." |  |
| PHY6-SKP-05 | base | 6.0 | - | - | - | - | - | 4.2.8.3 | ":0], Receiver Number[2:0], Margin CRC[4:0], Reserved[3:0] } Else: { Even Parity of LFSR[22:0], LFSR[22:0] } All of these are in little-endian format." |  |
| PHY6-SKP-06 | base | 6.0 | - | - | - | - | - | 4.2.8.3 | "nce: this bit is Set to 1b Retimer 2 (22) (42) (62) Else: 1 Parity Port sets this bit with Port Parity; First Retimer, if present, overwrites with its" |  |
| PHY6-TS-01 | base | 6.0 | - | - | - | - | - | 4.2.5.1 | "With 1b/1b encoding, TS0, TS1 and TS2 Ordered Sets consist of the first 8 symbols of the Ordered Set being replicated in the second 8 symbols of the O" |  |
| PHY6-TS-02 | base | 6.0 | - | - | - | - | - | 4.2.5.1 | "Else, transmit the even byte parity of Symbols 0-6 (pre-scrambling) in Symbols 7 and 15 with scrambling." |  |
| PHY6-TS-03 | base | 6.0 | - | - | - | - | - | 4.2.3.1.2 | "All Symbols in TS0 are NRZ-based (i.e., each UI maps to voltage levels 0 or 3, encoded as 00b or 10b)." |  |
| PHY6-TS-04 | base | 6.0 | - | - | - | - | - | 4.2.5.1 | "ction 4.2.7.4.2 ) and Loopback (see 4 § Section 4.2.7.10 ): 1 0111b 2.5, 5.0, 8.0, 16.0, 32.0, and 64.0 GT/s supported if component had transmitted 1 " |  |
| PHY6-TS-05 | base | 6.0 | - | - | - | - | - | 4.2.5.1 | "s not forward the bits) 1000b Assert Compliance Receive Bit 1100b Assert Loopback and Compliance Receive bits Others Reserved Bits 7:4 Reserved If DC " |  |
| PHY6-TS-06 | base | 6.0 | - | - | - | - | - | 4.2.5.1 | "As a Receiver in Recovery.Idle, this Byte is only used to check for PAD (F7h)" |  |

## Flit Mode checker (TL, PL, DL, FC, LP, NG)

Source: `crates/pcie-flit/src/check.rs`, `docs/ref/pcie-flit/rules.md`. 80 rules.

| id | kind | from | 1.0 | 2.0 | 3.0 | 4.0 | 5.0 | 6.0 | quote of the introducing text | changes |
|---|---|---|---|---|---|---|---|---|---|---|
| DL-01 | base | 6.0 | - | - | - | - | - | 4.2.3.4.2 | "Flit Types Flit Type TLP Bytes DLP Bytes 0,1 DLP Bytes 2..5 IDLE NOP TLPs across all 236 Bytes All 0s NOP2 DLLP (see Flit (Including Flit Sequence Num" |  |
| DL-02 | base | 6.0 | - | - | - | - | - | 4.2.3.4.2 | "e Flit (Including Flit Sequence Number = 00b) § Figure 3-8) NOP Flit NOP TLPs across all 236 Bytes Flit Usage = 00b Any valid encoding Flit Sequence N" |  |
| DL-03 | base | 6.0 | - | - | - | - | - | 4.2.3.4.2 | "if Replay Command is 00b Other Fields = Any valid encoding Payload A portion of at least one non-NOP Flit Usage = 01b Any valid encoding Flit TLP in t" |  |
| DL-04 | base | 6.0 | - | - | - | - | - | 4.2.3.4.2 | "it Usage = 01b Any valid encoding Flit TLP in the 236 Bytes Flit Sequence Number != 00b if Replay Command is 00b Other Fields = Any valid encoding § T" | shares its sentence with PHY6-DLP-02 |
| DL-05 | base | 6.0 | - | - | - | - | - | 4.2.3.4.2 | "Ps across all 236 Bytes Flit Usage = 00b Any valid encoding Flit Sequence Number 56 = NEXT_TX_FLIT_SEQ_NUM - 1 if Replay Command is 00b Other Fields =" |  |
| DL-06 | base | 6.0 | - | - | - | - | - | 4.2.3.4.2 | "and bit 31 = 1b (see § Table 4-19) DLP4 is 15:8 DLP5 is 7:0 In the Table above, a Transmitter must not use the Reserved encodings." | shares its sentence with PHY6-DLP-03 |
| DL-07 | base | 6.0 | - | - | - | - | - | 4.2.3.4.2 | "Receivers are permitted to check for the following Flit errors: • Reserved value of Flit Usage • Reserved encoding of Flit_Status field in a Flit_Mark" |  |
| DL-08 | base | 6.0 | - | - | - | - | - | 4.2.3.4.2 | "Flit or NOP Flit Bits 7:6 01b Payload Flit Others Reserved Prior Flit was DLP0: 0b Prior flit was a NOP Flit or IDLE Flit Payload Bit 5 1b Prior flit " |  |
| DL-09 | base | 6.0 | - | - | - | - | - | 4.2.3.4.2 | "After the Transmitter applies the Replay Command to a Payload Flit with an implicit Flit Sequence Number:" |  |
| DL-10 | base | 6.0 | - | - | - | - | - | 4.2.3.4.2 | "The Transmitter must only begin replaying Flits from the TX Retry Buffer when sending an Explicit Sequence Number Flit and CONSECUTIVE_TX_EXPLICIT_SEQ" |  |
| DL-11 | base | 6.0 | - | - | - | - | - | 4.2.3.4.2 | "The Transmitter alternates between sending three consecutive Explicit Sequence Number Flit and one Ack Flit or Nak Flit while in this phase." |  |
| DL-12 | base | 6.0 | - | - | - | - | - | 4.2.3.4.2 | "Exactly three consecutive Explicit Sequence Number Flits must be sent unless either of the following are true:" |  |
| DL-13 | base | 6.0 | - | - | - | - | - | 4.2.3.4.2 | "CONSECUTIVE_TX_NAK_FLITS 3-bit unsigned counter which tracks how many consecutive Nak Flits have been sent by the Transmitter." |  |
| DL-14 | base | 6.0 | - | - | - | - | - | 4.2.3.4.2 | "If (N - ACKD_FLIT_SEQ_NUM) mod 1023 > 0:" |  |
| DL-15 | base | 6.0 | - | - | - | - | - | 4.2.3.4.2 | "In Flit Mode, transmit the following six InitFC1 DLLPs for VCx in the following relative order:" |  |
| DL-16 | base | 6.0 | - | - | - | - | - | 4.2.3.4.2 | "All subsequent Flits after the first valid non-IDLE Flit are non-IDLE Flits while the Link is in L0." | shares its sentence with PHY6-DLP-04 |
| DL-17 | base | 6.0 | - | - | - | - | - | 4.2.3.4.2 | "REPLAY_IN_PROGRESS Flag to indicate that the Transmitter is sending Flits from the TX Retry Buffer." |  |
| DL-18 | base | 6.0 | - | - | - | - | - | 4.2.3.4.2 | "The Transmitter may send up to six consecutive Explicit Sequence Number Flits if the CONSECUTIVE_TX_EXPLICIT_SEQ_NUM_FLITS counter is reset due to Rep" |  |
| DL-19 | base | 6.0 | - | - | - | - | - | 4.2.3.4.2 | "When a Flit is replayed, the DLP information is likely to be different from the original value." |  |
| DL-20 | base | 6.0 | - | - | - | - | - | 4.2.3.4.2 | "If a TLP at the end of a Flit gets poisoned or nullified through Flit_Status extends to subsequent Flits, each of those Flits must also be poisoned or" |  |
| DL-21 | base | 6.0 | - | - | - | - | - | 4.2.3.4.2 | "MAX_UNACKNOWLEDGED_FLITS Maximum number of unacknowledged Flits outstanding." |  |
| DL-22 | base | 6.0 | - | - | - | - | - | 3.5 | "In Flit Mode, the Ack encoding is used for the NOP2." |  |
| FC-01 | base | 6.0 | - | - | - | - | - | 3.4.1 | "In Flit Mode, transmit the following six InitFC2 DLLPs for VCx in the following relative order:" |  |
| FC-02 | base | 6.0 | - | - | - | - | - | 3.4.1 | "The three (or six) InitFC1 DLLPs must be transmitted at least once every 34 μs." |  |
| FC-03 | base | 6.0 | - | - | - | - | - | 3.4.1 | "In Flit Mode infinite is indicated with Scale Factor 00b HdrCredits 00h (see § Table 3-2)." |  |
| FC-04 | base | 6.0 | - | - | - | - | - | 3.4.1 | "When only a single VC is supported, there is a single “shared” credit pool and VC0 is initialized with zero dedicated credits." |  |
| FC-05 | base | 6.0 | - | - | - | - | - | 2.6.1 | "If UpdateFC DLLPs or Optimized_Update_FCs are sent, the credit value fields must be Clear and must be ignored by the Receiver." |  |
| FC-06 | base | 6.0 | - | - | - | - | - | 2.6.1 | "If Scaled Flow Control is activated, the HdrScale and DataScale fields in the UpdateFCs must match the values advertised during initialization (see § " | note: the sentence is Base 4.0 text (Scaled Flow Control); the Flit checker applies it in Flit Mode, which exists from 6.0 |
| FC-07 | base | 6.0 | - | - | - | - | - | 2.6.1 | "On receipt of an UpdateFC releasing shared credit from VC[i]: SCCC[i] := (SCCC[i] – UpdateFC value + SHARED_CREDIT_LIMIT[i]) mod 2n Equation 2-5 FC SH" |  |
| FC-08 | base | 6.0 | - | - | - | - | - | 4.2.3.4.2 | "When the Link is in the L0 or L0s Link state, Update FCPs or Optimized_Update_FCs for each enabled type of non-infinite FC credit must be scheduled fo" |  |
| FC-09 | base | 6.0 | - | - | - | - | - | 2.6.1 | "When multiple TLPs have been received, and some of the TLP(s) received consumed Dedicated Credits while other TLPs(s) consumed Shared Credits, the Rec" |  |
| FC-10 | base | 6.0 | - | - | - | - | - | 2.6.1 | "The Receiver is permitted to return the Dedicated Credits consumed prior to returning Shared Credits consumed by TLPs received after the TLP(s) using " |  |
| LP-01 | base | 6.0 | - | - | - | - | - | 4.2.6.7 | "A Port must respond to an L0p request within 1 μs of receiving a valid Flit with the request." |  |
| LP-02 | base | 6.0 | - | - | - | - | - | 4.2.6.7 | "A Port that has requested a Link width change but has not received a response within 2 μs of issuing the request must either re-request the Link width" |  |
| LP-03 | base | 6.0 | - | - | - | - | - | 4.2.6.7 | "At least 1 μs has elapsed after the last link width resizing has completed 2." |  |
| LP-04 | base | 6.0 | - | - | - | - | - | 4.2.6.7 | "Must not request any down-size." |  |
| LP-05 | base | 6.0 | - | - | - | - | - | 4.2.6.7 | "The Link partner must Ack priority L0p Requests if it is not requesting an L0p width change or going to request an L0p width change in the next Flit, " |  |
| LP-06 | base | 6.0 | - | - | - | - | - | 4.2.6.7 | "A Port is permitted to Nak an L0p Request for a lower width than the current width if L0p.Priority is not set." |  |
| LP-07 | base | 6.0 | - | - | - | - | - | 4.2.6.7 | "The Port that does not win must Ack the request to the winning Port through the proper L0p response." |  |
| LP-08 | base | 6.0 | - | - | - | - | - | 4.2.6.7 | "Meaning of this field varies by L0p.Cmd value If L0p.Cmd is: Description is: L0p Request Ack Response Payload - Reflects the value of L0p Link Width o" |  |
| LP-09 | base | 6.0 | - | - | - | - | - | 4.2.6.7 | "The Link Mgmt Type field is 00h, the L0p.Cmd field contains L0p Request and the L0p Link Width field contains a reserved value." |  |
| LP-10 | base | 6.0 | - | - | - | - | - | 4.2.6.7 | "L0p.Cmd - L0p Command or Response 0100b L0p Request Byte 2, 0110b L0p Request Ack Bits [3:0] 0111b L0p Request Nak ;[poOthers Reserved Reserved if Lin" |  |
| LP-11 | base | 6.0 | - | - | - | - | - | 4.2.6.7 | "equest Bit [4] 1b High Priority L0p Request Others Reserved Reserved if Link Mgmt Type is other than 00h." |  |
| LP-12 | base | 6.0 | - | - | - | - | - | 4.2.6.7 | "If the Link is operating in Flit Mode and this bit is Set, this Port is permitted to send L0p Request DLLPs, and to respond with L0p Request Ack DLLPs" |  |
| NG-01 | base | 4.0 | - | - | - | 3.3 | 3.3 | 3.3 | "or o While in DL_Feature, at least one Data Link Feature DLLP has been received with the Feature Ack bit Set." |  |
| NG-02 | base | 6.0 | - | - | - | - | - | 3.3 | "..................................................270 3.4.2 Scaled Flow Control............................................................" | note: Scaled Flow Control and the Feature Supported field exist from 4.0; the Flit Mode rule that Scaled Flow Control is Clear is 6.0 only |
| NG-03 | base | 4.0 | - | - | - | 3.3 | 3.3 | 3.3 | "4.0 Version 1.0 o The Feature Ack bit is set to indicate that the transmitting Port has received a Data Link Feature DLLP." |  |
| NG-04 | base | 4.0 | - | - | - | 3.3 | 3.3 | 3.3 | "Bits 22:1 – Undefined Default is 00 0000h 31 Remote Data Link Feature Supported Valid – This bit RO indicates that the Port has received a Data Link F" |  |
| PL-01 | base | 6.0 | - | - | - | - | - | 4.2.3.4.1 | "The following rules apply for the non-NOP TLPs in each Flit half [i.e., the first 32DW (Bytes 0 through 127) of the Flit or the last 27 DWs (Bytes 128" |  |
| PL-02 | base | 6.0 | - | - | - | - | - | 4.2.3.4.1 | "Once a NOP TLP is scheduled to be sent, NOP TLPs must be scheduled till the next 4DW aligned boundary within the Flit or the Flit boundary, whichever " |  |
| PL-03 | base | 6.0 | - | - | - | - | - | 2.2.1.2 | "zero or more 1DW end-to-end suffixes 7 It is required to transmit NOP TLPs while TLP transmission is active if there are no other TLPs to transmit." |  |
| PL-04 | base | 6.0 | - | - | - | - | - | 4.2.3.4.1 | "A TLP that gets nullified through the Flit_Status field in the DLP Bytes described below is ignored by the Receiver if the Flit is valid, but the cred" |  |
| TL-01 | base | 6.0 | - | - | - | - | - | 2.2.1.2 | "TLP Header Base with size indicated by Type[7:0] field, followed by zero to 7 DW of Orthogonal Header Content (OHC) as indicated by OHC[4:0] field" |  |
| TL-02 | base | 6.0 | - | - | - | - | - | 2.2.1.2 | "TLP data payload of 0 to 1024DW" |  |
| TL-03 | base | 6.0 | - | - | - | - | - | 2.2.1.2 | "All header fields other than the Type field are Reserved for NOP TLPs." |  |
| TL-04 | base | 6.0 | - | - | - | - | - | 2.2.5.2 | "HC-A1 Y Y Y Requests and Address Routed Messages with PASID OHC-A2 IO Requests Y OHC-A3 Configuration Requests Y Y Page 131 6.0-1.0-PUB — PC" |  |
| TL-05 | base | 6.0 | - | - | - | - | - | 2.2.7.2 | "Configuration Requests must include OHC-A3." |  |
| TL-06 | base | 6.0 | - | - | - | - | - | 2.2.9.2 | "When OHC-A5 is not present it is implied that the Completion Status is Successful, that Lower Address[1:0] = 00b, and that Completer Segment" |  |
| TL-07 | base | 6.0 | - | - | - | - | - | 2.2.7.2 | "For IO Requests, the rules for the formation and processing of Header Fields are the same as in Non-Flit Mode." |  |
| TL-08 | base | 1.0 | 2.7.4.2 | 2.2.5 | 2.2.5 | 2.2.5 | 2.2.5 | 2.2.5 | "o If the Length field for a Request indicates a length of greater than 1DW, this field must not be inactive (must not equal 0000b)" | shares its sentence with CHK-TL:BeZeroOnMultiDw, PT-TL-01, RT-TL-01; note: Flit Mode form of 2.2.5.1; the non-Flit rule is the same text since Base 1.0 (the Flit checker is not run below 6.0) |
| TL-09 | base | 1.0 | 2.7.4.2 | 2.2.5 | 2.2.5 | 2.2.5 | 2.2.5 | 2.2.5 | "o If the Length field for a Request indicates a length of 1DW, this field must be inactive (must equal 0000b)." | shares its sentence with CHK-TL:LastBeOnSingleDw; note: Flit Mode form of 2.2.5.1; the non-Flit rule is the same text since Base 1.0 (the Flit checker is not run below 6.0) |
| TL-10 | base | 1.0 | 2.7.4.2 | 2.2.5 | 2.2.5 | 2.2.5 | 2.2.5 | 2.2.5 | "o If the Length field for a Request indicates a length of greater than 1DW, this field must not be inactive (must not equal 0000b)." | note: Flit Mode form of 2.2.5.1; the non-Flit rule is the same text since Base 1.0 (the Flit checker is not run below 6.0) |
| TL-11 | base | 2.0 | - | 2.2.5 | 2.2.5 | 2.2.5 | 2.2.5 | 2.2.5 | " All non-QW aligned Memory Requests with length of 2 DW (1 QW) and Memory Requests with length of 3 DW or more must enable only bytes that are contig" | shares its sentence with CHK-TL:BeNotContiguous; note: Flit Mode form of 2.2.5.1; the non-Flit rule is the same text since Base 1.0 (the Flit checker is not run below 6.0) |
| TL-12 | base | 6.0 | - | - | - | - | - | 2.2.1.2 | "10b: Reserved • 11b: PH[1:0] & ST[15:0] valid The AV qualifies AMA[2:0] independently of HV[1:0]." |  |
| TL-13 | base | 6.0 | - | - | - | - | - | 2.2.1.2 | "00b: PH[1:0], ST[15:0] not valid – fields Reserved" |  |
| TL-14 | base | 6.0 | - | - | - | - | - | 2.2.1.2 | "Status § Figure 2-11 OHC-A5 When TLP Processing Hints (TPH) are used (applicable only for Memory Address Routed Request TLPs) OHC-B must be included w" |  |
| TL-15 | base | 6.0 | - | - | - | - | - | 2.2.1.2 | "0111b - In NFM, Reserved; In FM, indicates a TLP that includes OHC-C but is not an IDE TLP." |  |
| TL-16 | base | 6.0 | - | - | - | - | - | 2.2.1.2 | "For TLPs with OHC-C that are not IDE TLPs, the Sub-Stream[3:0] field must be 0111b, and the Stream ID, PR_Sent_Counter, K and T fields/bits are Reserv" |  |
| TL-17 | base | 6.0 | - | - | - | - | - | 2.2.1.2 | "For IDE Completion TLPs, the Requester Segment field is Reserved and the RSV bit must be Clear." |  |
| TL-18 | base | 6.0 | - | - | - | - | - | 2.2.1.2 | "In Flit Mode, IDE Requests (see § Section 6.33 ) other than Configuration Requests must include Requester Segment in OHC-C." |  |
| TL-19 | base | 6.0 | - | - | - | - | - | 2.2.1.2 | "When OHC-A1 is present, the PASID, PMR and ER fields are valid if and only if the PV bit is Set." |  |
| TL-20 | base | 6.0 | - | - | - | - | - | 2.2.1.2 | "The NW bit is No Write (NW), for Translation Requests only, and for otherwise Reserved." |  |
| TL-21 | base | 6.0 | - | - | - | - | - | 2.2.1.2 | "The Destination Segment Valid (DSV) bit, when Set, indicates that the Destination Segment field is valid." |  |
| TL-22 | base | 6.0 | - | - | - | - | - | 2.2.1.2 | "All Configuration Requests transmitted by a Root Port in Flit Mode, including those initiated through the SFI Configuration Access Method, must includ" |  |
| TL-23 | base | 6.0 | - | - | - | - | - | 2.2.11 | "OHC-E must be populated in order, starting with the first DW." |  |
| TL-24 | base | 6.0 | - | - | - | - | - | 2.2.11 | "Transmitters must use the smallest possible OHC-E and avoid unnecessary No Entry DWs." |  |
| TL-25 | base | 6.0 | - | - | - | - | - | 2.2.11 | "0010b-1111b - Reserved - Receivers must handle as No Entry" |  |
| TL-26 | base | 1.0 | 2.10.2 | 2.7.1 | 2.7.1 | 2.7.1 | 2.7.1 | 2.7.1 | "To ensure end-to-end data integrity detection in systems that require high data reliability, a Transaction Layer end-to- end 32-bit CRC (ECRC) can be " | note: ECRC rules of 2.7.1 (2.10.2 in 1.0); Flit Mode adds the TS encodings |
| TL-27 | base | 1.0 | 2.7.1 | 2.2.8.1 | 2.2.8.1 | 2.2.8.1 | 2.2.8.1 | 2.2.8.1 | "This is a reported error associated with the Receiving Port (see Section 7.2) Implementation Note: Synchronization of Data Traffic and Interrupts All " | note: INTx messages use TC0 in every revision (2.2.8.1) |
| TL-28 | base | 6.0 | - | - | - | - | - | 2.2.1.2 | "In Flit Mode, TLP Prefix types are determined using the Type[7:0] field (see § Table 2-5)" |  |

## PIPE protocol checker

Source: `crates/pcie-pipe/src/rules.rs`, `regrules.rs`, `docs/ref/pipe/rules.md`. 58 rules.

| id | kind | from | 1.0 | 2.0 | 3.0 | 4.0 | 5.0 | 6.0 | quote of the introducing text | changes |
|---|---|---|---|---|---|---|---|---|---|---|
| PIPE-ASY-01 | pipe | 4.0 | - | - | - | 5.5 | 5.5 | 5.5 | "4.0 Version 1.0 5.5.2 L1.1 Requirements Both Upstream and Downstream Ports are permitted to deactivate mechanisms for electrical idle (EI) exit detect" |  |
| PIPE-ASY-02 | pipe | 4.0 | - | - | - | 5.5 | 5.5 | 5.5 | "ate Drive Low CLKREQ# Downstream Port Drive Low or Tristate TriState Drive Low or TriState CLKREQ# Up/Downstream Port Enabled Disabled Enabled EI Exit" |  |
| PIPE-BCN-01 | pipe | 1.0 | 4.3.2.4 | 4.3.5.8 | 4.3.5.7 | 4.2.7.8 | 4.2.7.8 | 4.2.7.8 | "Beacon 30 kHz–500 MHz signal used to exit L2." | note: the Beacon text moves from the electrical chapter (4.3) to the LTSSM L2 state after 3.0; the mechanism is optional in every revision |
| PIPE-BCN-02 | pipe | 1.0 | 4.3.2.4 | 4.3.5.8 | 4.3.5.7 | 4.2.7.8 | 4.2.7.8 | 4.2.7.8 | "An upstream port must be able to send and a downstream port must be able to receive a wakeup signal referred to as a Beacon.18 The entry to L2 occurs " | note: the Beacon text moves from the electrical chapter (4.3) to the LTSSM L2 state after 3.0; the mechanism is optional in every revision |
| PIPE-DET-01 | pipe | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: PIPE interface rule; no Base text and no Base revision dependency |
| PIPE-DET-02 | pipe | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: PIPE interface rule; no Base text and no Base revision dependency |
| PIPE-DET-03 | pipe | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: PIPE interface rule; no Base text and no Base revision dependency |
| PIPE-DET-04 | base | 1.0 | 4.2.6.1.1 | 4.2.6.1.1 | 4.2.6.1.1 | 4.2.6.1.1 | 4.2.6.1.1 | 4.2.7.1.1 | "Next state is Detect.Active after a 64 ms timeout." | 2.0: the Detect.Quiet timeout is 12 ms (64 ms in 1.0) and Electrical Idle being broken also leaves the state (" The next state is Detect.Active after a 12 ms timeout or if Electrical Idle is broken on any Lane."); 6.0: Electrical Idle Exit (not Electrical Idle broken) on any Lane leaves Detect.Quiet ("The next state is Detect.Active after a 12 ms timeout or if Electrical Idle Exit is detected on any Lane.") |
| PIPE-DV-01 | pipe | 3.0 | - | - | n/a | n/a | n/a | n/a |  | note: TxDataValid / RxDataValid cadence: needed from 8.0 GT/s (128b/130b with a PCLK narrower than the data), Base 3.0 |
| PIPE-DV-02 | pipe | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: PIPE interface rule; no Base text and no Base revision dependency |
| PIPE-DV-03 | pipe | 3.0 | - | - | n/a | n/a | n/a | n/a |  | note: TxDataValid / RxDataValid cadence: needed from 8.0 GT/s (128b/130b with a PCLK narrower than the data), Base 3.0 |
| PIPE-EB-02 | pipe | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: PIPE interface rule; no Base text and no Base revision dependency |
| PIPE-EB-03 | pipe | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: PIPE interface rule; no Base text and no Base revision dependency |
| PIPE-EB-04 | pipe | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: PIPE interface rule; no Base text and no Base revision dependency |
| PIPE-EI-01 | pipe | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: PIPE interface rule; no Base text and no Base revision dependency |
| PIPE-LNK-01 | pipe | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: PIPE interface rule; no Base text and no Base revision dependency |
| PIPE-LPB-01 | pipe | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: PIPE interface rule; no Base text and no Base revision dependency |
| PIPE-LPB-02 | pipe | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: PIPE interface rule; no Base text and no Base revision dependency |
| PIPE-MB-01 | pipe | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: PIPE interface rule; no Base text and no Base revision dependency |
| PIPE-MB-02 | pipe | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: PIPE interface rule; no Base text and no Base revision dependency |
| PIPE-MB-03 | pipe | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: PIPE interface rule; no Base text and no Base revision dependency |
| PIPE-MB-04 | pipe | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: PIPE interface rule; no Base text and no Base revision dependency |
| PIPE-MB-05 | pipe | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: PIPE interface rule; no Base text and no Base revision dependency |
| PIPE-MB-06 | pipe | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: PIPE interface rule; no Base text and no Base revision dependency |
| PIPE-MB-07 | pipe | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: PIPE interface rule; no Base text and no Base revision dependency |
| PIPE-MB-08 | pipe | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: PIPE interface rule; no Base text and no Base revision dependency |
| PIPE-POL-01 | base | 2.0 | - | 4.2.6.2.1 | 4.2.6.2.1 | 4.2.6.2.1 | 4.2.6.2.1 | 4.2.7.2.1 | " Otherwise, after a 24 ms timeout the next state is:" | note: the Polling.Active timeout is a Base LTSSM rule observed on the PIPE pins (like PIPE-DET-04): 24 ms from Base 2.0; Base 1.0 has none, so the rule does not exist there |
| PIPE-PWR-01 | pipe | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: PIPE interface rule; no Base text and no Base revision dependency |
| PIPE-PWR-02 | pipe | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: PIPE interface rule; no Base text and no Base revision dependency |
| PIPE-PWR-03 | pipe | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: PIPE interface rule; no Base text and no Base revision dependency |
| PIPE-PWR-04 | pipe | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: PIPE interface rule; no Base text and no Base revision dependency |
| PIPE-RATE-01 | pipe | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: PIPE interface rule; no Base text and no Base revision dependency |
| PIPE-RATE-02 | pipe | 1.0 | 4.2.4.7 | 4.2.4.8 | 4.2.4.9 | 4.2.4.9 | 4.2.4.10 | 4.2.5.10 | (feature, not the rule's own text) "4 1 D1.0 Data Rate Identifier Bit 0 – Reserved, set to 0 Bit 1 = 1, generation 1 (2.5 Gb/s) data rate supported Bit 2:7 – Reserved, set to 0 Bit 0 = 0" | 2.0: 5.0 GT/s is a defined rate (Rate encoding 01b) ("03/28/05 2.0 Added 5.0 GT/s data rate and incorporated approved Errata 12/20/06 and ECNs."); 3.0: 8.0 GT/s is a defined rate (Rate encoding 10b) ("TLP Prefix ECN (December 15, 2008) 3.0 Added 8.0 GT/s data rate, latest approved Errata, and the following ECNs: 11/10/2010"); 4.0: 16.0 GT/s is a defined rate ("-Logical_Ch7_Delta_28_Apr_2016.docx pp 1074: Physical Layer 16.0 GT/s Margining Extended Capability section Comment: Deleted per:"); 5.0: 32.0 GT/s is a defined rate ("...................................805 7.7.6 Physical Layer 32.0 GT/s Extended Capability ......................................."); 6.0: 64.0 GT/s is a defined rate (".............................340 4.2.3.1 1b/1b Encoding for 64.0 GT/s and higher Data Rates......................................") |
| PIPE-RATE-03 | pipe | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: PIPE interface rule; no Base text and no Base revision dependency |
| PIPE-REG-01 | pipe | 3.0 | - | - | 4.2.3 | 4.2.3 | 4.2.3 | 4.2.4 | "In the TS1 Ordered Sets, the EC field is set to 01b, and the FS, LF, and Post-cursor Coefficient fields of each Lane are set to values corresponding t" |  |
| PIPE-REG-02 | pipe | 3.0 | - | - | 4.2.3 | 4.2.3 | 4.2.3 | 4.2.4 | (feature, not the rule's own text) "Lane Equalization Control Register (Offset 0Ch) .............................................." |  |
| PIPE-REG-03 | pipe | 3.0 | - | - | 4.2.3 | 4.2.3 | 4.2.3 | 4.2.4 | "e value of its corresponding Downstream Transmitter Preset, and the FS, LF, and Post-cursor Coefficient fields are set to values corresponding to the " |  |
| PIPE-REG-04 | pipe | 3.0 | - | - | 4.2.3 | 4.2.3 | 4.2.3 | 4.2.4 | (feature, not the rule's own text) "Lane Equalization Control Register (Offset 0Ch) .............................................." |  |
| PIPE-REG-05 | pipe | 3.0 | - | - | 4.2.3 | 4.2.3 | 4.2.3 | 4.2.4 | (feature, not the rule's own text) "Lane Equalization Control Register (Offset 0Ch) .............................................." |  |
| PIPE-REG-06 | pipe | 3.0 | - | - | 4.2.3 | 4.2.3 | 4.2.3 | 4.2.4 | (feature, not the rule's own text) "Lane Equalization Control Register (Offset 0Ch) .............................................." |  |
| PIPE-REG-07 | pipe | 3.0 | - | - | 4.2.3 | 4.2.3 | 4.2.3 | 4.2.4 | "204 TABLE 4-3: TRANSMITTER PRESET ENCODING ............................................................................" |  |
| PIPE-REG-08 | pipe | 3.0 | - | - | 4.2.3 | 4.2.3 | 4.2.3 | 4.2.4 | "Upon reception of an update request for TX coefficient settings, a Port must verify that the new request meets the following conditions and reject the" |  |
| PIPE-REG-09 | pipe | 3.0 | - | - | 4.2.3 | 4.2.3 | 4.2.3 | 4.2.4 | (feature, not the rule's own text) "Lane Equalization Control Register (Offset 0Ch) .............................................." |  |
| PIPE-REG-10 | pipe | 3.0 | - | - | 4.2.3 | 4.2.3 | 4.2.3 | 4.2.4 | (feature, not the rule's own text) "Lane Equalization Control Register (Offset 0Ch) .............................................." |  |
| PIPE-REG-11 | pipe | 3.0 | - | - | 4.2.3 | 4.2.3 | 4.2.3 | 4.2.4 | (feature, not the rule's own text) "Lane Equalization Control Register (Offset 0Ch) .............................................." |  |
| PIPE-REG-12 | pipe | 3.0 | - | - | 4.2.3 | 4.2.3 | 4.2.3 | 4.2.4 | (feature, not the rule's own text) "Lane Equalization Control Register (Offset 0Ch) .............................................." |  |
| PIPE-REG-13 | pipe | 4.0 | - | - | - | 4.2.13 | 4.2.13 | 4.2.18 | "Lane Margining at Receiver begins when a margin command is received, the Link is operating at 16.0 GT/s Data Rate or higher, and the Link is in L0 sta" |  |
| PIPE-REG-14 | pipe | 4.0 | - | - | - | 4.2.13 | 4.2.13 | 4.2.18 | "Receiver Number Assignment Margin Type and Margin Payload: The ‘Margin Type’ field together with a valid ‘Receiver Number’(s), associated with the ‘Ma" |  |
| PIPE-REG-15 | pipe | 4.0 | - | - | - | 4.2.13 | 4.2.13 | 4.2.18 | "375 TABLE 4-19: MARGIN COMMANDS AND CORRESPONDING RESPONSES ......................................." |  |
| PIPE-REG-16 | pipe | 3.0 | - | - | 4.2.3 | 4.2.3 | 4.2.3 | 4.2.4 | (feature, not the rule's own text) "Lane Equalization Control Register (Offset 0Ch) .............................................." |  |
| PIPE-RST-01 | pipe | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: PIPE interface rule; no Base text and no Base revision dependency |
| PIPE-RST-02 | pipe | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: PIPE interface rule; no Base text and no Base revision dependency |
| PIPE-RX-01 | pipe | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: PIPE interface rule; no Base text and no Base revision dependency |
| PIPE-RX-02 | pipe | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: PIPE interface rule; no Base text and no Base revision dependency |
| PIPE-RX-03 | pipe | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: PIPE interface rule; no Base text and no Base revision dependency |
| PIPE-STA-01 | pipe | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: PIPE interface rule; no Base text and no Base revision dependency |
| PIPE-STA-02 | pipe | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: PIPE interface rule; no Base text and no Base revision dependency |
| PIPE-STA-03 | pipe | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: PIPE interface rule; no Base text and no Base revision dependency |

## CHK-TL: PG213 AXI4-Stream checker

Source: `crates/pcie4-axis/src/check.rs` (`Rule`), `docs/ref/pcie-tl`. 79 rules.

| id | kind | from | 1.0 | 2.0 | 3.0 | 4.0 | 5.0 | 6.0 | quote of the introducing text | changes |
|---|---|---|---|---|---|---|---|---|---|---|
| CHK-TL:AddrOffsetRange | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:AtomicAlign | base | 3.0 | - | - | 2.2.7 | 2.2.7 | 2.2.7 | 2.2.7 | "3.0  For AtomicOp Requests, the Address must be naturally aligned with the operand size." | note: AtomicOp Requests (FetchAdd, Swap, CAS) are an ECN to 2.1 that Base 3.0 contains; Base 1.0 and 2.0 have no AtomicOp TLP type |
| CHK-TL:AtomicLength | base | 3.0 | - | - | 2.2.7 | 2.2.7 | 2.2.7 | 2.2.7 | "ue specified by Max_Read_Request_Size (see Section 7.8.4)  For AtomicOp Requests, architected operand sizes and their associated Length field values " | shares its sentence with PT-TL-04, RT-TL-04; note: AtomicOp Requests (FetchAdd, Swap, CAS) are an ECN to 2.1 that Base 3.0 contains; Base 1.0 and 2.0 have no AtomicOp TLP type |
| CHK-TL:AtomicMsgBeNotOnes | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:BadDwordCount | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:BadRequestType | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:BadSampleShape | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:BeNotContiguous | base | 2.0 | - | 2.2.5 | 2.2.5 | 2.2.5 | 2.2.5 | 2.2.5 | " All non-QW aligned Memory Requests with length of 2 DW (1 QW) and Memory Requests with length of 3 DW or more must enable only bytes that are contig" | shares its sentence with TL-11 |
| CHK-TL:BeZeroOnMultiDw | base | 1.0 | 2.7.4.2 | 2.2.5 | 2.2.5 | 2.2.5 | 2.2.5 | 2.2.5 | "o If the Length field for a Request indicates a length of greater than 1DW, this field must not be inactive (must not equal 0000b)" | shares its sentence with PT-TL-01, RT-TL-01, TL-08 |
| CHK-TL:ByteEnNotContiguous | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:ByteEnOnNonPayload | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:CcTooLarge | base | 1.0 | 2.7.1 | 2.2.1 | 2.2.1 | 2.2.1 | 2.2.1 | 2.2.1 | "Completions must not include more data than permitted by the Max_Payload_Size parameter, calculated as a naturally aligned boundary." |  |
| CHK-TL:CfgEncoding | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:ClientTagReuse | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:CoreTagReuse | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:CplDwordCount | base | 1.0 | 2.7.5 | 2.2.9 | 2.2.9 | 2.2.9 | 2.2.9 | 2.2.9 | "the entire Request) an address boundary between the start and end of the Request at an integer multiple of R Bytes o The final Completion must end wit" | note: Base 1.0 defines the Completion header fields in Figure 2-17 (not in the text extract); the prose rules of the field values are the 2.0 text |
| CHK-TL:CplFirstByteCount | base | 1.0 | 2.7.5 | 2.2.9 | 2.2.9 | 2.2.9 | 2.2.9 | 2.2.9 | "2.0: 81 TABLE 2-22: CALCULATING BYTE COUNT FROM LENGTH AND BYTE ENABLES............................" | note: Base 1.0 defines the Completion header fields in Figure 2-17 (not in the text extract); the prose rules of the field values are the 2.0 text |
| CHK-TL:CplFirstLowerAddr | base | 1.0 | 2.7.5 | 2.2.9 | 2.2.9 | 2.2.9 | 2.2.9 | 2.2.9 | "2.0: 95 TABLE 2-23: CALCULATING LOWER ADDRESS FROM 1ST DW BE ................................................." | note: Base 1.0 defines the Completion header fields in Figure 2-17 (not in the text extract); the prose rules of the field values are the 2.0 text |
| CHK-TL:CplKind | base | 1.0 | 2.7.5 | 2.2.9 | 2.2.9 | 2.2.9 | 2.2.9 | 2.2.9 | "Completions are used only where required, for example, to return read data, or to acknowledge Completion of I/O and Configuration Write Transactions." | note: Base 1.0 defines the Completion header fields in Figure 2-17 (not in the text extract); the prose rules of the field values are the 2.0 text |
| CHK-TL:CplNoDataFields | base | 1.0 | 2.7.5 | 2.2.9 | 2.2.9 | 2.2.9 | 2.2.9 | 2.2.9 | "2.0: This field is set to all 0’s for all types of Completions other than Memory Read Completions 80 PCI EXPRESS BASE SPECIFICATION, REV." | note: Base 1.0 defines the Completion header fields in Figure 2-17 (not in the text extract: 'Byte Count' does not occur in it); the prose rule of the field values is the 2.0 text |
| CHK-TL:CplStatusReserved | base | 1.0 | 2.7.5 | 2.2.9 | 2.2.9 | 2.2.9 | 2.2.9 | 2.2.9 | "Completions with a Reserved Completion Status value are treated as if the Completion Status was Unsupported Request (UR)" | 6.0: Configuration Request Retry Status (CRS) is renamed Request Retry Status (RRS) ("Status[2:0] Completion Status Field Value (b) 000 Successful Completion (SC) 001 Unsupported Request (UR) 010 Request Retry Status (RRS) 100 Completer"); shares its sentence with PT-TL-06, RT-TL-06 |
| CHK-TL:CplTcAttr | base | 1.0 | 2.7.5 | 2.2.9 | 2.2.9 | 2.2.9 | 2.2.9 | 2.2.9 | "Completion headers must supply the same values for the Requester ID, Tag, Attribute and Traffic Class as were supplied in the header of the correspond" | shares its sentence with PT-TL-08, RT-TL-08 |
| CHK-TL:DescriptorTruncated | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:DiscontinueNoPayload | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:DiscontinueNotLast | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:EopMismatch | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:GapNotNull | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:IoAddr32 | base | 1.0 | 2.7.4 | 2.2.7 | 2.2.7 | 2.2.7 | 2.2.7 | 2.2.7 | "2.0: For I/O Requests, the following rules apply:  I/O Requests route by address, using 32-bit Addressing (see Figure 2-15)  I/O Requests have the f" | note: Base 1.0 has the I/O Request format with a 32-bit address (Figure 2-15); its prose is the 2.0 sentence |
| CHK-TL:IoCfgLength | base | 2.0 | - | 2.2.7 | 2.2.7 | 2.2.7 | 2.2.7 | 2.2.7 | "Length[9:0] must be 00 0000 0001b" | note: Base 1.0 has no such list of restrictions for I/O and Configuration requests: the restrictions are first written in 2.0 |
| CHK-TL:IoCfgTcAttr | base | 2.0 | - | 2.2.7 | 2.2.7 | 2.2.7 | 2.2.7 | 2.2.7 | "TC[2:0] must be 000b" | shares its sentence with PT-TL-03, RT-TL-03; note: Base 1.0 has no such list of restrictions for I/O and Configuration requests: the restrictions are first written in 2.0 |
| CHK-TL:LastBeOnSingleDw | base | 1.0 | 2.7.4.2 | 2.2.5 | 2.2.5 | 2.2.5 | 2.2.5 | 2.2.5 | "o If the Length field for a Request indicates a length of 1DW, this field must be inactive (must equal 0000b)." | shares its sentence with TL-09 |
| CHK-TL:LengthMismatch | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:MsgRule | base | 1.0 | 2.8.1 | 2.2.8 | 2.2.8 | 2.2.8 | 2.2.8 | 2.2.8 | "Slot Power Limit Support The Set_Slot_Power_Limit message includes a one DW data payload." | 3.0: LTR and OBFF messages join the fixed-definition messages (TC0, routing, no payload) ("96 FIGURE 2-27: OBFF MESSAGE ..................................................................................................... 97 FIGURE 2-28: COM"); shares its sentence with PT-TL-05, RT-TL-05 |
| CHK-TL:NpReqCountRange | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:NpWithoutCredit | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:ParityError | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:RcRequestCompleted | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:Rq4kCrossing | base | 1.0 | 2.7.4.1 | 2.2.4.1 | 2.2.4.1 | 2.2.4.1 | 2.2.4.1 | 2.2.4.1 | "Requests must not specify an Address/Length combination which causes a Memory Space access to cross a 4K boundary." | shares its sentence with PT-TL-02, RT-TL-02 |
| CHK-TL:RqDiscontinueFirstBeat | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:RqDiscontinueNonPosted | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:RqNpWhileTagAvZero | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:RqReadTooLarge | base | 1.0 | 2.7.1 | 2.2.1 | 2.2.1 | 2.2.1 | 2.2.1 | 2.2.1 | "The Device must not generate read requests with size exceeding the set value." |  |
| CHK-TL:RqWriteTooLarge | base | 1.0 | 2.7.1 | 2.2.1 | 2.2.1 | 2.2.1 | 2.2.1 | 2.2.1 | "The data payload of a TLP must not exceed the length specified by the value in the Max_Payload_Size field of the Link Command Register (see Section 5." | shares its sentence with PT-ID-03, RT-ID-03 |
| CHK-TL:RxTooLarge | base | 1.0 | 2.7.1 | 2.2.1 | 2.2.1 | 2.2.1 | 2.2.1 | 2.2.1 | "The size of the Memory Read Request is controlled by the Length field o Receivers must check for violations of this rule." | 6.0: the limit is named Rx_MPS_Limit (Max_Payload_Size or the programmed Rx limit) ("The data payload size in a Received TLP as indicated by the TLP's Length field must not exceed a computed Rx_MPS_Limit for the receiving Function, as "); shares its sentence with PT-RX-04 |
| CHK-TL:SeqNumUnissued | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:SopMismatch | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:SplitByteCount | base | 1.0 | 2.7.5 | 2.2.9 | 2.2.9 | 2.2.9 | 2.2.9 | 2.2.9 | "2.0: Byte Count[11:0] – The remaining byte count for Request" | note: Base 1.0 defines the Completion header fields in Figure 2-17 (not in the text extract); the prose rules of the field values are the 2.0 text |
| CHK-TL:SplitLowerAddr | base | 1.0 | 2.7.5 | 2.2.9 | 2.2.9 | 2.2.9 | 2.2.9 | 2.2.9 | "2.0: Lower Address[6:0] – lower byte address for starting byte of Completion" | note: Base 1.0 defines the Completion header fields in Figure 2-17 (not in the text extract); the prose rules of the field values are the 2.0 text |
| CHK-TL:SplitRcb | base | 1.0 | 2.7.6.2 | 2.3.1 | 2.3.1 | 2.3.1 | 2.3.1 | 2.3.1 | "There is a parameter, R, which determines the naturally aligned address boundaries on which a Read Request may be serviced with multiple Completions" | 2.0: the parameter R (64 B or 128 B for a Root Complex, 128 B for every other element) becomes the Read Completion Boundary (RCB), a Link Control bit ("ompleted with one, or in some cases, multiple Completions  The Read Completion Boundary (RCB) parameter determines the naturally aligned address boun"); shares its sentence with PT-TL-07, RT-TL-07 |
| CHK-TL:StableTdata | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:StableTkeep | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:StableTlast | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:StableTuser | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:StraddleCount | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:StraddleDiscontinue | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:StraddleEopEncoding | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:StraddleEopPointer | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:StraddleFieldNonZero | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:StraddleOrder | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:StraddleSopEncoding | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:StraddleSopPointer | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:StraddleTkeepTlast | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:StraddleUpperStart | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:TagVld1WithoutStraddle | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:TagVld1WithoutVld0 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:TkeepAboveWidth | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:TkeepNotContiguous | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:TkeepPartialBeforeLast | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:TuserUnusedNonZero | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:TvalidDrop | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:TvalidMidPacket | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:UnterminatedPacket | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:XSideband | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:XTdata | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:XTkeep | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:XTlast | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:XTready | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:XTuser | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:XTvalid | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |

## P-tile Avalon-ST checker

Source: `crates/ptile-axis/src/check.rs`, `docs/ref/intel_ptile_rules.md`. 75 rules.

| id | kind | from | 1.0 | 2.0 | 3.0 | 4.0 | 5.0 | 6.0 | quote of the introducing text | changes |
|---|---|---|---|---|---|---|---|---|---|---|
| PT-CF-01 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-CF-02 | base | 1.0 | 2.7.1 | 2.2.1 | 2.2.1 | 2.2.1 | 2.2.1 | 2.2.1 | "Permissible values that can be programmed are indicated by the Max_Read_Request_Size Supported in the Device Capabilities register (refer to Section 5" |  |
| PT-CI-01 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-CI-02 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-CI-03 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-CI-04 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-CI-05 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-CI-06 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-CR-01 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-CR-02 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-CR-03 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-CR-04 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-CR-05 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-CR-06 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-CR-07 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-ER-01 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-FL-01 | base | 2.0 | - | 6.6.2 | 6.6.2 | 6.6.2 | 6.6.2 | 6.6.2 | "After an FLR has been initiated by writing a 1b to the Initiate Function Level Reset bit, the Function must complete the FLR within 100 ms." | shares its sentence with RT-FL-01 |
| PT-FL-02 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-FL-03 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-FL-04 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-FL-05 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-FL-06 | base | 4.0 (applied from 3.0) | - | - | - | 9.3.3 | 9.1 | 9.1 | "9.2.2.2 FLR That Targets a VF VFs must support Function Level Reset (FLR)." | shares its sentence with RT-FL-06; note: SR-IOV: companion specification before Base 4.0; applied from 3.0 (see CS-SRIOV-01) |
| PT-FL-07 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-FL-08 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-FR-01 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-FR-02 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-FR-03 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-FR-04 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-FR-05 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-FR-06 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-FR-07 | base | 1.0 | 2.7.1 | 2.2.1 | 2.2.1 | 2.2.1 | 2.2.1 | 2.2.1 | "For TLPs, that include data, the value in the Length field and the actual amount of data included in the TLP must be equal." | shares its sentence with RT-FR-06; note: the data DW count equals the Length field (Length 0 = 1024 DW) in every revision |
| PT-FR-08 | base | 3.0 | - | - | 2.2.10 | 2.2.10 | 2.2.10 | 2.2.10 | "ough 3 of a TLP Prefix are defined by its TLP Prefix type  A TLP that contains a TLP Prefix must have an underlying TLP Header." | shares its sentence with RT-FR-05; note: TLP Prefixes are an ECN to 2.1 contained in Base 3.0 |
| PT-FR-09 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-FR-10 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-FR-12 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-ID-01 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-ID-02 | base | 1.0 | 2.4.2 | 2.2.6.2 | 2.2.6.2 | 2.2.6.2 | 2.2.6.2 | 2.2.6.2 | "Requester ID and Tag combined form a global identifier for each Transaction within a Hierarchy." | 4.0: 10-bit Tags: Tag[9:0]; the Requester may use 10 bit tags when enabled ("The two additional Tag bits, Tag[8] and Tag[9], are not contiguous with other Tag[7:0] bits in the TLP Header."); shares its sentence with RT-ID-02 |
| PT-ID-03 | base | 1.0 | 2.7.1 | 2.2.1 | 2.2.1 | 2.2.1 | 2.2.1 | 2.2.1 | "The data payload of a TLP must not exceed the length specified by the value in the Max_Payload_Size field of the Link Command Register (see Section 5." | shares its sentence with CHK-TL:RqWriteTooLarge, RT-ID-03 |
| PT-ID-04 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-ID-05 | base | 4.0 | - | - | - | 2.2.6.2 | 2.2.6.2 | 2.2.6.2 | "o Receivers/Completers that support 10-Bit Tag Completer capability must handle 10-Bit Tag values correctly, regardless of their 10-Bit Tag Requester " | shares its sentence with RT-ID-05 |
| PT-ID-06 | base | 4.0 | - | - | - | 2.2.6.2 | 2.2.6.2 | 2.2.6.2 | "Requesters that do not support 10-Bit Tag Requester capability must set Tag[9:8] to 00b." | shares its sentence with PT-MP-01, RT-ID-04 |
| PT-IN-01 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-IN-02 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-IN-03 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-IN-04 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-MP-01 | base | 4.0 | - | - | - | 2.2.6.2 | 2.2.6.2 | 2.2.6.2 | "Requesters that do not support 10-Bit Tag Requester capability must set Tag[9:8] to 00b." | shares its sentence with PT-ID-06, RT-ID-04 |
| PT-MP-02 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-RD-01 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-RD-02 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-RD-03 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-RD-04 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-RD-05 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-RD-06 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-RP-01 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-RP-02 | base | 1.0 | 5.5.3 | 7.5.3 | 7.5.3 | 7.5.1.3 | 7.5.1.3 | 7.5.1.3 | "If in the case of a PCI Express-PCI Bridge, equal to the bus number assigned to secondary PCI bus or, in the case of a Switch or Root Complex, equal t" | shares its sentence with RT-RP-02 |
| PT-RP-03 | base | 1.0 | 5.5.3 | 7.5.3 | 7.5.3 | 7.5.1.3 | 7.5.1.3 | 7.5.1.3 | "Primary Bus 18h Timer Number Number Number Secondary Status I/O Limit I/O Base 1Ch Memory Limit Memory Base 20h Prefetchable Memory Limit Prefetchable" | shares its sentence with RT-RP-03 |
| PT-RX-01 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-RX-02 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-RX-03 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-RX-04 | base | 1.0 | 2.7.1 | 2.2.1 | 2.2.1 | 2.2.1 | 2.2.1 | 2.2.1 | "The size of the Memory Read Request is controlled by the Length field o Receivers must check for violations of this rule." | shares its sentence with CHK-TL:RxTooLarge |
| PT-ST-01 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-ST-02 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-TE-01 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-TL-01 | base | 1.0 | 2.7.4.2 | 2.2.5 | 2.2.5 | 2.2.5 | 2.2.5 | 2.2.5 | "o If the Length field for a Request indicates a length of greater than 1DW, this field must not be inactive (must not equal 0000b)" | 2.0: the contiguous Byte Enables rule is added to the byte enable class (non-QW-aligned Memory Requests of 2 DW and Requests of 3 DW or more) (" All non-QW aligned Memory Requests with length of 2 DW (1 QW) and Memory Requests with length of 3 DW or more must enable only bytes that are contig"); shares its sentence with CHK-TL:BeZeroOnMultiDw, RT-TL-01, TL-08 |
| PT-TL-02 | base | 1.0 | 2.7.4.1 | 2.2.4.1 | 2.2.4.1 | 2.2.4.1 | 2.2.4.1 | 2.2.4.1 | "Requests must not specify an Address/Length combination which causes a Memory Space access to cross a 4K boundary." | shares its sentence with CHK-TL:Rq4kCrossing, RT-TL-02 |
| PT-TL-03 | base | 2.0 | - | 2.2.7 | 2.2.7 | 2.2.7 | 2.2.7 | 2.2.7 | "TC[2:0] must be 000b" | shares its sentence with CHK-TL:IoCfgTcAttr, RT-TL-03; note: Base 1.0 has no such list of restrictions: first written in 2.0 |
| PT-TL-04 | base | 3.0 | - | - | 2.2.7 | 2.2.7 | 2.2.7 | 2.2.7 | "ue specified by Max_Read_Request_Size (see Section 7.8.4)  For AtomicOp Requests, architected operand sizes and their associated Length field values " | shares its sentence with CHK-TL:AtomicLength, RT-TL-04 |
| PT-TL-05 | base | 1.0 | 2.8.1 | 2.2.8 | 2.2.8 | 2.2.8 | 2.2.8 | 2.2.8 | "Slot Power Limit Support The Set_Slot_Power_Limit message includes a one DW data payload." | 3.0: LTR and OBFF messages join the fixed-definition messages (TC0, routing, no payload) ("96 FIGURE 2-27: OBFF MESSAGE ..................................................................................................... 97 FIGURE 2-28: COM"); shares its sentence with CHK-TL:MsgRule, RT-TL-05 |
| PT-TL-06 | base | 1.0 | 2.7.5 | 2.2.9 | 2.2.9 | 2.2.9 | 2.2.9 | 2.2.9 | "Completions with a Reserved Completion Status value are treated as if the Completion Status was Unsupported Request (UR)" | 6.0: Configuration Request Retry Status (CRS) is renamed Request Retry Status (RRS) ("Status[2:0] Completion Status Field Value (b) 000 Successful Completion (SC) 001 Unsupported Request (UR) 010 Request Retry Status (RRS) 100 Completer"); shares its sentence with CHK-TL:CplStatusReserved, RT-TL-06 |
| PT-TL-07 | base | 1.0 | 2.7.6.2 | 2.3.1 | 2.3.1 | 2.3.1 | 2.3.1 | 2.3.1 | "There is a parameter, R, which determines the naturally aligned address boundaries on which a Read Request may be serviced with multiple Completions" | 2.0: the parameter R (64 B or 128 B for a Root Complex, 128 B for every other element) becomes the Read Completion Boundary (RCB), a Link Control bit ("ompleted with one, or in some cases, multiple Completions  The Read Completion Boundary (RCB) parameter determines the naturally aligned address boun"); shares its sentence with CHK-TL:SplitRcb, RT-TL-07 |
| PT-TL-08 | base | 1.0 | 2.7.5 | 2.2.9 | 2.2.9 | 2.2.9 | 2.2.9 | 2.2.9 | "Completion headers must supply the same values for the Requester ID, Tag, Attribute and Traffic Class as were supplied in the header of the correspond" | shares its sentence with CHK-TL:CplTcAttr, RT-TL-08 |
| PT-VF-01 | base | 4.0 (applied from 3.0) | - | - | - | 9.3.3 | 9.1 | 9.1 | "o The InitialVFs and TotalVFs fields (see Section 9.3.3.5 and Section 9.3.3.6) are used to discover the maximum number of VFs that can be associated w" | shares its sentence with RT-VF-01; note: SR-IOV: companion specification before Base 4.0; applied from 3.0 (see CS-SRIOV-01) |
| PT-VF-02 | base | 4.0 (applied from 3.0) | - | - | - | 9.3.3 | 9.1 | 9.1 | "The NumVFs field (see Section 9.3.3.7) defines the number of VFs that are enabled when VF Enable is Set in the associated PF." | shares its sentence with RT-VF-02; note: SR-IOV: companion specification before Base 4.0; applied from 3.0 (see CS-SRIOV-01) |
| PT-VF-03 | base | 4.0 (applied from 3.0) | - | - | - | 9.3.3 | 9.1 | 9.1 | "Additionally, if VF MSE is Set, each Enabled VF must respond to PCIe Memory transactions addressing the memory space associated with that VF." | shares its sentence with RT-VF-03; note: SR-IOV: companion specification before Base 4.0; applied from 3.0 (see CS-SRIOV-01) |
| PT-VF-04 | base | 4.0 (applied from 3.0) | - | - | - | 9.3.3 | 9.1 | 9.1 | "1089 TABLE 9-1: VF ROUTING ID ALGORITHM ................................................................................." | shares its sentence with RT-VF-04; note: SR-IOV: companion specification before Base 4.0; applied from 3.0 (see CS-SRIOV-01) |

## R-tile Avalon-ST checker

Source: `crates/rtile-axis/src/check.rs`, `docs/ref/intel_rtile_rules.md`. 74 rules.

| id | kind | from | 1.0 | 2.0 | 3.0 | 4.0 | 5.0 | 6.0 | quote of the introducing text | changes |
|---|---|---|---|---|---|---|---|---|---|---|
| RT-AE-01 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-CI-01 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-CI-02 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-CI-03 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-CI-04 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-CI-05 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-CI-06 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-CR-01 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-CR-02 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-CR-03 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-CR-04 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-CR-05 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-CR-06 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-CR-07 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-CR-08 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-CR-09 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-CR-10 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-FL-01 | base | 2.0 | - | 6.6.2 | 6.6.2 | 6.6.2 | 6.6.2 | 6.6.2 | "After an FLR has been initiated by writing a 1b to the Initiate Function Level Reset bit, the Function must complete the FLR within 100 ms." | shares its sentence with PT-FL-01 |
| RT-FL-02 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-FL-03 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-FL-04 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-FL-05 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-FL-06 | base | 4.0 (applied from 3.0) | - | - | - | 9.3.3 | 9.1 | 9.1 | "9.2.2.2 FLR That Targets a VF VFs must support Function Level Reset (FLR)." | shares its sentence with PT-FL-06; note: SR-IOV: companion specification before Base 4.0; applied from 3.0 (see CS-SRIOV-01) |
| RT-FL-07 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-FL-08 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-FR-01 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-FR-02 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-FR-03 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-FR-04 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-FR-05 | base | 3.0 | - | - | 2.2.10 | 2.2.10 | 2.2.10 | 2.2.10 | "ough 3 of a TLP Prefix are defined by its TLP Prefix type  A TLP that contains a TLP Prefix must have an underlying TLP Header." | shares its sentence with PT-FR-08; note: TLP Prefixes are an ECN to 2.1 contained in Base 3.0 |
| RT-FR-06 | base | 1.0 | 2.7.1 | 2.2.1 | 2.2.1 | 2.2.1 | 2.2.1 | 2.2.1 | "For TLPs, that include data, the value in the Length field and the actual amount of data included in the TLP must be equal." | shares its sentence with PT-FR-07; note: the data DW count equals the Length field (Length 0 = 1024 DW) in every revision |
| RT-FR-07 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-FR-08 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-FR-09 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-FR-10 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-FR-11 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-HP-01 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-ID-01 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-ID-02 | base | 1.0 | 2.4.2 | 2.2.6.2 | 2.2.6.2 | 2.2.6.2 | 2.2.6.2 | 2.2.6.2 | "Requester ID and Tag combined form a global identifier for each Transaction within a Hierarchy." | 4.0: 10-bit Tags: Tag[9:0]; the Requester may use 10 bit tags when enabled ("The two additional Tag bits, Tag[8] and Tag[9], are not contiguous with other Tag[7:0] bits in the TLP Header."); shares its sentence with PT-ID-02 |
| RT-ID-03 | base | 1.0 | 2.7.1 | 2.2.1 | 2.2.1 | 2.2.1 | 2.2.1 | 2.2.1 | "The data payload of a TLP must not exceed the length specified by the value in the Max_Payload_Size field of the Link Command Register (see Section 5." | shares its sentence with CHK-TL:RqWriteTooLarge, PT-ID-03 |
| RT-ID-04 | base | 4.0 | - | - | - | 2.2.6.2 | 2.2.6.2 | 2.2.6.2 | "Requesters that do not support 10-Bit Tag Requester capability must set Tag[9:8] to 00b." | shares its sentence with PT-ID-06, PT-MP-01 |
| RT-ID-05 | base | 4.0 | - | - | - | 2.2.6.2 | 2.2.6.2 | 2.2.6.2 | "o Receivers/Completers that support 10-Bit Tag Completer capability must handle 10-Bit Tag values correctly, regardless of their 10-Bit Tag Requester " | shares its sentence with PT-ID-05 |
| RT-IN-01 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-IN-02 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-IN-03 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-IN-04 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-IN-05 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-MP-01 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-PA-01 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-PT-01 | base | 4.0 | - | - | - | 2.2.8.10 | 2.2.8.10 | 2.2.8.10 | "A PTM Requester must update its stored t1 timestamp when transmitting a PTM Request Message, even if that transmission is a replay." |  |
| RT-RC-01 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-RC-02 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-RC-03 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-RC-04 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-RD-01 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-RD-02 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-RD-03 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-RP-01 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-RP-02 | base | 1.0 | 5.5.3 | 7.5.3 | 7.5.3 | 7.5.1.3 | 7.5.1.3 | 7.5.1.3 | "If in the case of a PCI Express-PCI Bridge, equal to the bus number assigned to secondary PCI bus or, in the case of a Switch or Root Complex, equal t" | shares its sentence with PT-RP-02 |
| RT-RP-03 | base | 1.0 | 5.5.3 | 7.5.3 | 7.5.3 | 7.5.1.3 | 7.5.1.3 | 7.5.1.3 | "Primary Bus 18h Timer Number Number Number Secondary Status I/O Limit I/O Base 1Ch Memory Limit Memory Base 20h Prefetchable Memory Limit Prefetchable" | shares its sentence with PT-RP-03 |
| RT-RX-01 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-RX-02 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-TL-01 | base | 1.0 | 2.7.4.2 | 2.2.5 | 2.2.5 | 2.2.5 | 2.2.5 | 2.2.5 | "o If the Length field for a Request indicates a length of greater than 1DW, this field must not be inactive (must not equal 0000b)" | 2.0: the contiguous Byte Enables rule is added to the byte enable class (non-QW-aligned Memory Requests of 2 DW and Requests of 3 DW or more) (" All non-QW aligned Memory Requests with length of 2 DW (1 QW) and Memory Requests with length of 3 DW or more must enable only bytes that are contig"); shares its sentence with CHK-TL:BeZeroOnMultiDw, PT-TL-01, TL-08 |
| RT-TL-02 | base | 1.0 | 2.7.4.1 | 2.2.4.1 | 2.2.4.1 | 2.2.4.1 | 2.2.4.1 | 2.2.4.1 | "Requests must not specify an Address/Length combination which causes a Memory Space access to cross a 4K boundary." | shares its sentence with CHK-TL:Rq4kCrossing, PT-TL-02 |
| RT-TL-03 | base | 2.0 | - | 2.2.7 | 2.2.7 | 2.2.7 | 2.2.7 | 2.2.7 | "TC[2:0] must be 000b" | shares its sentence with CHK-TL:IoCfgTcAttr, PT-TL-03; note: Base 1.0 has no such list of restrictions: first written in 2.0 |
| RT-TL-04 | base | 3.0 | - | - | 2.2.7 | 2.2.7 | 2.2.7 | 2.2.7 | "ue specified by Max_Read_Request_Size (see Section 7.8.4)  For AtomicOp Requests, architected operand sizes and their associated Length field values " | shares its sentence with CHK-TL:AtomicLength, PT-TL-04 |
| RT-TL-05 | base | 1.0 | 2.8.1 | 2.2.8 | 2.2.8 | 2.2.8 | 2.2.8 | 2.2.8 | "Slot Power Limit Support The Set_Slot_Power_Limit message includes a one DW data payload." | 3.0: LTR and OBFF messages join the fixed-definition messages (TC0, routing, no payload) ("96 FIGURE 2-27: OBFF MESSAGE ..................................................................................................... 97 FIGURE 2-28: COM"); shares its sentence with CHK-TL:MsgRule, PT-TL-05 |
| RT-TL-06 | base | 1.0 | 2.7.5 | 2.2.9 | 2.2.9 | 2.2.9 | 2.2.9 | 2.2.9 | "Completions with a Reserved Completion Status value are treated as if the Completion Status was Unsupported Request (UR)" | 6.0: Configuration Request Retry Status (CRS) is renamed Request Retry Status (RRS) ("Status[2:0] Completion Status Field Value (b) 000 Successful Completion (SC) 001 Unsupported Request (UR) 010 Request Retry Status (RRS) 100 Completer"); shares its sentence with CHK-TL:CplStatusReserved, PT-TL-06 |
| RT-TL-07 | base | 1.0 | 2.7.6.2 | 2.3.1 | 2.3.1 | 2.3.1 | 2.3.1 | 2.3.1 | "There is a parameter, R, which determines the naturally aligned address boundaries on which a Read Request may be serviced with multiple Completions" | 2.0: the parameter R (64 B or 128 B for a Root Complex, 128 B for every other element) becomes the Read Completion Boundary (RCB), a Link Control bit ("ompleted with one, or in some cases, multiple Completions  The Read Completion Boundary (RCB) parameter determines the naturally aligned address boun"); shares its sentence with CHK-TL:SplitRcb, PT-TL-07 |
| RT-TL-08 | base | 1.0 | 2.7.5 | 2.2.9 | 2.2.9 | 2.2.9 | 2.2.9 | 2.2.9 | "Completion headers must supply the same values for the Requester ID, Tag, Attribute and Traffic Class as were supplied in the header of the correspond" | shares its sentence with CHK-TL:CplTcAttr, PT-TL-08 |
| RT-VF-01 | base | 4.0 (applied from 3.0) | - | - | - | 9.3.3 | 9.1 | 9.1 | "o The InitialVFs and TotalVFs fields (see Section 9.3.3.5 and Section 9.3.3.6) are used to discover the maximum number of VFs that can be associated w" | shares its sentence with PT-VF-01; note: SR-IOV: companion specification before Base 4.0; applied from 3.0 (see CS-SRIOV-01) |
| RT-VF-02 | base | 4.0 (applied from 3.0) | - | - | - | 9.3.3 | 9.1 | 9.1 | "The NumVFs field (see Section 9.3.3.7) defines the number of VFs that are enabled when VF Enable is Set in the associated PF." | shares its sentence with PT-VF-02; note: SR-IOV: companion specification before Base 4.0; applied from 3.0 (see CS-SRIOV-01) |
| RT-VF-03 | base | 4.0 (applied from 3.0) | - | - | - | 9.3.3 | 9.1 | 9.1 | "Additionally, if VF MSE is Set, each Enabled VF must respond to PCIe Memory transactions addressing the memory space associated with that VF." | shares its sentence with PT-VF-03; note: SR-IOV: companion specification before Base 4.0; applied from 3.0 (see CS-SRIOV-01) |
| RT-VF-04 | base | 4.0 (applied from 3.0) | - | - | - | 9.3.3 | 9.1 | 9.1 | "1089 TABLE 9-1: VF ROUTING ID ALGORITHM ................................................................................." | shares its sentence with PT-VF-04; note: SR-IOV: companion specification before Base 4.0; applied from 3.0 (see CS-SRIOV-01) |

## Configuration space rules

Source: `crates/pcie4-carc/src/cfgrules.rs`. 25 rules.

| id | kind | from | 1.0 | 2.0 | 3.0 | 4.0 | 5.0 | 6.0 | quote of the introducing text | changes |
|---|---|---|---|---|---|---|---|---|---|---|
| CS-CAP-01 | base | 1.0 | 5.5.1 | 7.5.1 | 7.5.1 | 7.5.1.1 | 7.5.1.1 | 7.5.1.1 | "m ID Subsystem Vendor ID 2Ch Expansion ROM Base Address 30h Reserved Capabilities Pointer 34h Reserved 38h Max_Lat Min_Gnt Interrupt Pin Interrupt Lin" |  |
| CS-EXT-01 | base | 1.0 | 5.9.1 | 7.9.1 | 7.9.1 | 7.6.3 | 7.6.3 | 7.6.3 | "Absence of any Extended Capabilities is required to be indicated by an Enhanced Capability Header with a Capability ID of FFFFh and a Next Capability " |  |
| CS-EXT-02 | base | 1.0 | 5.9.3 | 7.9.3 | 7.12.1 | 7.9.3.1 | 7.9.3 | 7.9.3 | "Device Serial Number Enhanced Capability Header (Offset 00h) ........." |  |
| CS-EXT-03 | base | 3.0 | - | - | 7.8.7 | 7.8.7 | 7.8.7 | 7.8.8 | "Software issues a configuration probe using the Bus Number captured by the Device and the Function Number derived from the ARI Capability register to " |  |
| CS-FLR-01 | base | 2.0 | - | 6.6.2 | 6.6.2 | 6.6.2 | 6.6.2 | 6.6.2 | "FLR modifies the Function state described by this specification as follows:  Function registers and Function-specific state machines" |  |
| CS-HDR-01 | base | 1.0 | 5.5.1 | 7.5.1 | 7.5.1 | 7.5.1.1 | 7.5.1.1 | 7.5.1.1 | "Byte 31 0 Offset Device ID Vendor ID 00h Status Command 04h Class Code Revision ID 08h Master Latency BIST Header Type Cache Line Size 0Ch Timer 10h 1" |  |
| CS-HDR-02 | base | 1.0 | 5.5.1 | 7.5.1 | 7.5.1 | 7.5.1.1 | 7.5.1.1 | 7.5.1.1 | "Byte 31 0 Offset Device ID Vendor ID 00h Status Command 04h Class Code Revision ID 08h Master Latenc" |  |
| CS-HDR-03 | base | 1.0 | 5.5.1 | 7.5.1 | 7.5.1 | 7.5.1.1 | 7.5.1.1 | 7.5.1.1 | "Byte 31 0 Offset Device ID Vendor ID 00h Status Command 04h Class Code Revision ID 08h Master Latency BIST Header Type" |  |
| CS-HDR-04 | base | 1.0 | 5.5.1 | 7.5.1 | 7.5.1 | 7.5.1.1 | 7.5.1.1 | 7.5.1.1 | "4 Capabilities List – Indicates the presence of an extended RO capability list item." |  |
| CS-HDR-05 | base | 1.0 | 5.5.2 | 7.5.2.1 | 7.5.2.1 | 7.5.1.2.1 | 7.5.1.2.1 | 7.5.1.2.1 | "ency BIST Header Type Cache Line Size 0Ch Timer 10h 14h 18h Base Address Registers 1Ch 20h 24h Cardbus CIS Pointer 28h Subsystem ID Subsystem Vendor I" |  |
| CS-HDR-06 | base | 1.0 | 5.5.1 | 7.5.1 | 7.5.1 | 7.5.1.1 | 7.5.1.1 | 7.5.1.1 | "Interrupt Line Register (Offset 3Ch) As in PCI 2.3, the Interrupt Line register communicates interrupt line routing information." |  |
| CS-MSI-01 | base | 2.0 | - | 7.7 | 7.7 | 7.7.1 | 7.7.1 | 7.7.1 | "Hardware is required to update this field so that it is correct if the number of MSI Messages assigned to the Function changes when software writes to" |  |
| CS-MSIX-01 | base | 2.0 | - | 7.7 | 7.7 | 7.7.2 | 7.7.2 | 7.7.2 | "Message Signaled Interrupt (MSI/MSI-X) Two similar but separate mechanisms that enable a Function to request service by writing a system-specified DWO" |  |
| CS-PCIE-01 | base | 1.0 | 5.8 | 7.8 | 7.8 | 7.5.3 | 7.5.3 | 7.5.3 | "1.0 Table 5-10: PCI Express Capabilities Register Bit Location Register Description Attributes 3:0 Capability Version – Indicates PCI-SIG defined PCI " | 2.0: Capability Version is 2h (1h in 1.0); software must accept higher versions ("Must be hardwired to 2h for Functions compliant to this specification.") |
| CS-PCIE-02 | base | 1.0 | 5.8.4 | 7.8.4 | 7.8.4 | 7.5.3.4 | 7.5.3.4 | 7.5.3.4 | "14 12 11 10 9 8 7 5 4 3 2 1 0 RsvdP Correctable Error Reporting Enable Max Read Request Size Non-Fatal Error Reporting Enable Stop Fatal Error Reporti" | 2.0: Initiate Function Level Reset (bit 15) is added to Device Control (FLR Capable in Device Capabilities) ("Endpoints with Function Level Reset Capability set to 1b: FLR Capable Endpoints: Initiate Function Level Reset – A write of 1b initiates Function RW L") |
| CS-PCIE-03 | base | 1.0 | 5.8.4 | 7.8.4 | 7.8.4 | 7.5.3.4 | 7.5.3.4 | 7.5.3.4 | "le Aux Power PM Enable Unsupported Request Reporting Enable Phantom Functions Enable Unsupported Request Severity Extended Tag Field Enable Max Payloa" |  |
| CS-PCIE-04 | base | 1.0 | 5.8.6 | 7.8.6 | 7.8.6 | 7.5.3.6 | 7.5.3.6 | 7.5.3.6 | "9:4 Maximum Link Width - This field indicates the maximum width RO of the given PCI Express Link." | 2.0: Maximum Link Speed 0010b = 5.0 GT/s ("Defined encodings are: 0001b 2.5 GT/s Link speed supported 0010b 5.0 GT/s and 2.5 GT/s Link speeds supported All other encodings are reserved."); 3.0: ASPM Optionality Compliance bit; Maximum Link Speed 0011b = 8.0 GT/s ("22 ASPM Optionality Compliance – This bit must be set to 1b in HwInit all Functions.") |
| CS-PCIE-05 | base | 3.0 | - | - | 7.8.18 | 7.5.3.18 | 7.5.3.18 | 7.5.3.18 | "For software to determine the supported Link speeds for components where the Link Capabilities 2 register is either not implemented, or the value of i" | note: Link Capabilities 2 exists from 2.0 (cross-Link equalization / Retimer fields come later); the Supported Link Speeds Vector first appears in 3.0 |
| CS-PCIE-06 | base | 1.0 | 5.8.8 | 7.8.8 | 7.8.8 | 7.5.3.8 | 7.5.3.8 | 7.5.3.8 | "9:4 Negotiated Link Width – This field indicates the negotiated RO width of the given PCI Express Link." |  |
| CS-PCIE-07 | base | 2.0 | - | 7.8.19 | 7.8.19 | 7.5.3.19 | 7.5.3.19 | 7.5.3.19 | "The Target Link Speed field in the Link Control 2 register sets the upper bound for the Link speed." |  |
| CS-PCIE-08 | base | 2.0 | - | 7.8.16 | 7.8.16 | 7.5.3.16 | 7.5.3.16 | 7.5.3.16 | "2.0 Table 7-23: Device Capabilities 2 Register Bit Location Register Description Attributes 3:0 Completion Timeout Ranges Supported – This field indic" | 4.0: 10-Bit Tag Requester Enable (bit 12) is added to Device Control 2 ("12 10-Bit Tag Requester Enable – This bit, in combination with RW the Extended Tag Field Enable bit in the Device Control register, determines how man") |
| CS-PM-01 | base | 2.0 | - | 7.6 | 7.6 | 7.5.2 | 7.5.2 | 7.5.2 | "If the No_Soft_Reset bit is Clear, functional context is not required to be maintained by the Function in the D3hot state." | note: the rule checks PM version 011b and No_Soft_Reset, both first written in Base 2.0 (1.0 has capability version 010b and no No_Soft_Reset bit) |
| CS-SRIOV-01 | base | 4.0 (applied from 3.0) | - | - | - | 9.3.3 | 9.3.3 | 9.3.3 | "Next Capability Offset PCI Express Extended Capability ID 00h SR-IOV Capabilities 04h SR-IOV Status SR-IOV Control 08h TotalVFs (RO) InitialVFs (RO) 0" | note: SR-IOV is a companion specification (2007) before it is in the Base text of 4.0; cores built to Base 3.0 (PG023-era) implement it, so the checkers apply the rule from 3.0 |
| CS-SRIOV-02 | base | 4.0 (applied from 3.0) | - | - | - | 9.3.3 | 9.3.3 | 9.3.3 | "This field may change value when the lowest-numbered PF’s ARI Capable Hierarchy value changes or when this PF’s NumVFs value changes." | note: SR-IOV is a companion specification (2007) before it is in the Base text of 4.0; cores built to Base 3.0 (PG023-era) implement it, so the checkers apply the rule from 3.0 |
| CS-SRIOV-03 | base | 4.0 (applied from 3.0) | - | - | - | 9.3.3 | 9.3.3 | 9.3.3 | "The value chosen for the System Page Size must be one of the Supported Page Sizes (see Section 9.3.3.12) in the SR-IOV extended capability." | note: SR-IOV is a companion specification (2007) before it is in the Base text of 4.0; cores built to Base 3.0 (PG023-era) implement it, so the checkers apply the rule from 3.0 |

## The `spec_rev` setting of each checker

Default 6.0: every rule, every limit as before the setting existed (the single-function diff of `tools/pcie4/run_all.sh` is identical). A rule that does not exist at the revision is not reported; the limits of the revision replace the 6.0 ones. Every negative test of every checker runs the same defect at all six revisions and expects exactly its own rule ID where the rule exists and nothing where it does not, against the hand-written `pcie_rev::oracle`.

| checker | setting | what the revision changes beyond switching rules off |
|---|---|---|
| CHK-TL (PG213 AXI4-Stream) | `pcie4_axis::check::Checker::set_spec_rev`; Carcilator `+PCIE4_SPEC_REV=` | AtomicOp types from 3.0, LTR / OBFF message codes from 3.0, I/O and Configuration restrictions from 2.0 |
| P-tile / R-tile Avalon-ST | `CheckCfg::spec_rev` (`ptile_axis`, `rtile_axis`); the shared `tlprules::check_request_at` | as CHK-TL; 10-bit tag rules from 4.0, SR-IOV rules from 3.0, FLR from 2.0 |
| Lane checker (128b/130b, 1b/1b, 8b/10b) | `Checker128/64/8::with_spec_rev(RevFilter)` (`pcievhost::specrev`); `ids()`, `reported()`, `ids_at()` | PHY-WID-01 accepts x12 below 6.0; 128b/130b rules from 3.0, Control SKP / Retimer from 4.0, precoding from 5.0, Flit / 1b/1b / L0p at 6.0 |
| Retimer forwarding / Execution checks | `RevFilter::keep_found` over the `Found` lists of `retfwd`, `retltssm`, `l0plink` | Retimer rules from 4.0, Enhanced Link Behavior Control from 5.0 |
| Flit Mode checker | `pcie_flit::check::CheckerConfig::spec_rev`; `rules_hit`, `count`, `reported` | Flit rules at 6.0, the byte enable / ECRC / INTx rules from 1.0, Data Link Feature rules from 4.0 |
| PIPE protocol checker | `pcie_pipe::rules::CheckCfg::rev`; Carcilator `+PIPE_SPEC_REV=` | PIPE-RATE-02 flags Rate encodings the revision does not define; PIPE-DET-04 (Detect.Quiet 64 ms at 1.0, 12 ms from 2.0) |
| Configuration space rules | `pcie4_carc::cfgrules::check_at` | Capability Version 1 at 1.0, Link Capabilities speeds up to the revision's highest rate, ASPM Optionality Compliance from 3.0 |

## Carcilator runs per era

Reading of "a fault run per revision that only that revision flags": a limit that changed at a revision and a rule that exists from it are step functions, so a fault run is one whose rule ID is reported at the revision and not at the revision before it (each is also run at the revision before, to the end, and its ID must be absent).

| run | result |
|---|---|
| pcie4 Gen1 (2.5 GT/s) @ 1.0, Gen2 @ 2.0, Gen3 @ 3.0, Gen4 @ 4.0, Gen5 @ 5.0 | dma_e2e on the width-64 reference endpoint: `PCIE4: PASS`, `CHK-TL: PASS`, 0 violations in all five |
| pcie4 fault: FetchAdd of 3 DW (`tl_fault_atomic`) at 1.0 .. 6.0 | `CHK-TL:AtomicLength` not reported at 1.0 and 2.0, reported at 3.0, 4.0, 5.0 and 6.0 |
| pipe Gen1 @ 1.0, Gen2 @ 2.0, Gen3 @ 3.0, Gen4 @ 4.0, Gen5 @ 5.0 | `PIPE E2E PASS` / `BLK E2E PASS`, no violation |
| pipe fault 1.0: Gen2 build at 1.0 | PIPE-RATE-02 reported (Rate 5.0 GT/s is not defined by 1.0), absent at 2.0 |
| pipe fault 2.0: Detect.Quiet of 30 ms (`+PIPE_MAC_FAULT=30`) | PIPE-DET-04 reported at 2.0 (dwell 12000 us, limit 12 ms), absent at 1.0 (limit 64 ms) |
| pipe fault 2.0: Polling.Active of 30 ms (`+PIPE_MAC_FAULT=31`) | PIPE-POL-01 reported at 2.0 (dwell over the 24 ms limit), absent at 1.0 (Base 1.0 has no Polling.Active timeout) |
| pipe fault 3.0: Equalization Control step skipped (r2, `+BLK_FAULT=1`) | PHY-EQ-01 reported at 3.0, absent at 2.0 |
| pipe fault 4.0: bad Control SKP OS (r3, `+BLK_FAULT=11`) | PHY-SKP-05 reported at 4.0, absent at 3.0 |
| pipe fault 5.0: Transmitter Precoding On below 32 GT/s (r2, `+BLK_FAULT=3`) | PHY-TS-04 reported at 5.0, absent at 4.0 |
| mutation of the version data (`tools/pcie-rev/mutate.py`) | 500 mutants (rule intro / eff, limits, rate and message tables), 500 killed by checker sweeps or the hand-written oracle, 0 survived; report and per-mutant results in `docs/ref/pcie-rev/` |
| pcieVhost back-to-back, Gen3 @ 3.0, Gen4 @ 4.0, Gen5 @ 5.0, Gen6 / Gen6Pam4 / Flit / Gen7 @ 6.0 (`tools/pcie-rev/run_flit_rev.sh`) | the lane checkers of both nodes at the era's revision: no violation, blocks or flits decoded (`usercodeGen6`: 29 flits at 64 GT/s) |
| fault 6.0: Flit CRC (`b2b_rev --fault crc@0`: one TL bit of a Payload flit flipped under a consistent FEC) on `usercodeGen6` and `usercodeGen6Pam4` | `PHY6-FLT-01` reported at 6.0, not reported at 1.0 .. 5.0 (Flit Mode does not exist there; the raw findings still hold it) |
| fault 6.0: Flit Sequence Number 0 on a Payload flit (`--fault seq0@0`) on `usercodeGen6` | `PHY6-DLP-02` reported at 6.0, not reported at 1.0 .. 5.0 |

## Where the 6.0-based model contradicts an older revision (decisions)

| topic | the contradiction | older IP | decision |
|---|---|---|---|
| Capability Version of the PCI Express Capability | The model's configuration space rule CS-PCIE-01 demands Capability Version 2; Base 1.0 says "Must be 1h for this specification" | A Gen1 core built to Base 1.0 / 1.1 reports 1h; Gen2 cores built to 2.0 / 2.1 report 2h; UltraScale+ cores built to 3.0 report 2h | CS-PCIE-01 takes the version of the selected revision (1 at 1.0, 2 from 2.0); the default 6.0 check is unchanged |
| I/O and Configuration request restrictions | CHK-TL IoCfgLength / IoCfgTcAttr (and PT-TL-03 / RT-TL-03) flag Length != 1, TC != 0, Attr != 0; Base 1.0 has no such list of restrictions | A Base 1.0 Root Complex or bridge may legally send an I/O request with a nonzero TC (the TC0-only rule is 2.0) | the rule exists from 2.0; at spec_rev 1.0 it is off (the request still has to fit the I/O format, which the descriptor checks) |
| AtomicOp and TLP Prefix | AtomicOp length/alignment rules and the Prefix rules (PT-FR-08) exist only from Base 3.0; the 6.0 checker flags a malformed AtomicOp | Gen2 cores (PG054 era, Base 2.0) have no AtomicOp or Prefix support; the TLP type values are Reserved there | off below 3.0; a Reserved Fmt/Type is the descriptor checker's business, not an AtomicOp rule |
| Message codes LTR and OBFF | CHK-TL MsgRule checks the TC0 / routing / no-payload rules of LTR (10h) and OBFF (12h); both codes are first in Base 3.0 | A Base 2.0 / 2.1 core does not know 10h / 12h: a Receiver treats them as unsupported | the two codes are not fixed-definition messages below 3.0; MsgRule does not judge them |
| 10-bit Tags | PT-ID-05/06, PT-MP-01, RT-ID-04/05 (T9/T8) exist only from Base 4.0; Base 3.0 and earlier have Tag[7:0] (Extended Tag Field Enable: 8 bit, default 5 bit) | PG213 (Gen4, Base 4.0) cores offer 10-bit tags as an option; PG023 / PG054 / UltraScale cores built to 3.0 never set bits 23 and 19 of DW0 | the T9/T8 rules are off below 4.0; at spec_rev < 4.0 a set T9 or T8 bit is a Reserved bit (the tag is Tag[7:0]) |
| Request Retry Status naming | 6.0 names completion status 010b RRS; 1.0 to 5.0 call it Configuration Request Retry Status (CRS) and give it to Configuration requests only | every pre-6.0 core | the code point is the same; CplStatusReserved is unchanged at every revision (only the name differs, noted in the history) |
| Link widths x12 and x32 | the 6.0 lane checker flags x12 (and x32); Base 1.0 to 5.0 list x1, x2, x4, x8, x12, x16, x32 | x12 Links exist in 1.0 to 5.0 era chipsets | PHY-WID-01 accepts x12 / x32 at spec_rev < 6.0 (the existing `allow_x12` is now `spec_rev`-driven) |
| Detect.Quiet and Polling.Active timeouts | the LTSSM models count scaled slots and use the 6.0 timeouts: Detect.Quiet 12 ms, Polling.Active 24 ms; Base 1.0 has 64 ms and no Polling.Active timeout | a Base 1.0 Gen1 core waits up to 64 ms in Detect.Quiet | PIPE-DET-04 (new, observed on the PIPE pins: TxDetectRx within the Detect.Quiet timeout of the revision) enforces the limit: 30 ms is legal at 1.0 and flagged from 2.0 (Carcilator fault 30). PIPE-POL-01 (new, observed on the PIPE pins: the stretch of TS1 with PAD Link and Lane numbers at 2.5 GT/s ends with the first TS2 within the Polling.Active timeout of the revision) enforces the Polling.Active limit: 30 ms is legal at 1.0 (no timeout) and flagged from 2.0 (24 ms; Carcilator fault 31) |
| Completion Timeout | Base 1.0: the timer must not expire in less than 10 ms; 2.0 on: default range 50 us to 50 ms, programmable ranges A to D; 6.0 Flit Mode Functions 40 to 50 ms | a Base 1.0 core never reports a Completion Timeout before 10 ms | `Limits::cto_min_us` / `cto_max_ms` / `cto_ranges` carry the revision's values (documented above); no checker of this repository observes the Completion Timeout (the model Requesters do not time out), so nothing is enforced and nothing is flagged at any revision |
| Base 1.1 and the point releases | the evidence set is the 1.0 text (2002 layout: parameter R, 64 ms Detect.Quiet), 2.0, 3.0, 4.0, 5.0 and 6.0; real Gen1 IP targets 1.1 | Gen1 cores (Base 1.1) | `spec_rev 1.1` is rejected; the Gen1 runs are labelled 1.0. A difference between 1.0 and 1.1 is not modelled |
| SR-IOV before Base 4.0 | the Base text carries SR-IOV from 4.0; the SR-IOV 1.0 specification (2007) is a companion of 2.0 / 2.1 that cores built to 3.0 implement | PG023-era (Base 3.0) cores with SR-IOV | CS-SRIOV-*, PT/RT-VF-* and the VF FLR rules are applied from 3.0 (`eff`), though their text is 4.0 |
| PIPE and interface-guide rules | PIPE-* (PIPE 7.1), CHK-TL AXI4-Stream, PT-* / RT-* Avalon-ST interface rules have no Base revision | any | never switched by `spec_rev` (the revision in the table is the one that first needs the feature, informational); the only revision-dependent PIPE behaviour is PIPE-RATE-02 (rates the revision defines) and PIPE-DET-04 |
| Data rates and encoding | a 128b/130b wire (8.0 GT/s and above) is outside Base 1.0 and 2.0; 32.0 and 64.0 GT/s are outside 4.0 | Gen2 cores (PG054) do not implement 128b/130b | PIPE-RATE-02 flags a Rate encoding the revision does not define; the 128b/130b lane rules are off below 3.0 (a lane checker is built for one rate: a rate the revision lacks is outside the revision, and the Rate that selects it is what PIPE-RATE-02 reports) |
| Flit Mode | the Flit checker's rules (DL, FC, LP, NG, PL, TL) assume Flit Mode, which exists only in Base 6.0 | every pre-6.0 core is Non-Flit | all Flit-specific rules are off below 6.0; the TL rules whose text is the same in the non-Flit TLP (byte enables, ECRC, INTx on TC0) are 1.0 rules |
| Read Completion Boundary | the checker's Split Completion rule uses RCB 64 B as the smallest; Base 1.0 calls the boundary parameter R (64 B or 128 B for a Root Complex, 128 B for other elements) | a Base 1.0 Endpoint or Switch completes on 128 B boundaries | unchanged: 64 B is the smallest boundary that any revision allows, so no valid older stream is flagged |

