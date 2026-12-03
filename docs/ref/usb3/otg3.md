<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# OTG and Embedded Host supplement 3.0 (revision 1.1): what is modelled

Generated from `usb3::otg3::SECTIONS` by `crates/usb3/tests/otg3.rs` (`USB3_WRITE_CATALOGUE=1`); the test checks that every numbered heading of the supplement (`usb_otg_and_eh_3-0_release_1_1_10may2012.txt`) has a row. The supplement adds to a USB 3.x link: the OTG descriptor with an RSP bit and the release number, the two feature selectors NTF_HOST_REL (51) and B3_RSP_ENABLE (52), the HOST_ROLE_REQUEST device notification and the Role Swap Protocol (RSP) with its timers (Table 5-4). These are modelled at the event level (`RspChecker`, `check_otg_descriptor`; rules in `otg3_rules.md`), at the Rust level and in Carcilator (`fwotg`: the RTL device is an RSP capable B-device, `OTG=1`, the Rust host runs the role swap with marks that become the events of the checker, the Table 5-4 times divided by `+USB3_OTG_SCALE`, **defined here**); the main link checker does not decode SET_FEATURE selectors 51 / 52 (it knows U1 / U2 enable and FUNCTION_SUSPEND), so the events come from the host program. HNP, SRP and ADP are the OTG 2.0 protocols of `crates/usb` (rules `OTG-n`); the connector, cable and electrical chapters and the A- and B-device state diagrams (internal controller states) are not link behaviour.

Classes: **modelled**, **reused** (an existing model or rule), **gap** (digital and specified, not modelled: the note says why), **phys** (connectors, electrical), **info**.

| Section | Title | Class | Rules | Note |
|---|---|---|---|---|
| 1 | Introduction | info | - | scope: SS-OTG, SSPC-OTG, SS-PO and SS-EH devices |
| 1.1 | Overview | info | - | device types and what the supplement adds to USB 3.0 |
| 1.2 | Related Documents | info | - | references |
| 1.3 | Terminology | info | - | shall / should |
| 1.4 | Acronyms and Terms | info | - | definitions |
| 2 | OTG and EH key features | info | - | chapter heading |
| 2.1 | Connectors, cable assemblies and cable adapters | phys | - | Micro-AB receptacle, the USB 3.0 Micro plugs and adapters: mechanical |
| 2.1.1 | SS-OTG and SSPC-OTG Devices | phys | - | connector requirements |
| 2.1.2 | SS-PO Devices | phys | - | connector requirements |
| 2.1.3 | SS-EH Devices | phys | - | connector requirements |
| 2.2 | Support for USB 3.0 and 2.0 | info | - | an OTG device supports SuperSpeed and USB 2.0 signalling on the same connector |
| 2.3 | Symmetry | info | - | either device may act as host or peripheral after a role swap |
| 2.4 | Protocols | info | - | overview of RSP, HNP, SRP and ADP |
| 2.4.1 | USB 3.0 based Role Swap Protocol (RSP) | modelled | OTG3-3, OTG3-4, OTG3-5 | the SuperSpeed role swap, 5.4 |
| 2.4.2 | HNP, SRP and ADP | reused | - | the OTG 2.0 protocols over the USB 2.0 pins: `crates/usb` rules OTG-1 .. OTG-19 (docs/ref/usb2) |
| 2.5 | Capability limitation | info | - | overview |
| 2.5.1 | RSP Support | info | - | RSP is optional; announced by the OTG descriptor RSP bit (5.1.2) |
| 2.5.2 | Operating speeds | info | - | SuperSpeed OTG devices operate at SuperSpeed (Gen 1) and USB 2.0 speeds |
| 2.5.3 | Targeted Peripheral List | info | - | a list the A-device's platform keeps: not a link behaviour |
| 2.6 | No Silent Failures | info | - | an unsupported device is reported to the user |
| 3 | Electrical characteristics | phys | - | chapter: electrical (VBUS, ID, the 3.0 pins): no analog layer in the models |
| 4 | Signaling Characteristics | phys | - | chapter: points to the USB 3.0 and USB 2.0 signalling |
| 5 | Device Framework | modelled | - | chapter heading |
| 5.1 | OTG descriptor | modelled | OTG3-1 | Table 5-1, `check_otg_descriptor` |
| 5.1.1 | SRP, HNP and ADP support | reused | OTG3-1 | bmAttributes D0..D2 unchanged from OTG 2.0 |
| 5.1.2 | RSP support | modelled | OTG3-1 | bmAttributes D3 |
| 5.1.3 | OTG and EH supplement release number | modelled | OTG3-1 | bcdOTG 0300H |
| 5.2 | Standard Device Features | modelled | OTG3-3 | Table 5-2: NTF_HOST_REL 51, B3_RSP_ENABLE 52 (the USB 3.2 chapter 9 feature selectors; the checker's SET_FEATURE parse knows U1 / U2 enable and FUNCTION_SUSPEND only) |
| 5.2.1 | NTF_HOST_REL | modelled | OTG3-4 | SET_FEATURE only in the Address or Configured state, default control pipe only (a Request Error otherwise) |
| 5.2.2 | B3_RSP_ENABLE | modelled | OTG3-3, OTG3-5 | within TRSP_ENABLE of the configuration; a device that is not RSP capable STALLs it |
| 5.3 | Port capabilities for OTG devices operating at SuperSpeed | gap | U3-N7 | Table 5-3: an OTG device sets only one of the Downstream / Upstream bits of the Port Capability LMP (1:16, 1:17) by its role; the Port Capability LMP is checked by U3-N7, the role mapping is a controller state (not an event of the link) |
| 5.4 | Role Swap Protocol (RSP) | modelled | OTG3-4, OTG3-5 | the four steps |
| 5.4.1 | RSP Process | modelled | OTG3-4 | INITIATE, SET_FEATURE(NTF_HOST_REL), CONFIRM, Warm Reset |
| 5.4.2 | RSP Boundary Case | gap | - | an A-peripheral that receives SET_FEATURE(NTF_HOST_REL) before a notification: the device goes straight to the host role (controller state) |
| 5.4.3 | RSP Timing Parameters | modelled | OTG3-5 | Table 5-4: TRSP_ENABLE, TRSP_ACK, TRSP_CNF, TRSP_WRST modelled; the error timers TRSP_ACK_ERR (2.5 .. 3 s), TRSP_CNF_ERR and TRSP_WRST_ERR (150 .. 200 ms) are the checker's late bounds (`advance`) |
| 5.5 | Device Notification TP (HOST_ROLE_REQUEST) | modelled | OTG3-2, U3-X8 | Table 5-5: type 4, RSP Phase INITIATE / CONFIRM; the link checker (U3-X8) validates notification types 1 .. 5 |
| 5.6 | Role Negotiation Consequences | gap | - | what the two ports do to their link after a swap (a Warm Reset, new Port Capability exchange with the roles exchanged): controller behaviour |
| 6 | State Diagram | gap | - | chapter heading |
| 6.1 | Common State Diagram | gap | - | the A-device and B-device state diagrams are the OTG controller's internal states with inputs, outputs and timers; the pin-visible parts are the RSP steps and the OTG 2.0 HNP / SRP / ADP of the USB 2.0 models |
| 6.2 | A-device USB 3.0 State Diagram | gap | - | internal state diagram |
| 6.2.1 | All States | gap | - | internal state diagram |
| 6.3 | B-device USB 3.0 State Diagram | gap | - | internal state diagram |
| 6.3.1 | All States | gap | - | internal state diagram |
| 6.4 | State Machine Parameters | gap | - | inputs, outputs, constants and timers of the state diagrams |
| 6.4.1 | Common Inputs | gap | - | inputs of the state diagrams |
| 6.4.2 | USB 3.0 A-device Inputs | gap | - | inputs of the state diagrams |
| 6.4.3 | USB 3.0 B-device Inputs | gap | - | inputs of the state diagrams |
| 6.4.4 | Outputs | gap | - | outputs of the state diagrams |
| 6.4.5 | Internal Constants | gap | - | constants of the state diagrams |
| 6.4.6 | Timers | gap | - | timers of the state diagrams (the RSP ones are Table 5-4) |

50 sections: 12 modelled, 2 reused, 16 gap, 6 phys, 14 info.
