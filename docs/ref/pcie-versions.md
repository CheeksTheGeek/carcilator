<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. GENERATED from crates/pcie-rev (data.rs, limits.rs) by `cargo run -p pcie-rev --example gen_doc`; do not edit. Data summarised from the PCI Express Base Specification revisions 1.0 to 6.0 (PCI-SIG) with short cited quotes only; the specification text is licensed and is not reproduced. -->

# PCIe Base Specification version history of every PCIe rule

Every rule ID of the PCIe catalogues (lane, Retimer, Flit, PIPE, TL, P-tile, R-tile, configuration space) has an entry below: the Base revision that introduced it,
its clause in each revision, and the later revisions that changed its text, limit or applicability. The checkers take a `spec_rev` setting (`pcie_rev::SpecRev`, default 6.0,
behaviour at the default identical to before): a rule that did not exist at the chosen revision is off, a limit that changed takes the revision's value.

Revisions read: Base 1.0, 2.0, 3.0, 4.0, 5.0 (full text extracts in `/mnt/ssd/carc-models-specs/pcie-base/versions/`) and 6.0 (`.../tl/pcie6.txt`). Base 1.1 and 2.1 / 3.1 / 4.0a-type point releases are not in the text set: `spec_rev 1.1` is accepted and read as 1.0; an ECN that a later full revision contains (AtomicOp, TLP Prefix, LTR, OBFF: ECNs to 2.1, in 3.0) is dated at the revision that contains it.

Evidence: `tools/pcie-rev/gen.py` looks the rule's section up by heading title in the text of each revision (the clause columns), checks one characteristic sentence of the rule (`anchor`) against every revision (the quote column is the first match in the introducing revision; the generator fails if the anchor is absent there or present earlier, unless the rule is marked as having its text in a figure the extract does not carry) and checks the text of every change entry in the revision it names (a removal: present in the previous revision, absent in this one). `tools/pcie-rev/sect.py` is the manual probe.

Notation: `-` = the rule does not exist in that revision. `kind`: **base** = a rule of the Base Specification; **pipe** = a rule of the PIPE interface specification (Rev 7.1), only the Base revision that first needs the feature is recorded; **vendor** = a rule of an interface guide (Xilinx PG213, Intel Avalon-ST), the revision of the underlying feature, 1.0 where the rule has no Base text (the Base revision does not change it); **model** = defined by this model.

## Summary

| revision | rules introduced (all kinds) | of which Base rules |
|---|---|---|
| 1.0 | 264 | 72 |
| 2.0 | 15 | 15 |
| 3.0 | 52 | 37 |
| 4.0 | 71 | 66 |
| 5.0 | 6 | 6 |
| 6.0 | 108 | 108 |

516 rules in total; 21 carry at least one change entry.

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
| PHY-BLK-01 | base | 3.0 | - | - | 4.2.2.2 | 4.2.2.2 | 4.2.2.2 | 4.2.2.2 | "SDS ORDERED SET" |  |
| PHY-BLK-02 | base | 3.0 | - | - | 4.2.2.2 | 4.2.2.2 | 4.2.2.2 | 4.2.2.2 | "SDS ORDERED SET" |  |
| PHY-BLK-03 | base | 3.0 | - | - | 4.2.2.2 | 4.2.2.2 | 4.2.2.2 | 4.2.2.2 | "SDS ORDERED SET" |  |
| PHY-CMP-01 | base | 3.0 | - | - | 4.2.10 | 4.2.10 | 4.2.10 | 4.2.11 | "Compliance Pattern in 128b/130b" |  |
| PHY-CMP-02 | base | 3.0 | - | - | 4.2.10 | 4.2.10 | 4.2.10 | 4.2.11 | "Compliance Pattern in 128b/130b" |  |
| PHY-CMP-03 | base | 3.0 | - | - | 4.2.10 | 4.2.10 | 4.2.10 | 4.2.11 | "Compliance Pattern in 128b/130b" |  |
| PHY-CMP-04 | base | 3.0 | - | - | 4.2.10 | 4.2.10 | 4.2.10 | 4.2.11 | "Compliance Pattern in 128b/130b" |  |
| PHY-CMP-05 | base | 3.0 | - | - | 4.2.10 | 4.2.10 | 4.2.10 | 4.2.11 | "Compliance Pattern in 128b/130b" |  |
| PHY-CMP-06 | base | 4.0 | - | - | - | 4.2.12 | 4.2.12 | 4.2.13 | "Jitter Measurement Pattern" |  |
| PHY-CMP-07 | base | 1.0 | 4.2.8 | 4.2.8 | 4.2.8 | 4.2.8 | 4.2.8 | 4.2.9 | "Compliance Pattern" | 2.0: the Modified Compliance Pattern is added (Polling.Compliance entered from Polling.Active) ("Modified Compliance Pattern") |
| PHY-CMP-08 | base | 2.0 | - | 4.2.8 | 4.2.8 | 4.2.8 | 4.2.8 | 4.2.9 | "Modified Compliance Pattern" |  |
| PHY-EDS-01 | base | 3.0 | - | - | 4.2.2.3 | 4.2.2.3 | 4.2.2.3 | 4.2.2.3 | "End of Data Stream" |  |
| PHY-EDS-02 | base | 3.0 | - | - | 4.2.2.3 | 4.2.2.3 | 4.2.2.3 | 4.2.2.3 | "End of Data Stream" |  |
| PHY-EDS-03 | base | 3.0 | - | - | 4.2.2.3 | 4.2.2.3 | 4.2.2.3 | 4.2.2.3 | "End of Data Stream" |  |
| PHY-EI-01 | base | 1.0 | 4.2.1.2 | 4.2.4.2 | 4.2.4.2 | 4.2.4.2 | 4.2.4.3 | 4.2.5.3 | "Electrical Idle" |  |
| PHY-EQ-01 | base | 3.0 | - | - | 4.2.3 | 4.2.3 | 4.2.3 | 4.2.4 | "Equalization Control" |  |
| PHY-LBK-01 | base | 1.0 | 4.2.6.10 | 4.2.6.10 | 4.2.6.10 | 4.2.6.10 | 4.2.6.10 | 4.2.7.10 | "Loopback Bit" |  |
| PHY-LBK-02 | base | 2.0 | - | 4.2.6.10 | 4.2.6.10 | 4.2.6.10 | 4.2.6.10 | 4.2.7.10 | "16 consecutive TS1" |  |
| PHY-LBK-03 | base | 2.0 | - | 4.2.6.10 | 4.2.6.10 | 4.2.6.10 | 4.2.6.10 | 4.2.7.10 | "16 consecutive TS1" |  |
| PHY-LBK-04 | base | 2.0 | - | 4.2.6.10 | 4.2.6.10 | 4.2.6.10 | 4.2.6.10 | 4.2.7.10 | "16 consecutive TS1" |  |
| PHY-LBK-05 | base | 5.0 | - | - | - | - | 4.2.6.10 | 4.2.7.10 | "Lane under test" |  |
| PHY-LBK-06 | base | 5.0 | - | - | - | - | 4.2.6.10 | 4.2.7.10 | "Lane under test" |  |
| PHY-LBK-07 | base | 5.0 | - | - | - | - | 4.2.6.10 | 4.2.7.10 | "Lane under test" |  |
| PHY-LBK-08 | base | 5.0 | - | - | - | - | 4.2.6.10 | 4.2.7.10 | "Lane under test" |  |
| PHY-OS-01 | base | 3.0 | - | - | 4.2.2.2 | 4.2.2.2 | 4.2.2.2 | 4.2.2.2 | "Ordered Set Block" |  |
| PHY-OS-02 | base | 3.0 | - | - | 4.2.2.2 | 4.2.2.2 | 4.2.2.2 | 4.2.2.2 | "Ordered Set Block" |  |
| PHY-OS-03 | base | 3.0 | - | - | 4.2.2.2 | 4.2.2.2 | 4.2.2.2 | 4.2.2.2 | "Ordered Set Block" |  |
| PHY-RT-01 | base | 4.0 | - | - | - | 4.2.4.1 | 4.2.4.1 | 4.2.5.1 | "Retimer Present" |  |
| PHY-RT-02 | base | 4.0 | - | - | - | 4.2.4.1 | 4.2.4.1 | 4.2.5.1 | "Retimer Present" |  |
| PHY-RT-03 | base | 4.0 | - | - | - | 4.2.4.1 | 4.2.4.1 | 4.2.5.1 | "Retimer Present" |  |
| PHY-RT-04 | base | 4.0 | - | - | - | 4.2.4.1 | 4.2.4.1 | 4.2.5.1 | "Retimer Present" |  |
| PHY-RTF-01 | base | 4.0 | - | - | - | 4.3.6.7 | 4.3.6.7 | 4.3.6.7 | "Ordered Set Modification Rules" |  |
| PHY-RTF-02 | base | 4.0 | - | - | - | 4.3.6.7 | 4.3.6.7 | 4.3.6.7 | "Ordered Set Modification Rules" |  |
| PHY-RTF-03 | base | 4.0 | - | - | - | 4.3.6.7 | 4.3.6.7 | 4.3.6.7 | "Ordered Set Modification Rules" |  |
| PHY-RTF-04 | base | 4.0 | - | - | - | 4.3.6.7 | 4.3.6.7 | 4.3.6.7 | "Ordered Set Modification Rules" |  |
| PHY-RTF-05 | base | 4.0 | - | - | - | 4.3.6.7 | 4.3.6.7 | 4.3.6.7 | "Ordered Set Modification Rules" |  |
| PHY-RTF-06 | base | 4.0 | - | - | - | 4.3.6.7 | 4.3.6.7 | 4.3.6.7 | "Ordered Set Modification Rules" |  |
| PHY-RTF-07 | base | 4.0 | - | - | - | 4.3.6.7 | 4.3.6.7 | 4.3.6.7 | "Ordered Set Modification Rules" |  |
| PHY-RTF-08 | base | 5.0 | - | - | - | - | 4.3.6.7 | 4.3.6.7 | "Enhanced Link behavior Control" |  |
| PHY-RTF-09 | base | 4.0 | - | - | - | 4.3.6.7 | 4.3.6.7 | 4.3.6.7 | "Ordered Set Modification Rules" |  |
| PHY-RTF-10 | base | 4.0 | - | - | - | 4.3.6.7 | 4.3.6.7 | 4.3.6.7 | "Ordered Set Modification Rules" |  |
| PHY-RTF-11 | base | 4.0 | - | - | - | 4.3.6.7 | 4.3.6.7 | 4.3.6.7 | "Ordered Set Modification Rules" |  |
| PHY-RTF-12 | base | 4.0 | - | - | - | 4.3.6.5 | 4.3.6.5 | 4.3.6.5 | "Electrical Idle Entry Rules" |  |
| PHY-RTF-13 | base | 4.0 | - | - | - | 4.3.6.7 | 4.3.6.7 | 4.3.6.7 | "Ordered Set Modification Rules" |  |
| PHY-RTF-14 | base | 4.0 | - | - | - | 4.3.6 | 4.3.6 | 4.3.6 | "Forwarding Rules" |  |
| PHY-RTF-15 | base | 4.0 | - | - | - | 4.3.8.2 | 4.3.8.2 | 4.3.8.2 | "Retimer latency shall be less than" | 5.0: a 32.0 GT/s row (256 Symbol Times) is added ("Maximum Latency 32 32 64 128 256"); 6.0: a 64.0 GT/s row (512 Symbol Times) is added ("Maximum Latency 32 32 64 128 256 512") |
| PHY-RTF-16 | base | 4.0 | - | - | - | 4.3.8.2 | 4.3.8.2 | 4.3.8.2 | "RETIMER LATENCY LIMIT SRIS" | 5.0: 32.0 GT/s rows are added to the SRIS table ("Retimer Latency Limit SRIS"); 6.0: 64.0 GT/s rows are added to the SRIS table ("Retimer Latency Limit SRIS") |
| PHY-RTX-01 | base | 4.0 | - | - | - | 4.3.6 | 4.3.6 | 4.3.6 | "Execution Mode" |  |
| PHY-RTX-02 | base | 4.0 | - | - | - | 4.3.7.2 | 4.3.7.2 | 4.3.7.2 | "Retimer Equalization Extend" |  |
| PHY-RTX-03 | base | 4.0 | - | - | - | 4.3.7.2 | 4.3.7.2 | 4.3.7.2 | "Retimer Equalization Extend" |  |
| PHY-RTX-04 | base | 4.0 | - | - | - | 4.3.6 | 4.3.6 | 4.3.6 | "Execution Mode" |  |
| PHY-RTX-05 | base | 4.0 | - | - | - | 4.3.7.2 | 4.3.7.2 | 4.3.7.2 | "Retimer Equalization Extend" |  |
| PHY-RTX-06 | base | 4.0 | - | - | - | 4.3.7.2.3 | 4.3.7.2.3 | 4.3.7.2.3 | "Force Timeout" |  |
| PHY-RTX-07 | base | 4.0 | - | - | - | 4.3.7.2.3 | 4.3.7.2.3 | 4.3.7.2.3 | "Force Timeout" |  |
| PHY-RTX-08 | base | 4.0 | - | - | - | 4.3.7.2.3 | 4.3.7.2.3 | 4.3.7.2.3 | "Force Timeout" |  |
| PHY-RTX-09 | base | 4.0 | - | - | - | 4.3.7.2.3 | 4.3.7.2.3 | 4.3.7.2.3 | "Force Timeout" |  |
| PHY-RTX-10 | base | 4.0 | - | - | - | 4.3.7.3 | 4.3.7.3 | 4.3.7.3 | "Slave Loopback" |  |
| PHY-RTX-11 | base | 4.0 | - | - | - | 4.3.7.3 | 4.3.7.3 | 4.3.7.3 | "Slave Loopback" |  |
| PHY-RTX-12 | base | 4.0 | - | - | - | 4.3.6 | 4.3.6 | 4.3.6 | "Execution Mode" |  |
| PHY-RTX-13 | base | 4.0 | - | - | - | 4.3.7.1 | 4.3.7.1 | 4.3.7.1 | "CompLoadBoard" |  |
| PHY-RTX-14 | base | 4.0 | - | - | - | 4.3.7.1 | 4.3.7.1 | 4.3.7.1 | "CompLoadBoard" |  |
| PHY-RTX-15 | base | 4.0 | - | - | - | 4.3.7.1 | 4.3.7.1 | 4.3.7.1 | "CompLoadBoard" |  |
| PHY-RTX-16 | base | 4.0 | - | - | - | 4.3.5 | 4.3.5 | 4.3.5 | "Switching Between Modes" |  |
| PHY-RTX-17 | base | 4.0 | - | - | - | 4.3.5 | 4.3.5 | 4.3.5 | "Switching Between Modes" |  |
| PHY-RTX-18 | base | 4.0 | - | - | - | 4.3.7.2.3 | 4.3.7.2.3 | 4.3.7.2.3 | "Force Timeout" |  |
| PHY-RTX-19 | base | 4.0 | - | - | - | 4.3.7.1 | 4.3.7.1 | 4.3.7.1 | "CompLoadBoard" |  |
| PHY-RTX-20 | base | 4.0 | - | - | - | 4.3.7.1 | 4.3.7.1 | 4.3.7.1 | "CompLoadBoard" |  |
| PHY-RTX-21 | base | 4.0 | - | - | - | 4.3.7.1 | 4.3.7.1 | 4.3.7.1 | "CompLoadBoard" |  |
| PHY-SDS-01 | base | 3.0 | - | - | 4.2.4.6 | 4.2.4.6 | 4.2.4.7 | 4.2.5.7 | "SDS ORDERED SET" |  |
| PHY-SDS-02 | base | 4.0 | - | - | - | 4.2.4.6 | 4.2.4.7 | 4.2.5.7 | "CONTROL SKP ORDERED SET" |  |
| PHY-SKP-01 | base | 3.0 | - | - | 4.2.7.2 | 4.2.7.2 | 4.2.7.2 | 4.2.8.2 | "SKP Ordered Set for 128b/130b" |  |
| PHY-SKP-02 | base | 3.0 | - | - | 4.2.7.2 | 4.2.7.2 | 4.2.7.2 | 4.2.8.2 | "SKP Ordered Set for 128b/130b" |  |
| PHY-SKP-03 | base | 3.0 | - | - | 4.2.7.2 | 4.2.7.2 | 4.2.7.2 | 4.2.8.2 | "SKP Ordered Set for 128b/130b" |  |
| PHY-SKP-04 | base | 3.0 | - | - | 4.2.7.3 | 4.2.7.3 | 4.2.7.3 | 4.2.8.4 | "370 to 375 blocks" |  |
| PHY-SKP-05 | base | 4.0 | - | - | - | 4.2.7.2 | 4.2.7.2 | 4.2.8.2 | "CONTROL SKP ORDERED SET" |  |
| PHY-SKP-06 | base | 1.0 | 4.2.7 | 4.2.7 | 4.2.7.1 | 4.2.7.1 | 4.2.7.1 | 4.2.8.1 | "1180" |  |
| PHY-SKP-07 | base | 1.0 | 4.2.7 | 4.2.7 | 4.2.7.1 | 4.2.7.1 | 4.2.7.1 | 4.2.8.1 | "1180" |  |
| PHY-SKP-08 | base | 1.0 | 4.2.7 | 4.2.7 | 4.2.7.1 | 4.2.7.1 | 4.2.7.1 | 4.2.8.1 | "1180" |  |
| PHY-SYNC-01 | base | 3.0 | - | - | 4.2.2.1 | 4.2.2.1 | 4.2.2.1 | 4.2.2.1 | "Sync Header" |  |
| PHY-SYNC-02 | base | 3.0 | - | - | 4.2.2.1 | 4.2.2.1 | 4.2.2.1 | 4.2.2.1 | "Sync Header" |  |
| PHY-TOK-01 | base | 3.0 | - | - | 4.2.2.3 | 4.2.2.3 | 4.2.2.3 | 4.2.2.3 | "STP Token" |  |
| PHY-TOK-02 | base | 3.0 | - | - | 4.2.2.3 | 4.2.2.3 | 4.2.2.3 | 4.2.2.3 | "STP Token" |  |
| PHY-TOK-03 | base | 3.0 | - | - | 4.2.2.3 | 4.2.2.3 | 4.2.2.3 | 4.2.2.3 | "STP Token" |  |
| PHY-TOK-04 | base | 3.0 | - | - | 4.2.2.3 | 4.2.2.3 | 4.2.2.3 | 4.2.2.3 | "STP Token" |  |
| PHY-TS-01 | base | 3.0 | - | - | 4.2.4.1 | 4.2.4.1 | 4.2.4.1 | 4.2.5.1 | "Equalization Control" |  |
| PHY-TS-02 | base | 3.0 | - | - | 4.2.4.1 | 4.2.4.1 | 4.2.4.1 | 4.2.5.1 | "Equalization Control" |  |
| PHY-TS-03 | base | 3.0 | - | - | 4.2.4.1 | 4.2.4.1 | 4.2.4.1 | 4.2.5.1 | "Equalization Control" |  |
| PHY-TS-04 | base | 5.0 | - | - | - | - | 4.2.4.1 | 4.2.5.1 | "Transmitter Precoding" |  |
| PHY-TS-05 | base | 4.0 | - | - | - | 4.2.4.1 | 4.2.4.1 | 4.2.5.1 | "Retimer Equalization Extend" |  |
| PHY-WID-01 | base | 1.0 | 4.2.4.8 | 4.2.4.9 | 4.2.4.10 | 4.2.4.10 | 4.2.4.11 | 4.2.5.11 | "x8, x12, x16, and x32 links" | 6.0: x12 and x32 are no longer Link widths (Link widths x1, x2, x4, x8, x16) ("5.0: x8, x12, x16, and x32 Links") |

## Lane checker: Flit Mode, 1b/1b, 64.0 GT/s, L0p

Source: `crates/pcievhost/src/specphy` (`checker.rs`, `l0plink.rs`). 37 rules.

| id | kind | from | 1.0 | 2.0 | 3.0 | 4.0 | 5.0 | 6.0 | quote of the introducing text | changes |
|---|---|---|---|---|---|---|---|---|---|---|
| PHY6-CMP-01 | base | 6.0 | - | - | - | - | - | 4.2.14 | "1b/1b" |  |
| PHY6-CMP-02 | base | 6.0 | - | - | - | - | - | 4.2.14 | "1b/1b" |  |
| PHY6-DLP-01 | base | 6.0 | - | - | - | - | - | 4.2.3.4 | "Flit Mode" |  |
| PHY6-DLP-02 | base | 6.0 | - | - | - | - | - | 4.2.3.4 | "Flit Mode" |  |
| PHY6-DLP-03 | base | 6.0 | - | - | - | - | - | 4.2.3.4 | "Flit Mode" |  |
| PHY6-DLP-04 | base | 6.0 | - | - | - | - | - | 4.2.3.4 | "Flit Mode" |  |
| PHY6-EI-01 | base | 6.0 | - | - | - | - | - | 4.2.5.3 | "1b/1b" |  |
| PHY6-EQ-01 | base | 6.0 | - | - | - | - | - | 4.2.5.1 | "TS0" |  |
| PHY6-EQ-02 | base | 6.0 | - | - | - | - | - | 4.2.5.1 | "TS0" |  |
| PHY6-FLT-01 | base | 6.0 | - | - | - | - | - | 4.2.3.4 | "Flit Mode" |  |
| PHY6-FLT-02 | base | 6.0 | - | - | - | - | - | 4.2.3.4 | "Flit Mode" |  |
| PHY6-L0P-01 | base | 6.0 | - | - | - | - | - | 4.2.6.7 | "L0p" |  |
| PHY6-L0P-02 | base | 6.0 | - | - | - | - | - | 4.2.6.7 | "L0p" |  |
| PHY6-L0P-03 | base | 6.0 | - | - | - | - | - | 4.2.6.7 | "L0p" |  |
| PHY6-L0P-04 | base | 6.0 | - | - | - | - | - | 4.2.6.7 | "L0p" |  |
| PHY6-L0P-05 | base | 6.0 | - | - | - | - | - | 4.2.6.7 | "L0p" |  |
| PHY6-L0P-06 | base | 6.0 | - | - | - | - | - | 4.2.6.7 | "L0p" |  |
| PHY6-L0P-07 | base | 6.0 | - | - | - | - | - | 4.2.6.7 | "L0p" |  |
| PHY6-L0P-08 | base | 6.0 | - | - | - | - | - | 4.2.6.7 | "L0p" |  |
| PHY6-L0P-09 | base | 6.0 | - | - | - | - | - | 4.2.6.7 | "L0p" |  |
| PHY6-L0P-10 | base | 6.0 | - | - | - | - | - | 4.2.6.7 | "L0p" |  |
| PHY6-L0P-11 | base | 6.0 | - | - | - | - | - | 4.2.6.7 | "L0p" |  |
| PHY6-L0P-12 | base | 6.0 | - | - | - | - | - | 4.2.6.7 | "L0p" |  |
| PHY6-OS-01 | base | 6.0 | - | - | - | - | - | 4.2.3.1.5 | "1b/1b" |  |
| PHY6-OS-02 | base | 6.0 | - | - | - | - | - | 4.2.3.1.5 | "1b/1b" |  |
| PHY6-SKP-01 | base | 6.0 | - | - | - | - | - | 4.2.8.3 | "1b/1b" |  |
| PHY6-SKP-02 | base | 6.0 | - | - | - | - | - | 4.2.8.3 | "1b/1b" |  |
| PHY6-SKP-03 | base | 6.0 | - | - | - | - | - | 4.2.8.3 | "1b/1b" |  |
| PHY6-SKP-04 | base | 6.0 | - | - | - | - | - | 4.2.8.3 | "1b/1b" |  |
| PHY6-SKP-05 | base | 6.0 | - | - | - | - | - | 4.2.8.3 | "1b/1b" |  |
| PHY6-SKP-06 | base | 6.0 | - | - | - | - | - | 4.2.8.3 | "1b/1b" |  |
| PHY6-TS-01 | base | 6.0 | - | - | - | - | - | 4.2.5.1 | "1b/1b" |  |
| PHY6-TS-02 | base | 6.0 | - | - | - | - | - | 4.2.5.1 | "1b/1b" |  |
| PHY6-TS-03 | base | 6.0 | - | - | - | - | - | 4.2.5.1 | "1b/1b" |  |
| PHY6-TS-04 | base | 6.0 | - | - | - | - | - | 4.2.5.1 | "1b/1b" |  |
| PHY6-TS-05 | base | 6.0 | - | - | - | - | - | 4.2.5.1 | "1b/1b" |  |
| PHY6-TS-06 | base | 6.0 | - | - | - | - | - | 4.2.5.1 | "1b/1b" |  |

## Flit Mode checker (TL, PL, DL, FC, LP, NG)

Source: `crates/pcie-flit/src/check.rs`, `docs/ref/pcie-flit/rules.md`. 80 rules.

| id | kind | from | 1.0 | 2.0 | 3.0 | 4.0 | 5.0 | 6.0 | quote of the introducing text | changes |
|---|---|---|---|---|---|---|---|---|---|---|
| DL-01 | base | 6.0 | - | - | - | - | - | 4.2.3.4.2 | "Flit Mode" |  |
| DL-02 | base | 6.0 | - | - | - | - | - | 4.2.3.4.2 | "Flit Mode" |  |
| DL-03 | base | 6.0 | - | - | - | - | - | 4.2.3.4.2 | "Flit Mode" |  |
| DL-04 | base | 6.0 | - | - | - | - | - | 4.2.3.4.2 | "Flit Mode" |  |
| DL-05 | base | 6.0 | - | - | - | - | - | 4.2.3.4.2 | "Flit Mode" |  |
| DL-06 | base | 6.0 | - | - | - | - | - | 4.2.3.4.2 | "Flit Mode" |  |
| DL-07 | base | 6.0 | - | - | - | - | - | 4.2.3.4.2 | "Flit Mode" |  |
| DL-08 | base | 6.0 | - | - | - | - | - | 4.2.3.4.2 | "Flit Mode" |  |
| DL-09 | base | 6.0 | - | - | - | - | - | 4.2.3.4.2 | "Flit Mode" |  |
| DL-10 | base | 6.0 | - | - | - | - | - | 4.2.3.4.2 | "Flit Mode" |  |
| DL-11 | base | 6.0 | - | - | - | - | - | 4.2.3.4.2 | "Flit Mode" |  |
| DL-12 | base | 6.0 | - | - | - | - | - | 4.2.3.4.2 | "Flit Mode" |  |
| DL-13 | base | 6.0 | - | - | - | - | - | 4.2.3.4.2 | "Flit Mode" |  |
| DL-14 | base | 6.0 | - | - | - | - | - | 4.2.3.4.2 | "Flit Mode" |  |
| DL-15 | base | 6.0 | - | - | - | - | - | 4.2.3.4.2 | "Flit Mode" |  |
| DL-16 | base | 6.0 | - | - | - | - | - | 4.2.3.4.2 | "Flit Mode" |  |
| DL-17 | base | 6.0 | - | - | - | - | - | 4.2.3.4.2 | "Flit Mode" |  |
| DL-18 | base | 6.0 | - | - | - | - | - | 4.2.3.4.2 | "Flit Mode" |  |
| DL-19 | base | 6.0 | - | - | - | - | - | 4.2.3.4.2 | "Flit Mode" |  |
| DL-20 | base | 6.0 | - | - | - | - | - | 4.2.3.4.2 | "Flit Mode" |  |
| DL-21 | base | 6.0 | - | - | - | - | - | 4.2.3.4.2 | "Flit Mode" |  |
| DL-22 | base | 6.0 | - | - | - | - | - | 3.5 | "Flit Mode" |  |
| FC-01 | base | 6.0 | - | - | - | - | - | 3.4.1 | "Dedicated Credit" |  |
| FC-02 | base | 6.0 | - | - | - | - | - | 3.4.1 | "Dedicated Credit" |  |
| FC-03 | base | 6.0 | - | - | - | - | - | 3.4.1 | "Dedicated Credit" |  |
| FC-04 | base | 6.0 | - | - | - | - | - | 3.4.1 | "Dedicated Credit" |  |
| FC-05 | base | 6.0 | - | - | - | - | - | 2.6.1 | "Dedicated Credit" |  |
| FC-06 | base | 6.0 | - | - | - | - | - | 2.6.1 | "Dedicated Credit" |  |
| FC-07 | base | 6.0 | - | - | - | - | - | 2.6.1 | "Dedicated Credit" |  |
| FC-08 | base | 6.0 | - | - | - | - | - | 4.2.3.4.2 | "Optimized_Update_FC" |  |
| FC-09 | base | 6.0 | - | - | - | - | - | 2.6.1 | "Dedicated Credit" |  |
| FC-10 | base | 6.0 | - | - | - | - | - | 2.6.1 | "Dedicated Credit" |  |
| LP-01 | base | 6.0 | - | - | - | - | - | 4.2.6.7 | "L0p" |  |
| LP-02 | base | 6.0 | - | - | - | - | - | 4.2.6.7 | "L0p" |  |
| LP-03 | base | 6.0 | - | - | - | - | - | 4.2.6.7 | "L0p" |  |
| LP-04 | base | 6.0 | - | - | - | - | - | 4.2.6.7 | "L0p" |  |
| LP-05 | base | 6.0 | - | - | - | - | - | 4.2.6.7 | "L0p" |  |
| LP-06 | base | 6.0 | - | - | - | - | - | 4.2.6.7 | "L0p" |  |
| LP-07 | base | 6.0 | - | - | - | - | - | 4.2.6.7 | "L0p" |  |
| LP-08 | base | 6.0 | - | - | - | - | - | 4.2.6.7 | "L0p" |  |
| LP-09 | base | 6.0 | - | - | - | - | - | 4.2.6.7 | "L0p" |  |
| LP-10 | base | 6.0 | - | - | - | - | - | 4.2.6.7 | "L0p" |  |
| LP-11 | base | 6.0 | - | - | - | - | - | 4.2.6.7 | "L0p" |  |
| LP-12 | base | 6.0 | - | - | - | - | - | 4.2.6.7 | "L0p" |  |
| NG-01 | base | 4.0 | - | - | - | 3.3 | 3.3 | 3.3 | "DATA LINK FEATURE" |  |
| NG-02 | base | 6.0 | - | - | - | - | - | 3.3 | "Scaled Flow Control" | note: Scaled Flow Control and the Feature Supported field exist from 4.0; the Flit Mode rule that Scaled Flow Control is Clear is 6.0 only |
| NG-03 | base | 4.0 | - | - | - | 3.3 | 3.3 | 3.3 | "DATA LINK FEATURE" |  |
| NG-04 | base | 4.0 | - | - | - | 3.3 | 3.3 | 3.3 | "DATA LINK FEATURE" |  |
| PL-01 | base | 6.0 | - | - | - | - | - | 4.2.3.4.1 | "Flit Mode" |  |
| PL-02 | base | 6.0 | - | - | - | - | - | 4.2.3.4.1 | "Flit Mode" |  |
| PL-03 | base | 6.0 | - | - | - | - | - | 4.2.3.4.1 | "Flit Mode" |  |
| PL-04 | base | 6.0 | - | - | - | - | - | 4.2.3.4.1 | "Flit Mode" |  |
| TL-01 | base | 6.0 | - | - | - | - | - | 2.2.1.2 | "Flit Mode" |  |
| TL-02 | base | 6.0 | - | - | - | - | - | 2.2.1.2 | "Flit Mode" |  |
| TL-03 | base | 6.0 | - | - | - | - | - | 2.2.1.2 | "Flit Mode" |  |
| TL-04 | base | 6.0 | - | - | - | - | - | 2.2.7.2 | "OHC-A2" |  |
| TL-05 | base | 6.0 | - | - | - | - | - | 2.2.7.2 | "OHC-A2" |  |
| TL-06 | base | 6.0 | - | - | - | - | - | 2.2.9.2 | "OHC-A5" |  |
| TL-07 | base | 6.0 | - | - | - | - | - | 2.2.7.2 | "OHC-A2" |  |
| TL-08 | base | 1.0 | 2.7.4.2 | 2.2.5 | 2.2.5 | 2.2.5 | 2.2.5 | 2.2.5 | "first DW Byte Enables" | note: Flit Mode form of 2.2.5.1; the non-Flit rule is the same text since Base 1.0 (the Flit checker is not run below 6.0) |
| TL-09 | base | 1.0 | 2.7.4.2 | 2.2.5 | 2.2.5 | 2.2.5 | 2.2.5 | 2.2.5 | "first DW Byte Enables" | note: Flit Mode form of 2.2.5.1; the non-Flit rule is the same text since Base 1.0 (the Flit checker is not run below 6.0) |
| TL-10 | base | 1.0 | 2.7.4.2 | 2.2.5 | 2.2.5 | 2.2.5 | 2.2.5 | 2.2.5 | "first DW Byte Enables" | note: Flit Mode form of 2.2.5.1; the non-Flit rule is the same text since Base 1.0 (the Flit checker is not run below 6.0) |
| TL-11 | base | 1.0 | 2.7.4.2 | 2.2.5 | 2.2.5 | 2.2.5 | 2.2.5 | 2.2.5 | "first DW Byte Enables" | note: Flit Mode form of 2.2.5.1; the non-Flit rule is the same text since Base 1.0 (the Flit checker is not run below 6.0) |
| TL-12 | base | 6.0 | - | - | - | - | - | 2.2.1.2 | "OHC-B" |  |
| TL-13 | base | 6.0 | - | - | - | - | - | 2.2.1.2 | "OHC-B" |  |
| TL-14 | base | 6.0 | - | - | - | - | - | 2.2.1.2 | "OHC-B" |  |
| TL-15 | base | 6.0 | - | - | - | - | - | 2.2.1.2 | "OHC-C" |  |
| TL-16 | base | 6.0 | - | - | - | - | - | 2.2.1.2 | "OHC-C" |  |
| TL-17 | base | 6.0 | - | - | - | - | - | 2.2.1.2 | "OHC-C" |  |
| TL-18 | base | 6.0 | - | - | - | - | - | 2.2.1.2 | "OHC-C" |  |
| TL-19 | base | 6.0 | - | - | - | - | - | 2.2.1.2 | "OHC-A1" |  |
| TL-20 | base | 6.0 | - | - | - | - | - | 2.2.1.2 | "OHC-A1" |  |
| TL-21 | base | 6.0 | - | - | - | - | - | 2.2.1.2 | "OHC-C" |  |
| TL-22 | base | 6.0 | - | - | - | - | - | 2.2.1.2 | "OHC-C" |  |
| TL-23 | base | 6.0 | - | - | - | - | - | 2.2.11 | "OHC-E" |  |
| TL-24 | base | 6.0 | - | - | - | - | - | 2.2.11 | "OHC-E" |  |
| TL-25 | base | 6.0 | - | - | - | - | - | 2.2.11 | "OHC-E" |  |
| TL-26 | base | 1.0 | 2.10.2 | 2.7.1 | 2.7.1 | 2.7.1 | 2.7.1 | 2.7.1 | "ECRC" | note: ECRC rules of 2.7.1 (2.10.2 in 1.0); Flit Mode adds the TS encodings |
| TL-27 | base | 1.0 | 2.7.1 | 2.2.8.1 | 2.2.8.1 | 2.2.8.1 | 2.2.8.1 | 2.2.8.1 | "Assert_INTx" | note: INTx messages use TC0 in every revision (2.2.8.1) |
| TL-28 | base | 6.0 | - | - | - | - | - | 2.2.1.2 | "Flit Mode" |  |

## PIPE protocol checker

Source: `crates/pcie-pipe/src/rules.rs`, `regrules.rs`, `docs/ref/pipe/rules.md`. 56 rules.

| id | kind | from | 1.0 | 2.0 | 3.0 | 4.0 | 5.0 | 6.0 | quote of the introducing text | changes |
|---|---|---|---|---|---|---|---|---|---|---|
| PIPE-ASY-01 | pipe | 4.0 | - | - | - | 5.5 | 5.5 | 5.5 | "L1 PM Substates" |  |
| PIPE-ASY-02 | pipe | 4.0 | - | - | - | 5.5 | 5.5 | 5.5 | "L1 PM Substates" |  |
| PIPE-BCN-01 | pipe | 1.0 | 4.3.2.4 | 4.3.5.8 | 4.3.5.7 | 4.2.7.8 | 4.2.7.8 | 4.2.7.8 | "BEACON" | note: the Beacon text moves from the electrical chapter (4.3) to the LTSSM L2 state after 3.0; the mechanism is optional in every revision |
| PIPE-BCN-02 | pipe | 1.0 | 4.3.2.4 | 4.3.5.8 | 4.3.5.7 | 4.2.7.8 | 4.2.7.8 | 4.2.7.8 | "BEACON" | note: the Beacon text moves from the electrical chapter (4.3) to the LTSSM L2 state after 3.0; the mechanism is optional in every revision |
| PIPE-DET-01 | pipe | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: PIPE interface rule; no Base text and no Base revision dependency |
| PIPE-DET-02 | pipe | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: PIPE interface rule; no Base text and no Base revision dependency |
| PIPE-DET-03 | pipe | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: PIPE interface rule; no Base text and no Base revision dependency |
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
| PIPE-PWR-01 | pipe | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: PIPE interface rule; no Base text and no Base revision dependency |
| PIPE-PWR-02 | pipe | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: PIPE interface rule; no Base text and no Base revision dependency |
| PIPE-PWR-03 | pipe | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: PIPE interface rule; no Base text and no Base revision dependency |
| PIPE-PWR-04 | pipe | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: PIPE interface rule; no Base text and no Base revision dependency |
| PIPE-RATE-01 | pipe | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: PIPE interface rule; no Base text and no Base revision dependency |
| PIPE-RATE-02 | pipe | 1.0 | 4.2.4.7 | 4.2.4.8 | 4.2.4.9 | 4.2.4.9 | 4.2.4.10 | 4.2.5.10 | "2.5 Gb/s" | 2.0: 5.0 GT/s is a defined rate (Rate encoding 01b) ("5.0 GT/s"); 3.0: 8.0 GT/s is a defined rate (Rate encoding 10b) ("8.0 GT/s"); 4.0: 16.0 GT/s is a defined rate ("16.0 GT/s"); 5.0: 32.0 GT/s is a defined rate ("32.0 GT/s"); 6.0: 64.0 GT/s is a defined rate ("64.0 GT/s") |
| PIPE-RATE-03 | pipe | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: PIPE interface rule; no Base text and no Base revision dependency |
| PIPE-REG-01 | pipe | 3.0 | - | - | 4.2.3 | 4.2.3 | 4.2.3 | 4.2.4 | "Equalization Control" |  |
| PIPE-REG-02 | pipe | 3.0 | - | - | 4.2.3 | 4.2.3 | 4.2.3 | 4.2.4 | "Equalization Control" |  |
| PIPE-REG-03 | pipe | 3.0 | - | - | 4.2.3 | 4.2.3 | 4.2.3 | 4.2.4 | "Equalization Control" |  |
| PIPE-REG-04 | pipe | 3.0 | - | - | 4.2.3 | 4.2.3 | 4.2.3 | 4.2.4 | "Equalization Control" |  |
| PIPE-REG-05 | pipe | 3.0 | - | - | 4.2.3 | 4.2.3 | 4.2.3 | 4.2.4 | "Equalization Control" |  |
| PIPE-REG-06 | pipe | 3.0 | - | - | 4.2.3 | 4.2.3 | 4.2.3 | 4.2.4 | "Equalization Control" |  |
| PIPE-REG-07 | pipe | 3.0 | - | - | 4.2.3 | 4.2.3 | 4.2.3 | 4.2.4 | "Equalization Control" |  |
| PIPE-REG-08 | pipe | 3.0 | - | - | 4.2.3 | 4.2.3 | 4.2.3 | 4.2.4 | "Equalization Control" |  |
| PIPE-REG-09 | pipe | 3.0 | - | - | 4.2.3 | 4.2.3 | 4.2.3 | 4.2.4 | "Equalization Control" |  |
| PIPE-REG-10 | pipe | 3.0 | - | - | 4.2.3 | 4.2.3 | 4.2.3 | 4.2.4 | "Equalization Control" |  |
| PIPE-REG-11 | pipe | 3.0 | - | - | 4.2.3 | 4.2.3 | 4.2.3 | 4.2.4 | "Equalization Control" |  |
| PIPE-REG-12 | pipe | 3.0 | - | - | 4.2.3 | 4.2.3 | 4.2.3 | 4.2.4 | "Equalization Control" |  |
| PIPE-REG-13 | pipe | 4.0 | - | - | - | 4.2.13 | 4.2.13 | 4.2.18 | "Lane Margining" |  |
| PIPE-REG-14 | pipe | 4.0 | - | - | - | 4.2.13 | 4.2.13 | 4.2.18 | "Lane Margining" |  |
| PIPE-REG-15 | pipe | 4.0 | - | - | - | 4.2.13 | 4.2.13 | 4.2.18 | "Lane Margining" |  |
| PIPE-REG-16 | pipe | 3.0 | - | - | 4.2.3 | 4.2.3 | 4.2.3 | 4.2.4 | "Equalization Control" |  |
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
| CHK-TL:AtomicAlign | base | 3.0 | - | - | 2.2.7 | 2.2.7 | 2.2.7 | 2.2.7 | "ATOMICOP" | note: AtomicOp Requests (FetchAdd, Swap, CAS) are an ECN to 2.1 that Base 3.0 contains; Base 1.0 and 2.0 have no AtomicOp TLP type |
| CHK-TL:AtomicLength | base | 3.0 | - | - | 2.2.7 | 2.2.7 | 2.2.7 | 2.2.7 | "ATOMICOP" | note: AtomicOp Requests (FetchAdd, Swap, CAS) are an ECN to 2.1 that Base 3.0 contains; Base 1.0 and 2.0 have no AtomicOp TLP type |
| CHK-TL:AtomicMsgBeNotOnes | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:BadDwordCount | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:BadRequestType | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:BadSampleShape | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:BeNotContiguous | base | 1.0 | 2.7.4.2 | 2.2.5 | 2.2.5 | 2.2.5 | 2.2.5 | 2.2.5 | "first DW Byte Enables" |  |
| CHK-TL:BeZeroOnMultiDw | base | 1.0 | 2.7.4.2 | 2.2.5 | 2.2.5 | 2.2.5 | 2.2.5 | 2.2.5 | "first DW Byte Enables" |  |
| CHK-TL:ByteEnNotContiguous | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:ByteEnOnNonPayload | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:CcTooLarge | base | 1.0 | 2.7.1 | 2.2.1 | 2.2.1 | 2.2.1 | 2.2.1 | 2.2.1 | "MAX_PAYLOAD_SIZE" |  |
| CHK-TL:CfgEncoding | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:ClientTagReuse | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:CoreTagReuse | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:CplDwordCount | base | 1.0 | 2.7.5 | 2.2.9 | 2.2.9 | 2.2.9 | 2.2.9 | 2.2.9 | "Completion status" | note: Base 1.0 defines the Completion header fields in Figure 2-17 (not in the text extract); the prose rules of the field values are the 2.0 text |
| CHK-TL:CplFirstByteCount | base | 1.0 | 2.7.5 | 2.2.9 | 2.2.9 | 2.2.9 | 2.2.9 | 2.2.9 | "Completion status" | note: Base 1.0 defines the Completion header fields in Figure 2-17 (not in the text extract); the prose rules of the field values are the 2.0 text |
| CHK-TL:CplFirstLowerAddr | base | 1.0 | 2.7.5 | 2.2.9 | 2.2.9 | 2.2.9 | 2.2.9 | 2.2.9 | "Completion status" | note: Base 1.0 defines the Completion header fields in Figure 2-17 (not in the text extract); the prose rules of the field values are the 2.0 text |
| CHK-TL:CplKind | base | 1.0 | 2.7.5 | 2.2.9 | 2.2.9 | 2.2.9 | 2.2.9 | 2.2.9 | "Completion status" | note: Base 1.0 defines the Completion header fields in Figure 2-17 (not in the text extract); the prose rules of the field values are the 2.0 text |
| CHK-TL:CplNoDataFields | base | 1.0 | 2.7.5 | 2.2.9 | 2.2.9 | 2.2.9 | 2.2.9 | 2.2.9 | "Completion status" | note: Base 1.0 defines the Completion header fields in Figure 2-17 (not in the text extract); the prose rules of the field values are the 2.0 text |
| CHK-TL:CplStatusReserved | base | 1.0 | 2.7.5 | 2.2.9 | 2.2.9 | 2.2.9 | 2.2.9 | 2.2.9 | "Configuration Request Retry Status" | 6.0: Configuration Request Retry Status (CRS) is renamed Request Retry Status (RRS) ("RRS") |
| CHK-TL:CplTcAttr | base | 1.0 | 2.7.5 | 2.2.9 | 2.2.9 | 2.2.9 | 2.2.9 | 2.2.9 | "Completion headers must supply the same values for the Requester ID, Tag, Attribute" |  |
| CHK-TL:DescriptorTruncated | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:DiscontinueNoPayload | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:DiscontinueNotLast | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:EopMismatch | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:GapNotNull | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:IoAddr32 | base | 1.0 | 2.7.4 | 2.2.7 | 2.2.7 | 2.2.7 | 2.2.7 | 2.2.7 | "2.0: I/O Requests route by address, using 32-bit Addressing" | note: Base 1.0 has the I/O Request format with a 32-bit address (Figure 2-15); its prose is the 2.0 sentence |
| CHK-TL:IoCfgLength | base | 2.0 | - | 2.2.7 | 2.2.7 | 2.2.7 | 2.2.7 | 2.2.7 | "TC[2:0] must be 000b" | note: Base 1.0 has no such list of restrictions for I/O and Configuration requests: the restrictions are first written in 2.0 |
| CHK-TL:IoCfgTcAttr | base | 2.0 | - | 2.2.7 | 2.2.7 | 2.2.7 | 2.2.7 | 2.2.7 | "TC[2:0] must be 000b" | note: Base 1.0 has no such list of restrictions for I/O and Configuration requests: the restrictions are first written in 2.0 |
| CHK-TL:LastBeOnSingleDw | base | 1.0 | 2.7.4.2 | 2.2.5 | 2.2.5 | 2.2.5 | 2.2.5 | 2.2.5 | "first DW Byte Enables" |  |
| CHK-TL:LengthMismatch | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:MsgRule | base | 1.0 | 2.8.1 | 2.2.8 | 2.2.8 | 2.2.8 | 2.2.8 | 2.2.8 | "Set_Slot_Power_Limit" | 3.0: LTR and OBFF messages join the fixed-definition messages (TC0, routing, no payload) ("OBFF") |
| CHK-TL:NpReqCountRange | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:NpWithoutCredit | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:ParityError | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:RcRequestCompleted | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:Rq4kCrossing | base | 1.0 | 2.7.4.1 | 2.2.4.1 | 2.2.4.1 | 2.2.4.1 | 2.2.4.1 | 2.2.4.1 | "4096" |  |
| CHK-TL:RqDiscontinueFirstBeat | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:RqDiscontinueNonPosted | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:RqNpWhileTagAvZero | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:RqReadTooLarge | base | 1.0 | 2.7.1 | 2.2.1 | 2.2.1 | 2.2.1 | 2.2.1 | 2.2.1 | "MAX_PAYLOAD_SIZE" |  |
| CHK-TL:RqWriteTooLarge | base | 1.0 | 2.7.1 | 2.2.1 | 2.2.1 | 2.2.1 | 2.2.1 | 2.2.1 | "MAX_PAYLOAD_SIZE" |  |
| CHK-TL:RxTooLarge | base | 1.0 | 2.7.1 | 2.2.1 | 2.2.1 | 2.2.1 | 2.2.1 | 2.2.1 | "MAX_PAYLOAD_SIZE" | 6.0: the limit is named Rx_MPS_Limit (Max_Payload_Size or the programmed Rx limit) ("Rx_MPS_Limit") |
| CHK-TL:SeqNumUnissued | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:SopMismatch | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Xilinx PG213 interface rule, no Base text; the Base revision does not change it (descriptor and tag-width fields of the interface follow the core, not the revision) |
| CHK-TL:SplitByteCount | base | 1.0 | 2.7.5 | 2.2.9 | 2.2.9 | 2.2.9 | 2.2.9 | 2.2.9 | "Completion status" | note: Base 1.0 defines the Completion header fields in Figure 2-17 (not in the text extract); the prose rules of the field values are the 2.0 text |
| CHK-TL:SplitLowerAddr | base | 1.0 | 2.7.5 | 2.2.9 | 2.2.9 | 2.2.9 | 2.2.9 | 2.2.9 | "Completion status" | note: Base 1.0 defines the Completion header fields in Figure 2-17 (not in the text extract); the prose rules of the field values are the 2.0 text |
| CHK-TL:SplitRcb | base | 1.0 | 2.7.6.2 | 2.3.1 | 2.3.1 | 2.3.1 | 2.3.1 | 2.3.1 | "parameter, R, which determines the naturally aligned address boundaries" | 2.0: the parameter R (64 B or 128 B for a Root Complex, 128 B for every other element) becomes the Read Completion Boundary (RCB), a Link Control bit ("Read Completion Boundary") |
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
| PT-CF-02 | base | 1.0 | 2.7.1 | 2.2.1 | 2.2.1 | 2.2.1 | 2.2.1 | 2.2.1 | "MAX_PAYLOAD_SIZE" |  |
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
| PT-FL-01 | base | 2.0 | - | 6.6.2 | 6.6.2 | 6.6.2 | 6.6.2 | 6.6.2 | "Function Level Reset" |  |
| PT-FL-02 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-FL-03 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-FL-04 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-FL-05 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-FL-06 | base | 4.0 | - | - | - | 9.3.3 | 9.1 | 9.1 | "Virtual Function" |  |
| PT-FL-07 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-FL-08 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-FR-01 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-FR-02 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-FR-03 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-FR-04 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-FR-05 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-FR-06 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-FR-07 | base | 1.0 | 2.7.1 | 2.2.1 | 2.2.1 | 2.2.1 | 2.2.1 | 2.2.1 | "LENGTH" | note: the data DW count equals the Length field (Length 0 = 1024 DW) in every revision |
| PT-FR-08 | base | 3.0 | - | - | 2.2.10 | 2.2.10 | 2.2.10 | 2.2.10 | "TLP Prefix" | note: TLP Prefixes are an ECN to 2.1 contained in Base 3.0 |
| PT-FR-09 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-FR-10 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-FR-12 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-ID-01 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-ID-02 | base | 1.0 | 2.4.2 | 2.2.6.2 | 2.2.6.2 | 2.2.6.2 | 2.2.6.2 | 2.2.6.2 | "TAG" | 4.0: 10-bit Tags: Tag[9:0]; the Requester may use 10 bit tags when enabled ("10-bit Tag") |
| PT-ID-03 | base | 1.0 | 2.7.1 | 2.2.1 | 2.2.1 | 2.2.1 | 2.2.1 | 2.2.1 | "MAX_PAYLOAD_SIZE" |  |
| PT-ID-04 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-ID-05 | base | 4.0 | - | - | - | 2.2.6.2 | 2.2.6.2 | 2.2.6.2 | "10-bit Tag" |  |
| PT-ID-06 | base | 4.0 | - | - | - | 2.2.6.2 | 2.2.6.2 | 2.2.6.2 | "10-bit Tag" |  |
| PT-IN-01 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-IN-02 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-IN-03 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-IN-04 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-MP-01 | base | 4.0 | - | - | - | 2.2.6.2 | 2.2.6.2 | 2.2.6.2 | "10-bit Tag" |  |
| PT-MP-02 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-RD-01 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-RD-02 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-RD-03 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-RD-04 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-RD-05 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-RD-06 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-RP-01 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-RP-02 | base | 1.0 | 5.5.3 | 7.5.3 | 7.5.3 | 7.5.1.3 | 7.5.1.3 | 7.5.1.3 | "Type 1 Configuration Space Header" |  |
| PT-RP-03 | base | 1.0 | 5.5.3 | 7.5.3 | 7.5.3 | 7.5.1.3 | 7.5.1.3 | 7.5.1.3 | "Type 1 Configuration Space Header" |  |
| PT-RX-01 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-RX-02 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-RX-03 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-RX-04 | base | 1.0 | 2.7.1 | 2.2.1 | 2.2.1 | 2.2.1 | 2.2.1 | 2.2.1 | "MAX_PAYLOAD_SIZE" |  |
| PT-ST-01 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-ST-02 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-TE-01 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| PT-TL-01 | base | 1.0 | 2.7.4.2 | 2.2.5 | 2.2.5 | 2.2.5 | 2.2.5 | 2.2.5 | "first DW Byte Enables" |  |
| PT-TL-02 | base | 1.0 | 2.7.4.1 | 2.2.4.1 | 2.2.4.1 | 2.2.4.1 | 2.2.4.1 | 2.2.4.1 | "4096" |  |
| PT-TL-03 | base | 2.0 | - | 2.2.7 | 2.2.7 | 2.2.7 | 2.2.7 | 2.2.7 | "TC[2:0] must be 000b" | note: Base 1.0 has no such list of restrictions: first written in 2.0 |
| PT-TL-04 | base | 3.0 | - | - | 2.2.7 | 2.2.7 | 2.2.7 | 2.2.7 | "ATOMICOP" |  |
| PT-TL-05 | base | 1.0 | 2.8.1 | 2.2.8 | 2.2.8 | 2.2.8 | 2.2.8 | 2.2.8 | "Set_Slot_Power_Limit" | 3.0: LTR and OBFF messages join the fixed-definition messages ("OBFF") |
| PT-TL-06 | base | 1.0 | 2.7.5 | 2.2.9 | 2.2.9 | 2.2.9 | 2.2.9 | 2.2.9 | "Configuration Request Retry Status" | 6.0: Configuration Request Retry Status (CRS) is renamed Request Retry Status (RRS) ("RRS") |
| PT-TL-07 | base | 1.0 | 2.7.6.2 | 2.3.1 | 2.3.1 | 2.3.1 | 2.3.1 | 2.3.1 | "naturally aligned address boundaries" |  |
| PT-TL-08 | base | 1.0 | 2.7.5 | 2.2.9 | 2.2.9 | 2.2.9 | 2.2.9 | 2.2.9 | "Completion headers must supply the same values for the Requester ID, Tag, Attribute" |  |
| PT-VF-01 | base | 4.0 | - | - | - | 9.3.3 | 9.1 | 9.1 | "Virtual Function" |  |
| PT-VF-02 | base | 4.0 | - | - | - | 9.3.3 | 9.1 | 9.1 | "Virtual Function" |  |
| PT-VF-03 | base | 4.0 | - | - | - | 9.3.3 | 9.1 | 9.1 | "Virtual Function" |  |
| PT-VF-04 | base | 4.0 | - | - | - | 9.3.3 | 9.1 | 9.1 | "Virtual Function" |  |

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
| RT-FL-01 | base | 2.0 | - | 6.6.2 | 6.6.2 | 6.6.2 | 6.6.2 | 6.6.2 | "Function Level Reset" |  |
| RT-FL-02 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-FL-03 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-FL-04 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-FL-05 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-FL-06 | base | 4.0 | - | - | - | 9.3.3 | 9.1 | 9.1 | "Virtual Function" |  |
| RT-FL-07 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-FL-08 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-FR-01 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-FR-02 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-FR-03 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-FR-04 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-FR-05 | base | 3.0 | - | - | 2.2.10 | 2.2.10 | 2.2.10 | 2.2.10 | "TLP Prefix" | note: TLP Prefixes are an ECN to 2.1 contained in Base 3.0 |
| RT-FR-06 | base | 1.0 | 2.7.1 | 2.2.1 | 2.2.1 | 2.2.1 | 2.2.1 | 2.2.1 | "LENGTH" | note: the data DW count equals the Length field (Length 0 = 1024 DW) in every revision |
| RT-FR-07 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-FR-08 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-FR-09 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-FR-10 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-FR-11 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-HP-01 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-ID-01 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-ID-02 | base | 1.0 | 2.4.2 | 2.2.6.2 | 2.2.6.2 | 2.2.6.2 | 2.2.6.2 | 2.2.6.2 | "TAG" | 4.0: 10-bit Tags: Tag[9:0]; the Requester may use 10 bit tags when enabled ("10-bit Tag") |
| RT-ID-03 | base | 1.0 | 2.7.1 | 2.2.1 | 2.2.1 | 2.2.1 | 2.2.1 | 2.2.1 | "MAX_PAYLOAD_SIZE" |  |
| RT-ID-04 | base | 4.0 | - | - | - | 2.2.6.2 | 2.2.6.2 | 2.2.6.2 | "10-bit Tag" |  |
| RT-ID-05 | base | 4.0 | - | - | - | 2.2.6.2 | 2.2.6.2 | 2.2.6.2 | "10-bit Tag" |  |
| RT-IN-01 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-IN-02 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-IN-03 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-IN-04 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-IN-05 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-MP-01 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-PA-01 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-PT-01 | base | 4.0 | - | - | - | 2.2.8.10 | 2.2.8.10 | 2.2.8.10 | "Precision Time Measurement" |  |
| RT-RC-01 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-RC-02 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-RC-03 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-RC-04 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-RD-01 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-RD-02 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-RD-03 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-RP-01 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-RP-02 | base | 1.0 | 5.5.3 | 7.5.3 | 7.5.3 | 7.5.1.3 | 7.5.1.3 | 7.5.1.3 | "Type 1 Configuration Space Header" |  |
| RT-RP-03 | base | 1.0 | 5.5.3 | 7.5.3 | 7.5.3 | 7.5.1.3 | 7.5.1.3 | 7.5.1.3 | "Type 1 Configuration Space Header" |  |
| RT-RX-01 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-RX-02 | vendor | 1.0 | n/a | n/a | n/a | n/a | n/a | n/a |  | note: Intel Avalon-ST interface rule, no Base text; the Base revision does not change it |
| RT-TL-01 | base | 1.0 | 2.7.4.2 | 2.2.5 | 2.2.5 | 2.2.5 | 2.2.5 | 2.2.5 | "first DW Byte Enables" |  |
| RT-TL-02 | base | 1.0 | 2.7.4.1 | 2.2.4.1 | 2.2.4.1 | 2.2.4.1 | 2.2.4.1 | 2.2.4.1 | "4096" |  |
| RT-TL-03 | base | 2.0 | - | 2.2.7 | 2.2.7 | 2.2.7 | 2.2.7 | 2.2.7 | "TC[2:0] must be 000b" | note: Base 1.0 has no such list of restrictions: first written in 2.0 |
| RT-TL-04 | base | 3.0 | - | - | 2.2.7 | 2.2.7 | 2.2.7 | 2.2.7 | "ATOMICOP" |  |
| RT-TL-05 | base | 1.0 | 2.8.1 | 2.2.8 | 2.2.8 | 2.2.8 | 2.2.8 | 2.2.8 | "Set_Slot_Power_Limit" | 3.0: LTR and OBFF messages join the fixed-definition messages ("OBFF") |
| RT-TL-06 | base | 1.0 | 2.7.5 | 2.2.9 | 2.2.9 | 2.2.9 | 2.2.9 | 2.2.9 | "Configuration Request Retry Status" | 6.0: Configuration Request Retry Status (CRS) is renamed Request Retry Status (RRS) ("RRS") |
| RT-TL-07 | base | 1.0 | 2.7.6.2 | 2.3.1 | 2.3.1 | 2.3.1 | 2.3.1 | 2.3.1 | "naturally aligned address boundaries" |  |
| RT-TL-08 | base | 1.0 | 2.7.5 | 2.2.9 | 2.2.9 | 2.2.9 | 2.2.9 | 2.2.9 | "Completion headers must supply the same values for the Requester ID, Tag, Attribute" |  |
| RT-VF-01 | base | 4.0 | - | - | - | 9.3.3 | 9.1 | 9.1 | "Virtual Function" |  |
| RT-VF-02 | base | 4.0 | - | - | - | 9.3.3 | 9.1 | 9.1 | "Virtual Function" |  |
| RT-VF-03 | base | 4.0 | - | - | - | 9.3.3 | 9.1 | 9.1 | "Virtual Function" |  |
| RT-VF-04 | base | 4.0 | - | - | - | 9.3.3 | 9.1 | 9.1 | "Virtual Function" |  |

## Configuration space rules

Source: `crates/pcie4-carc/src/cfgrules.rs`. 25 rules.

| id | kind | from | 1.0 | 2.0 | 3.0 | 4.0 | 5.0 | 6.0 | quote of the introducing text | changes |
|---|---|---|---|---|---|---|---|---|---|---|
| CS-CAP-01 | base | 1.0 | 5.5.1 | 7.5.1 | 7.5.1 | 7.5.1.1 | 7.5.1.1 | 7.5.1.1 | "Header Type" |  |
| CS-EXT-01 | base | 1.0 | 5.9.1 | 7.9.1 | 7.9.1 | 7.6.1 | 7.6.1 | 7.6.1 | "Next Capability Offset" |  |
| CS-EXT-02 | base | 1.0 | 5.9.3 | 7.9.3 | 7.12.1 | 7.9.3.1 | 7.9.3 | 7.9.3 | "DEVICE SERIAL NUMBER" |  |
| CS-EXT-03 | base | 3.0 | - | - | 7.8.7 | 7.8.7 | 7.8.7 | 7.8.8 | "Alternative Routing-ID" |  |
| CS-FLR-01 | base | 2.0 | - | 6.6.2 | 6.6.2 | 6.6.2 | 6.6.2 | 6.6.2 | "Function Level Reset" |  |
| CS-HDR-01 | base | 1.0 | 5.5.1 | 7.5.1 | 7.5.1 | 7.5.1.1 | 7.5.1.1 | 7.5.1.1 | "Header Type" |  |
| CS-HDR-02 | base | 1.0 | 5.5.1 | 7.5.1 | 7.5.1 | 7.5.1.1 | 7.5.1.1 | 7.5.1.1 | "Header Type" |  |
| CS-HDR-03 | base | 1.0 | 5.5.1 | 7.5.1 | 7.5.1 | 7.5.1.1 | 7.5.1.1 | 7.5.1.1 | "Header Type" |  |
| CS-HDR-04 | base | 1.0 | 5.5.1 | 7.5.1 | 7.5.1 | 7.5.1.1 | 7.5.1.1 | 7.5.1.1 | "Header Type" |  |
| CS-HDR-05 | base | 1.0 | 5.5.1 | 7.5.1 | 7.5.1 | 7.5.1.1 | 7.5.1.1 | 7.5.1.1 | "Header Type" |  |
| CS-HDR-06 | base | 1.0 | 5.5.1 | 7.5.1 | 7.5.1 | 7.5.1.1 | 7.5.1.1 | 7.5.1.1 | "Header Type" |  |
| CS-MSI-01 | base | 2.0 | - | 7.7 | 7.7 | 7.7.1 | 7.7.1 | 7.7.1 | "Multiple Message Enable" |  |
| CS-MSIX-01 | base | 2.0 | - | 7.7 | 7.7 | 7.7.2 | 7.7.2 | 7.7.2 | "MSI-X" |  |
| CS-PCIE-01 | base | 1.0 | 5.8 | 7.8 | 7.8 | 7.5.3 | 7.5.3 | 7.5.3 | "Capability Version" | 2.0: Capability Version is 2h (1h in 1.0); software must accept higher versions ("hardwired to 2h") |
| CS-PCIE-02 | base | 1.0 | 5.8.4 | 7.8.4 | 7.8.4 | 7.5.3.4 | 7.5.3.4 | 7.5.3.4 | "Extended Tag Field Enable" | 2.0: Initiate Function Level Reset (bit 15) is added to Device Control (FLR Capable in Device Capabilities) ("Initiate Function Level Reset") |
| CS-PCIE-03 | base | 1.0 | 5.8.4 | 7.8.4 | 7.8.4 | 7.5.3.4 | 7.5.3.4 | 7.5.3.4 | "Extended Tag Field Enable" | 2.0: Initiate Function Level Reset (bit 15) is added to Device Control (FLR Capable in Device Capabilities) ("Initiate Function Level Reset") |
| CS-PCIE-04 | base | 1.0 | 5.8.6 | 7.8.6 | 7.8.6 | 7.5.3.6 | 7.5.3.6 | 7.5.3.6 | "Maximum Link Speed" | 2.0: Maximum Link Speed 0010b = 5.0 GT/s ("0010b"); 3.0: ASPM Optionality Compliance bit; Maximum Link Speed 0011b = 8.0 GT/s ("ASPM Optionality Compliance") |
| CS-PCIE-05 | base | 3.0 | - | - | 7.8.18 | 7.5.3.18 | 7.5.3.18 | 7.5.3.18 | "Supported Link Speeds Vector" | note: Link Capabilities 2 exists from 2.0 (cross-Link equalization / Retimer fields come later); the Supported Link Speeds Vector first appears in 3.0 |
| CS-PCIE-06 | base | 1.0 | 5.8.8 | 7.8.8 | 7.8.8 | 7.5.3.8 | 7.5.3.8 | 7.5.3.8 | "Negotiated Link Width" |  |
| CS-PCIE-07 | base | 2.0 | - | 7.8.19 | 7.8.19 | 7.5.3.19 | 7.5.3.19 | 7.5.3.19 | "Target Link Speed" |  |
| CS-PCIE-08 | base | 2.0 | - | 7.8.16 | 7.8.16 | 7.5.3.16 | 7.5.3.16 | 7.5.3.16 | "Completion Timeout Value" | 4.0: 10-Bit Tag Requester Enable (bit 12) is added to Device Control 2 ("10-Bit Tag Requester Enable") |
| CS-PM-01 | base | 1.0 | 5.6 | 7.6 | 7.6 | 7.5.2 | 7.5.2 | 7.5.2 | "2.0: No_Soft_Reset" | 2.0: No_Soft_Reset bit and PCI Power Management version 1.2 (PM capability version 011b) ("No_Soft_Reset") |
| CS-SRIOV-01 | base | 4.0 | - | - | - | 9.3.3 | 9.3.3 | 9.3.3 | "First VF Offset" | note: SR-IOV (a separate specification before) is part of Base from 4.0 |
| CS-SRIOV-02 | base | 4.0 | - | - | - | 9.3.3 | 9.3.3 | 9.3.3 | "First VF Offset" | note: SR-IOV (a separate specification before) is part of Base from 4.0 |
| CS-SRIOV-03 | base | 4.0 | - | - | - | 9.3.3 | 9.3.3 | 9.3.3 | "First VF Offset" | note: SR-IOV (a separate specification before) is part of Base from 4.0 |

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
| Detect.Quiet and Polling.Active timeouts | the LTSSM model and its checkers use the 6.0 timeouts: Detect.Quiet 12 ms, Polling.Active 24 ms; Base 1.0 has 64 ms and no Polling.Active timeout | a Base 1.0 Gen1 core waits 64 ms in Detect.Quiet | `Limits::detect_quiet_ms` / `polling_active_ms` carry the revision's value; the models count scaled slots, so the figure is a checker bound (LBK entry timeout), not a model constant, and the default is unchanged |
| Completion Timeout | the model's Requester engines time out at the 6.0 default (50 us to 50 ms, Flit Mode 40 to 50 ms); Base 1.0 says the timer must not expire in less than 10 ms | a Base 1.0 core never reports a timeout before 10 ms; programmable ranges A to D are 2.0 | `Limits::cto_min_us` / `cto_ranges` carry the figure; no checker enforces a minimum, so nothing is flagged and the default behaviour is unchanged |
| Data rates and encoding | a 128b/130b wire (8.0 GT/s and above) is outside Base 1.0 and 2.0; 32.0 and 64.0 GT/s are outside 4.0 | Gen2 cores (PG054) do not implement 128b/130b | PIPE-RATE-02 flags a Rate encoding the revision does not define; the 128b/130b lane rules are off below 3.0 (a lane checker is built for one rate: a rate the revision lacks is outside the revision, and the Rate that selects it is what PIPE-RATE-02 reports) |
| Flit Mode | the Flit checker's rules (DL, FC, LP, NG, PL, TL) assume Flit Mode, which exists only in Base 6.0 | every pre-6.0 core is Non-Flit | all Flit-specific rules are off below 6.0; the TL rules whose text is the same in the non-Flit TLP (byte enables, ECRC, INTx on TC0) are 1.0 rules |
| Read Completion Boundary | the checker's Split Completion rule uses RCB 64 B as the smallest; Base 1.0 calls the boundary parameter R (64 B or 128 B for a Root Complex, 128 B for other elements) | a Base 1.0 Endpoint or Switch completes on 128 B boundaries | unchanged: 64 B is the smallest boundary that any revision allows, so no valid older stream is flagged |

