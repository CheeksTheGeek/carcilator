<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# USB class rule catalogue

Generated from the `usbclass::Rule` enum by `tests/catalogue.rs` (`USBCLASS_WRITE_CATALOGUE=1`); the test fails if this file and the enum disagree.
`ID` is stable. `Source` is the document and section / table of the specification text under `/mnt/ssd/carc-models-specs/usbclass` (or `usbcts`), or `defined here`.
Every row has a negative test (`tests/negatives.rs`, exhaustive over the enum) that must report exactly that ID.

| ID | Name | Source | Rule |
|----|------|--------|------|
| GEN-1 | CfgWalk | USB 2.0 9.5, 9.6.3 | the configuration descriptor set is a walkable chain of descriptors: every bLength is at least 2 and stays inside the set, and wTotalLength is the length of the set |
| GEN-2 | IadOrder | ECN Interface Association Descriptor (iadclasscode_r10), USB 2.0 9.6.4 | an interface association descriptor precedes the interfaces it groups, its bFirstInterface / bInterfaceCount name interfaces of the configuration, and the associated interfaces are consecutive |
| GEN-3 | IfaceCount | USB 2.0 9.6.3 (bNumInterfaces), 9.6.5 (bNumEndpoints) | bNumInterfaces of the configuration is the number of distinct interface numbers, and bNumEndpoints of an interface descriptor is the number of endpoint descriptors that follow it |
| CDC-1 | CdcHeader | CDC 1.2 5.2, 5.2.3.1, Tables 12, 15 | the class-specific descriptors of a Communications Class interface are CS_INTERFACE descriptors and the first one is the Header Functional Descriptor (5 bytes, subtype 00h) |
| CDC-2 | CdcUnion | CDC 1.2 5.2.3.2, Table 16 | the Union Functional Descriptor is 4 + N bytes with N >= 1 subordinate interfaces, and the control and subordinate interface numbers are interfaces of the configuration |
| CDC-3 | CdcDataIface | CDC 1.2 Tables 6, 10, 3.4.2 | a Data Class interface has bInterfaceClass 0Ah and bInterfaceSubClass 00h and the data endpoints are bulk |
| CDC-4 | CdcDevClass | CDC 1.2 Table 8 (5.1.1) | when the device descriptor carries the Communications Device Class code 02h its bDeviceSubClass and bDeviceProtocol are 00h |
| CDC-5 | CdcNotif | CDC 1.2 6.3, Table 20 | a notification is 8 header bytes (bmRequestType A1h, bNotificationCode, wValue, wIndex, wLength) followed by exactly wLength data bytes, and the notification code is a defined one |
| CDC-6 | CdcStall | PSTN 1.2 6.2.2 (Abstract Control Model requests) | a class-specific request that is not in the request table of the interface's subclass is answered with STALL |
| ACM-1 | AcmDesc | PSTN 1.2 5.3.2, Table 4; CDC 1.2 5.2.3 (Call Management) | the Abstract Control Management descriptor is 4 bytes with bmCapabilities D7..D4 zero; the Call Management descriptor is 5 bytes and its bDataInterface names an interface of the configuration |
| ACM-2 | AcmIface | PSTN 1.2 Table 1, Table 4 (D1, D3), 6.5 (notifications on the Communications Class interface) | an Abstract Control Model interface has bInterfaceSubClass 02h, and when bmCapabilities has D1 (Serial_State) or D3 (Network_Connection) set the interface has an interrupt IN endpoint for the notification element |
| ACM-3 | AcmLcLen | PSTN 1.2 6.3.10, 6.3.11, Table 17 | SET_LINE_CODING carries a 7-byte Line Coding structure (wValue 0, wLength 7) and GET_LINE_CODING returns 7 bytes |
| ACM-4 | AcmLcValue | PSTN 1.2 Table 17 | a Line Coding structure has bCharFormat 0..2, bParityType 0..4 and bDataBits 5, 6, 7, 8 or 16 |
| ACM-5 | AcmLcReadback | PSTN 1.2 6.3.10, 6.3.11, Table 4 (D1); defined here: what GET_LINE_CODING returns after a successful SET_LINE_CODING | when the device advertises D1 (Set_Line_Coding, Get_Line_Coding), GET_LINE_CODING returns the structure the last successful SET_LINE_CODING set |
| ACM-6 | AcmCtrlLine | PSTN 1.2 6.3.12, Table 18; 6.3.13 | SET_CONTROL_LINE_STATE has wLength 0 and wValue bits D15..D2 zero, SEND_BREAK has wLength 0 |
| ACM-7 | AcmSerialState | PSTN 1.2 6.5.4, Table 31 | a SERIAL_STATE notification has wValue 0, wLength 2, an interface number in wIndex and a UART state bitmap with D15..D7 zero |
| ACM-8 | AcmRequestSupport | PSTN 1.2 6.2.2, Table 4 (D1); Table 11 | a device that advertises D1 accepts SET_LINE_CODING, GET_LINE_CODING and SET_CONTROL_LINE_STATE without STALL |
