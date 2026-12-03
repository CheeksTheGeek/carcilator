<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# SSIC rule catalogue

Generated from `usb3::ssic::SsicRule` by `crates/usb3/tests/ssic.rs` (`USB3_WRITE_CATALOGUE=1`). `SSIC n` = the Inter-Chip Supplement to the USB Revision 3.0 Specification, revision 1.02. Every rule has a defect that ends with its own ID (`tests/ssic.rs`).

| ID | Name | Source | Rule |
|---|---|---|---|
| SSIC-1 | Parity | SSIC 2.5.2 (Figure 2-1) | the P bit of an RRAP packet makes the parity of the entire 32-bit packet odd |
| SSIC-2 | Reserved | SSIC 2.5.2 (Figure 2-1) | the Rsvd fields of an RRAP packet are zero |
| SSIC-3 | Pairing | SSIC 2.5.2 | a Target answers a Write Command with a Write Response and a Read Command with a Read Response, one response per command, and sends no response to a command that has not been received (with valid parity) |
| SSIC-4 | TargetTime | SSIC 2.5.2, 2.5.4 Table 2-6 (tRRAPTargetResponse 50 ms) | a Target transmits the response within tRRAPTargetResponse (50 ms) of receiving a Command whose parity is valid, writes to reserved and no-effect registers included |
| SSIC-5 | MasterWait | SSIC 2.5.2, 2.5.4 Table 2-6 (tRRAPInitiatorResponse 60 ms) | a Master issues no Command and does not retry one before the Target's Response or tRRAPInitiatorResponse (60 ms) after the Command |
| SSIC-6 | ReservedRegs | SSIC 2.5.2 Table 2-5 | a Read Response from a reserved register (UpperAddr 6H .. DH, 4H / 05H .. FEH, 5H / 01H .. FFH) returns zero |
