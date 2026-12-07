<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# OTG 3.0 rule catalogue

Generated from `usb3::otg3::OtgRule` by `crates/usb3/tests/otg3.rs` (`USB3_WRITE_CATALOGUE=1`). `OTG3 n` = the On-The-Go and Embedded Host Supplement to the USB Revision 3.0 Specification, revision 1.1. Every rule has a defect that ends with its own ID (`tests/otg3.rs`).

| ID | Name | Source | Rule |
|---|---|---|---|
| OTG3-1 | Descriptor | OTG3 5.1, Table 5-1 | the OTG descriptor is 5 bytes, type 9, bmAttributes D7..4 zero, bcdOTG 0300H for an SS-OTG, SSPC-OTG or SRP / ADP capable SS-PO device |
| OTG3-2 | RoleRequest | OTG3 5.5, Table 5-5 | a HOST_ROLE_REQUEST device notification has Notification Type 4, an RSP Phase of 01b (INITIATE) or 10b (CONFIRM) and zero reserved fields |
| OTG3-3 | RspEnabled | OTG3 5.2.2 | a B-device issues a HOST_ROLE_REQUEST only after the A-device enabled RSP with SET_FEATURE(B3_RSP_ENABLE), and a device that is not RSP capable STALLs that request |
| OTG3-4 | RspOrder | OTG3 5.4.1 | the role swap runs INITIATE (device notification), SET_FEATURE(NTF_HOST_REL), CONFIRM (device notification), Warm Reset, in that order |
| OTG3-5 | RspTiming | OTG3 5.4.3, Table 5-4 | TRSP_ENABLE 2 s from the configuration to SET_FEATURE(B3_RSP_ENABLE), TRSP_ACK 2 s from INITIATE to SET_FEATURE(NTF_HOST_REL), TRSP_CNF 100 ms from the SET_FEATURE to CONFIRM, TRSP_WRST 100 ms from CONFIRM to the Warm Reset |
