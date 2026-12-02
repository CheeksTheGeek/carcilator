// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The USB class rule catalogue. `docs/ref/usbclass/rules.md` is generated from this enum by `tests/catalogue.rs` and gated against it;
//! `tests/negatives.rs` has one negative test per rule (an exhaustive `match`, so a rule without one cannot exist).
//!
//! ID prefixes: `GEN` structure shared by all classes, `CDC` communications class base, `ACM` abstract control model,
//! `ECM` Ethernet control model, `NCM` network control model, `MBIM`, `MSC` / `BOT` / `SCSI` mass storage, `UASP`, `HID`, `UVC`, `UAC`,
//! `BB` Billboard, `TMC` USBTMC, `MTP`, `SIC` still image. Sources are the class specifications under `/mnt/ssd/carc-models-specs/usbclass`
//! and `usbcts`, cited by section / table of the text; "defined here" marks a limit or a choice the specification leaves open.

use crate::Ps;
use periph::{Violation, rule_enum};

rule_enum! {
    /// A USB class protocol or descriptor rule.
    pub enum Rule {
        // ---- GEN: shared structure -----------------------------------------------------------------------------------------
        CfgWalk => ("GEN-1", "USB 2.0 9.5, 9.6.3", "the configuration descriptor set is a walkable chain of descriptors: every bLength is at least 2 and stays inside the set, and wTotalLength is the length of the set"),
        IadOrder => ("GEN-2", "ECN Interface Association Descriptor (iadclasscode_r10), USB 2.0 9.6.4", "an interface association descriptor precedes the interfaces it groups, its bFirstInterface / bInterfaceCount name interfaces of the configuration, and the associated interfaces are consecutive"),
        IfaceCount => ("GEN-3", "USB 2.0 9.6.3 (bNumInterfaces), 9.6.5 (bNumEndpoints)", "bNumInterfaces of the configuration is the number of distinct interface numbers, and bNumEndpoints of an interface descriptor is the number of endpoint descriptors that follow it"),
        // ---- CDC: communications class base (USB CDC 1.2 with errata) -------------------------------------------------------
        CdcHeader => ("CDC-1", "CDC 1.2 5.2, 5.2.3.1, Tables 12, 15", "the class-specific descriptors of a Communications Class interface are CS_INTERFACE descriptors and the first one is the Header Functional Descriptor (5 bytes, subtype 00h)"),
        CdcUnion => ("CDC-2", "CDC 1.2 5.2.3.2, Table 16", "the Union Functional Descriptor is 4 + N bytes with N >= 1 subordinate interfaces, and the control and subordinate interface numbers are interfaces of the configuration"),
        CdcDataIface => ("CDC-3", "CDC 1.2 Tables 6, 10, 3.4.2", "a Data Class interface has bInterfaceClass 0Ah and bInterfaceSubClass 00h and the data endpoints are bulk"),
        CdcDevClass => ("CDC-4", "CDC 1.2 Table 8 (5.1.1)", "when the device descriptor carries the Communications Device Class code 02h its bDeviceSubClass and bDeviceProtocol are 00h"),
        CdcNotif => ("CDC-5", "CDC 1.2 6.3, Table 20", "a notification is 8 header bytes (bmRequestType A1h, bNotificationCode, wValue, wIndex, wLength) followed by exactly wLength data bytes, and the notification code is a defined one"),
        CdcStall => ("CDC-6", "PSTN 1.2 6.2.2 (Abstract Control Model requests)", "a class-specific request that is not in the request table of the interface's subclass is answered with STALL"),
        // ---- ACM: abstract control model (PSTN 1.2) --------------------------------------------------------------------------
        AcmDesc => ("ACM-1", "PSTN 1.2 5.3.2, Table 4; CDC 1.2 5.2.3 (Call Management)", "the Abstract Control Management descriptor is 4 bytes with bmCapabilities D7..D4 zero; the Call Management descriptor is 5 bytes and its bDataInterface names an interface of the configuration"),
        AcmIface => ("ACM-2", "PSTN 1.2 Table 1, Table 4 (D1, D3), 6.5 (notifications on the Communications Class interface)", "an Abstract Control Model interface has bInterfaceSubClass 02h, and when bmCapabilities has D1 (Serial_State) or D3 (Network_Connection) set the interface has an interrupt IN endpoint for the notification element"),
        AcmLcLen => ("ACM-3", "PSTN 1.2 6.3.10, 6.3.11, Table 17", "SET_LINE_CODING carries a 7-byte Line Coding structure (wValue 0, wLength 7) and GET_LINE_CODING returns 7 bytes"),
        AcmLcValue => ("ACM-4", "PSTN 1.2 Table 17", "a Line Coding structure has bCharFormat 0..2, bParityType 0..4 and bDataBits 5, 6, 7, 8 or 16"),
        AcmLcReadback => ("ACM-5", "PSTN 1.2 6.3.10, 6.3.11, Table 4 (D1); defined here: what GET_LINE_CODING returns after a successful SET_LINE_CODING", "when the device advertises D1 (Set_Line_Coding, Get_Line_Coding), GET_LINE_CODING returns the structure the last successful SET_LINE_CODING set"),
        AcmCtrlLine => ("ACM-6", "PSTN 1.2 6.3.12, Table 18; 6.3.13", "SET_CONTROL_LINE_STATE has wLength 0 and wValue bits D15..D2 zero, SEND_BREAK has wLength 0"),
        AcmSerialState => ("ACM-7", "PSTN 1.2 6.5.4, Table 31", "a SERIAL_STATE notification has wValue 0, wLength 2, an interface number in wIndex and a UART state bitmap with D15..D7 zero"),
        AcmRequestSupport => ("ACM-8", "PSTN 1.2 6.2.2, Table 4 (D1); Table 11", "a device that advertises D1 accepts SET_LINE_CODING, GET_LINE_CODING and SET_CONTROL_LINE_STATE without STALL"),
        // ---- MSC: mass storage descriptors, Bulk-Only Transport, SCSI subset ---------------------------------------------------
        MscIface => ("MSC-1", "MSC compliance 1.1a assertions 5.1.5, 5.1.6, 5.1.7; BOT 1.0 Table 4.5", "a Mass Storage interface has bInterfaceClass 08h, bInterfaceSubClass 01h..06h and bInterfaceProtocol 50h (Bulk-Only), 62h (UAS) or 00h / 01h (CBI)"),
        MscEndpoints => ("MSC-2", "BOT 1.0 4.3, 4.4, 4.4.1, 4.4.2; MSC compliance 5.1.8", "a Bulk-Only interface has at least two endpoints, a bulk IN and a bulk OUT, and their bInterval is 00h"),
        MscPacketSize => ("MSC-3", "BOT 1.0 4.4.1 (8, 16, 32 or 64 at full speed); USB 2.0 5.8.3 (512 at high speed); USB 3.2 9.6.6 (1024 at SuperSpeed)", "the bulk endpoints of a mass storage interface have the bulk packet size of the bus speed"),
        MscSerial => ("MSC-4", "MSC compliance 5.1.1, 5.1.2, 5.1.3; BOT 1.0 4.1.1, 4.1.2", "a Bulk-Only device has a serial number string (iSerialNumber non-zero) of at least 12 characters, each one of 0-9 and A-F"),
        BotCbwFlags => ("BOT-1", "BOT 1.0 5.1 (bmCBWFlags, bCBWLUN, bCBWCBLength)", "the host sets bmCBWFlags bits 6..0 to zero, bCBWLUN bits 7..4 to zero and bCBWCBLength bits 7..5 to zero"),
        BotCbLength => ("BOT-2", "BOT 1.0 5.1 (bCBWCBLength: the only legal values are 1 through 16); MSC compliance 5.2.3", "bCBWCBLength is in the range 1..16"),
        BotLun => ("BOT-3", "BOT 1.0 3.2 (the host shall not send a CBW to a non-existing LUN)", "bCBWLUN is at most the value Get Max LUN returned (0 when the request was not issued or STALLed)"),
        BotQueue => ("BOT-4", "BOT 1.0 3.4", "the host does not send a CBW before it has received the CSW of the outstanding command or performed a reset"),
        BotCbwValid => ("BOT-5", "BOT 1.0 6.2.1, 5.3.1; 6.7.1 .. 6.7.3 (the host shall send a valid and meaningful CBW)", "the host's command transport is a CBW of exactly 31 bytes with dCBWSignature 43425355h"),
        BotRecovery => ("BOT-6", "BOT 1.0 5.3.4, 5.3.3.1, 6.5", "after a Phase Error status, a CSW that is not valid, or a STALL of the CBW the host performs Reset Recovery before the next CBW: Bulk-Only Mass Storage Reset, then CLEAR_FEATURE(HALT) of the Bulk-In endpoint, then of the Bulk-Out endpoint"),
        BotClearStall => ("BOT-7", "BOT 1.0 6.7.1 .. 6.7.3 (on a STALL the host shall clear the pipe)", "after a STALL on a bulk endpoint the host clears the halt before it uses the endpoint again"),
        BotDataLength => ("BOT-8", "BOT 1.0 5.3.2 (the host shall attempt to transfer the exact number of bytes), 3.3", "the host transfers no more data in the data stage than dCBWDataTransferLength"),
        BotClassRequest => ("BOT-9", "BOT 1.0 3.1, 3.2, Tables 3.1, 3.2", "Bulk-Only Mass Storage Reset is bmRequestType 21h, bRequest FFh, wValue 0, wIndex the interface, wLength 0; Get Max LUN is A1h, FEh, wValue 0, wIndex the interface, wLength 1"),
        BotCswValid => ("BOT-10", "BOT 1.0 5.2, 6.3.1; MSC compliance 5.3.1, 5.3.2", "the CSW is exactly 13 bytes with dCSWSignature 53425355h"),
        BotCswTag => ("BOT-11", "BOT 1.0 5.2 (dCSWTag), 6.3.1; MSC compliance 5.3.3", "dCSWTag equals dCBWTag of the command"),
        BotCswStatus => ("BOT-12", "BOT 1.0 5.2, Table 5.3; MSC compliance 5.3.4", "bCSWStatus is 00h, 01h or 02h"),
        BotResidueRange => ("BOT-13", "BOT 1.0 5.2 (dCSWDataResidue shall not exceed dCBWDataTransferLength), 6.3.2; MSC compliance 5.3.5", "dCSWDataResidue is at most dCBWDataTransferLength when bCSWStatus is 00h or 01h"),
        BotResidueData => ("BOT-14", "BOT 1.0 5.2 (dCSWDataResidue: the difference between the amount of data expected and the actual amount of relevant data)", "the data stage moved at least dCBWDataTransferLength - dCSWDataResidue bytes"),
        BotPhaseError => ("BOT-15", "BOT 1.0 6.7.1 cases (2) (3), 6.7.2 cases (7) (8), 6.7.3 cases (10) (13); MSC compliance 5.6.2, 5.6.3, 5.6.7, 5.6.8, 5.6.10, 5.6.13", "when the host's direction or length disagrees with what the command moves (Hn < Di / Do, Hi < Di, Hi <> Do, Ho <> Di, Ho < Do) the device reports Phase Error (02h), not Passed"),
        BotCaseResidue => ("BOT-16", "BOT 1.0 6.7.1 case (1), 6.7.2 cases (4) (5) (6), 6.7.3 cases (9) (11) (12); MSC compliance 5.6.1, 5.6.4 .. 5.6.6, 5.6.9, 5.6.11, 5.6.12", "when host and device agree or the device intends less (Hn = Dn, Hi >= Di, Ho >= Do, Hi > Dn, Ho > Dn) the CSW status is 00h or 01h and dCSWDataResidue is dCBWDataTransferLength minus the data the command moves"),
        BotShortStall => ("BOT-17", "BOT 1.0 6.7.2 cases (4) (5) (7) (8) (\"the device shall STALL the Bulk-In pipe\"), 5.3.2", "when a Data-In transfer ends short of dCBWDataTransferLength the device STALLs the Bulk-In endpoint before the CSW"),
        BotOverrun => ("BOT-18", "BOT 1.0 6.7.2 (the device may send data up to a total of dCBWDataTransferLength)", "the device sends no more Data-In than dCBWDataTransferLength"),
        BotInvalidStall => ("BOT-19", "BOT 1.0 6.6.1; MSC compliance 5.2.1, 5.2.2, 5.4.1", "after a CBW that is not valid the device STALLs the Bulk-In pipe, and STALLs the Bulk-Out pipe or accepts and discards its data, until Reset Recovery"),
        BotClassStall => ("BOT-20", "MSC compliance 5.5.3, 5.5.5, 5.5.6, 5.5.7; BOT 1.0 3.2", "the Bulk-Only Mass Storage Reset is accepted; Get Max LUN returns one byte in 00h..0Fh (or STALLs); any other class request, and Get Max LUN or Reset with wrong parameters, STALL"),
        BotAccept => ("BOT-21", "BOT 1.0 6.2.1 (a CBW received after the device sent a CSW or after a reset is valid), 3.1; MSC compliance 5.8.1", "a valid CBW sent after a CSW or after Reset Recovery is accepted (not STALLed)"),
        ScsiInquiry => ("SCSI-1", "defined here (SPC standard INQUIRY layout: byte 4 additional length n gives n + 5 bytes, 36 for the model); MSC compliance Table 1 (Inquiry required)", "standard INQUIRY data has at least 36 bytes when the allocation length allows and byte 4 equals the length minus 5"),
        ScsiCapacity => ("SCSI-2", "defined here (SBC READ CAPACITY(10): last LBA and block length, big-endian); MSC compliance 5.8.2", "READ CAPACITY(10) returns 8 bytes with a block length that is a power of two of at least 512, and READ CAPACITY(16) agrees with it"),
        ScsiSense => ("SCSI-3", "defined here (SPC fixed-format sense data: response code 70h / 71h, additional length byte 7 = length - 8)", "REQUEST SENSE returns fixed-format sense data of at least 18 bytes, response code 70h or 71h, with byte 7 equal to the length minus 8"),
        ScsiSenseKey => ("SCSI-4", "defined here (SPC: a command that ended with CHECK CONDITION leaves sense data a REQUEST SENSE returns)", "REQUEST SENSE after a command that failed (bCSWStatus 01h) reports a sense key other than NO SENSE"),
        ScsiData => ("SCSI-5", "defined here (SBC: READ returns what the last WRITE of the block stored)", "READ returns, for every block the host wrote before, the data written"),
        ScsiCdbLength => ("SCSI-6", "BOT 1.0 6.2.2 (bCBWCBLength in accordance with the command set); MSC compliance 5.2.3; defined here: the SCSI group code of the operation code gives 6, 10, 12 or 16 bytes", "bCBWCBLength is the length of the command block of the operation code"),
        // ---- HID 1.11 -------------------------------------------------------------------------------------------------------------
        HidDesc => ("HID-1", "HID 1.11 6.2.1 (HID descriptor: bLength 6 + 3n, bNumDescriptors >= 1, the first class descriptor is the Report descriptor, wDescriptorLength)", "the HID descriptor is 6 + 3n bytes for n >= 1 class descriptors, the first one is the report descriptor (22h), and wDescriptorLength is the length of the report descriptor the device returns; an interface has exactly one HID descriptor"),
        HidIface => ("HID-2", "HID 1.11 4.1, 4.2, 4.3 (bInterfaceSubClass 1 = boot interface, bInterfaceProtocol 1 keyboard / 2 mouse), 4.4 (interrupt IN endpoint)", "a HID interface has subclass 0 or 1, protocol 0 without the boot subclass and 1 or 2 with it, and an interrupt IN endpoint with a non-zero bInterval"),
        HidReportItems => ("HID-3", "HID 1.11 6.2.2.2 (short item sizes 0, 1, 2, 4 bytes), 6.2.2.3 (long items: prefix FEh, bDataSize, bLongItemTag)", "every item of the report descriptor fits in the descriptor"),
        HidReportStructure => ("HID-4", "HID 1.11 6.2.2.6 (Collection / End Collection), 6.2.2.7 (Push / Pop)", "Collection and End Collection items balance, and every Pop has a Push"),
        HidReportGlobals => ("HID-5", "HID 1.11 6.2.2.5, 6.2.2.7 (Logical Minimum / Maximum, Report Size, Report Count, Report ID), 8.1 (Report IDs)", "an Input / Output / Feature item has a non-zero Report Size and Report Count and (unless constant) a Logical Minimum <= Logical Maximum; a Report ID is 1..255 and once one is used every report has one"),
        HidBootFormat => ("HID-6", "HID 1.11 Appendix B.1, B.2 (boot keyboard: 8-byte Input report, LED Output report; boot mouse: at least 3 bytes), 4.3", "the report descriptor of a boot interface describes the boot report: 8 Input bytes and a 5-bit Output report without Report ID for a keyboard, at least 24 Input bits for a mouse"),
        HidRequest => ("HID-7", "HID 1.11 7.2.1 (Get_Report: type 01h..03h), 7.2.3 / 7.2.4 (Get_Idle / Set_Idle, wLength 1 / 0), 7.2.5 / 7.2.6 (Get_Protocol / Set_Protocol: wValue 0 or 1)", "HID class requests have the request type, wValue and wLength of 7.2: report type 1..3, Report ID and length of the report descriptor, Set_Idle / Set_Protocol wLength 0, Get_Idle / Get_Protocol wLength 1, protocol 0 or 1"),
        HidResult => ("HID-8", "HID 1.11 7.2.1, 7.2.2 (Set_Report then Get_Report), 7.2.3 (Get_Idle returns the idle rate set), 7.2.5 (Get_Protocol returns the protocol set)", "Get_Idle and Get_Protocol return one byte equal to the value last set (the default protocol is 1, report protocol), and Get_Report of an Output or Feature report returns what Set_Report stored"),
        HidInReport => ("HID-9", "HID 1.11 8.1 (a report is Report Size x Report Count bits per item, preceded by the Report ID byte when IDs are used), Appendix B (boot reports)", "an interrupt IN report has the length of the Input report its Report ID names in the report descriptor, and in boot protocol 8 bytes (keyboard) or 3..8 bytes (mouse)"),
        HidInValue => ("HID-10", "HID 1.11 6.2.2.7 (Logical Minimum / Maximum), Appendix B.1 (byte 1 of the boot keyboard report is reserved)", "every data value of an Input report is within Logical Minimum..Maximum (unless the field has a null state) and constant fields are zero"),
        HidIdle => ("HID-11", "HID 1.11 7.2.4 (an indefinite idle rate inhibits an unchanged report; a repeat comes after the duration within +-(10% + 2 ms)), Appendix C", "with Set_Idle duration 0 an unchanged report is not sent again, and with a non-zero duration it is not repeated earlier than the duration minus (10% + 2 ms)"),
        HidStall => ("HID-12", "HID 1.11 7.2.5, 7.2.6 (Get_Protocol / Set_Protocol are supported by devices in the boot subclass), Appendix B", "Get_Protocol and Set_Protocol are accepted by a boot interface and STALLed by an interface that is not a boot interface"),
        // ---- ECM / NCM ------------------------------------------------------------------------------------------------------------
        EcmDesc => ("ECM-1", "ECM 1.2 Table 3 (Ethernet Networking Functional Descriptor: 13 bytes, iMACAddress non-zero, wMaxSegmentSize typically 1514)", "an ECM or NCM communications interface has exactly one Ethernet Networking Functional Descriptor of 13 bytes with a non-zero iMACAddress and a wMaxSegmentSize of at least 64 (defined here: the Ethernet minimum frame)"),
        EcmData => ("ECM-2", "ECM 1.2 3.3, 5.2 (the data interface: alternate setting 0 has no endpoints, a second alternate setting has the bulk IN and bulk OUT endpoints); NCM 1.1 6.3", "the data interface of an ECM / NCM function has alternate setting 0 without endpoints and another alternate setting with one bulk IN and one bulk OUT endpoint"),
        EcmFilter => ("ECM-3", "ECM 1.2 6.2.4, Table 8 (packet filter bitmap: bits 15..5 reserved), SET_ETHERNET_PACKET_FILTER 43h with wLength 0", "SET_ETHERNET_PACKET_FILTER has wLength 0 and wValue bits 15..5 zero"),
        NcmDesc => ("NCM-1", "NCM 1.1 6.2, 6.2.1, Table 6-2 (NCM Functional Descriptor: 6 bytes, bcdNCMVersion 01xxh), 6.3 (data interface protocol 01h), Table 6-1 (interrupt endpoint)", "an NCM communications interface has one 6-byte NCM Functional Descriptor with bcdNCMVersion 0100h or 0110h, an interrupt IN endpoint, and its data interface has bInterfaceProtocol 01h"),
        NcmParams => ("NCM-2", "NCM 1.1 7.2.1, Table 7-3 (wLength 1Ch, bit 0 of bmNtbFormatsSupported set, alignments a power of 2 and at least 4)", "GET_NTB_PARAMETERS returns the 28-byte NTB Parameter Structure with bmNtbFormatsSupported bit 0 set, NTB maximum sizes of at least 2048 (defined here), NDP alignments a power of two of at least 4 and the reserved field zero"),
        NtbHeader => ("NCM-3", "NCM 1.1 3.2.1, 3.2.2, Tables 3-1, 3-2 (signature, wHeaderLength 0Ch / 10h, wBlockLength, wNdpIndex a multiple of 4 and >= the header length)", "an NTB starts with an NTH16 (NCMH, header length 12) or NTH32 (ncmh, 16) of the negotiated format, its block length equals the transfer length (or is 0) and wNdpIndex is a multiple of 4 not below the header length"),
        NtbNdp => ("NCM-4", "NCM 1.1 3.3.1, 3.3.2, Tables 3-3, 3-4 (NDP signature, wLength multiple of 4 / 8 and at least 16 / 32, datagrams at or after the header, length >= 14, terminating zero entry), 3.7", "an NDP has a valid signature and length, every datagram lies inside the NTB past the header with at least 14 bytes, and the entries end with a zero entry"),
        NtbAlign => ("NCM-5", "NCM 1.1 3.3.4 (payload offset mod wNdpXxDivisor = wNdpXxPayloadRemainder), Table 7-3 (wNdpXxAlignment)", "the NDP is at a multiple of the NDP alignment and the payload of each datagram (after its 14-byte Ethernet header) is at the offset the divisor and remainder of the pipe require"),
        NtbSequence => ("NCM-6", "NCM 1.1 Tables 3-1, 3-2 (wSequence is zero in the first NTB after a function reset and increments for every NTB)", "wSequence of the first NTB after the data interface is selected is 0 and increments by one per NTB, per direction"),
        NcmRequest => ("NCM-7", "NCM 1.1 7.2.4, 7.2.5 (Get / SetNtbFormat: wValue 0 or 1), 7.2.6, 7.2.7 (NTB input size: 4 or 8 bytes), Table 7-2", "NCM class requests have the request type, wValue and wLength of 7.2: SET_NTB_FORMAT wValue 0 or 1 and wLength 0, GET_NTB_FORMAT wLength 2, SET_NTB_INPUT_SIZE with a 4 or 8 byte data stage, GET_NTB_INPUT_SIZE wLength of at least 4"),
        NcmNotify => ("NCM-8", "CDC 1.2 6.3.3 (a ConnectionSpeedChange notification immediately follows every NetworkConnection notification; 8 data bytes), NCM 1.1 7.3", "NetworkConnection is followed by ConnectionSpeedChange, whose data is two 32-bit bit rates (8 bytes)"),
        NtbSize => ("NCM-9", "NCM 1.1 3.4 (NTBs not larger than dwNtbInMaxSize / dwNtbOutMaxSize or the size set by SetNtbInputSize), 7.2.6", "an NTB is not larger than the maximum size in force for its direction, and GET_NTB_INPUT_SIZE returns the size last set"),
        // ---- UAC ------------------------------------------------------------------------------------------------------------------
        UacHeader => ("UAC-1", "UAC1 4.3.2 (header: bLength 8+n, bcdADC 0100h, wTotalLength), UAC2 4.7.2 Table 4-5 (9 bytes, bcdADC 0200h), UAC3 CTS 3.2 (AC header 10 bytes); bInterfaceProtocol 00h / 20h / 30h", "an AudioControl interface has one header descriptor of the length of its class version whose wTotalLength is the length of the AudioControl descriptors that follow, and a class version protocol code"),
        UacEntity => ("UAC-2", "UAC1 4.3.2.1 / 4.3.2.2 (Input Terminal 12, Output Terminal 9 bytes), UAC2 Tables 4-6, 4-9, 4-10 (Clock Source 8, Input Terminal 17, Output Terminal 12; reserved bits zero), UAC3 CTS 3.2.9, 3.2.10, 3.2.20 (Input Terminal 20, Output Terminal 19, Clock Source 12, unique IDs, D1 needs D0)", "terminal and clock descriptors have the length of their class version, entity IDs are unique, reserved bits are zero, and a terminal refers to a clock or entity that exists"),
        UacStream => ("UAC-3", "UAC1 4.5.1, UAC2 Tables 4-26, 4-27 (AS_GENERAL 7 / 16 bytes; alternate setting 0 has no endpoints), UAC3 CTS 3.2.24 (AS_GENERAL 23 bytes, bmControls bits 31..6 zero, bTerminalLink an input terminal for an OUT endpoint and an output terminal for an IN endpoint)", "an AudioStreaming interface has no endpoints in alternate setting 0, an AS_GENERAL descriptor of the length of its class version, and its bTerminalLink is an input terminal when the data endpoint is OUT and an output terminal when it is IN"),
        UacFormat => ("UAC-4", "UAC1 frmts10 2.2.5 Table 2-1 (Type I Format: bLength 8 + 3 x samplings, bSubframeSize, bBitResolution <= 8 x subframe), UAC2 Frmts20 2.3.1.6 (Type I: 6 bytes, bSubslotSize, bBitResolution)", "a Format Type I descriptor has the length of its class version, bFormatType 1, a non-zero subframe size and a bit resolution that fits in it"),
        UacEndpoint => ("UAC-5", "UAC2 Tables 4-33, 4-34, 4-35 (isochronous data endpoint with a class-specific endpoint descriptor; feedback endpoint: isochronous IN, no synchronization, usage 01), USB 2.0 5.12.4.2 (an asynchronous sink has an explicit feedback endpoint; 3 or 4 byte value)", "an AudioStreaming data endpoint has one class-specific endpoint descriptor, an asynchronous OUT endpoint has a feedback endpoint, and a feedback endpoint is isochronous IN with usage type feedback and wMaxPacketSize 3 or 4"),
        UacRequest => ("UAC-6", "UAC2 5.2.3.1, 5.2.3.2, Tables 5-4, 5-6, 5-7 (CUR 4 bytes, RANGE 2 + 12n bytes, clock validity 1 byte), UAC1 5.2.3.2.3.1 (sampling frequency control: 3 bytes)", "clock and sampling-frequency requests carry the parameter block of their length: 4 bytes (3 for UAC1) for the frequency, 2 + 12 x n bytes for GET_RANGE, one byte 0 or 1 for the clock validity"),
        UacRate => ("UAC-7", "UAC2 5.2.5.1.1 (Clock Source frequency control: SET_CUR then GET_CUR; RANGE subranges), UAC1 5.2.3.2.3.1", "GET_CUR of the sample rate returns the rate SET_CUR set, and a rate outside the GET_RANGE subranges is not accepted"),
        UacFeedback => ("UAC-8", "USB 2.0 5.12.4.2 (feedback in 10.14 format in 3 bytes at full speed, 16.16 format in 4 bytes at high speed); defined here: within 10% of the nominal samples per (micro)frame", "the feedback value has 3 bytes at full speed and 4 bytes at high speed and is within 10% of the nominal samples per (micro)frame of the sample rate in force"),
        UacData => ("UAC-9", "UAC2 2.3.2 / USB 2.0 5.6.3 (isochronous packets carry whole audio frames and at most wMaxPacketSize)", "an isochronous audio packet is a whole number of audio frames and at most wMaxPacketSize bytes"),
        // ---- UVC ------------------------------------------------------------------------------------------------------------------
        UvcHeader => ("UVC-1", "UVC 1.1 3.7.2 Table 3-3 (VC_HEADER: bLength 12+n, bcdUVC, wTotalLength, baInterfaceNr name VideoStreaming interfaces)", "a VideoControl interface has a VC_HEADER of 12 + n bytes with a known bcdUVC, a wTotalLength that covers the VideoControl descriptors, and baInterfaceNr entries that are VideoStreaming interfaces"),
        UvcTerminal => ("UVC-2", "UVC 1.1 3.7.2.1, 3.7.2.2 Tables 3-4, 3-5, 3-6 (Input Terminal 8 bytes, Camera Terminal 15 + n, Output Terminal 9 with an existing source)", "terminal descriptors have their lengths, entity IDs are unique and an Output Terminal's source exists"),
        UvcStreamHeader => ("UVC-3", "UVC 1.1 3.9.2.1 Table 3-13 (VS_INPUT_HEADER: 13 + p x n bytes, bNumFormats, wTotalLength, bEndpointAddress)", "a VideoStreaming interface has a VS_INPUT_HEADER of 13 + p x n bytes whose bNumFormats matches the format descriptors, whose wTotalLength covers the VideoStreaming descriptors and whose bEndpointAddress is an endpoint of the interface"),
        UvcFormat => ("UVC-4", "UVC 1.1 payload Uncompressed 1.1 Tables 3-1, 3-2 (format 27 bytes, frame 26 + 4n bytes with n >= 1, frame indexes from 1, dwMaxVideoFrameBufferSize >= width x height x bpp / 8)", "uncompressed format and frame descriptors have their lengths, at least one frame interval, consecutive frame indexes and a frame buffer size that fits the frame"),
        UvcEndpoint => ("UVC-5", "UVC 1.1 3.9.2.1, 2.4.3 / Transport 1.1 (isochronous: alternate setting 0 has no endpoint, later settings isochronous IN with growing wMaxPacketSize; bulk: one bulk IN endpoint)", "an isochronous VideoStreaming interface has no endpoint in alternate setting 0 and isochronous IN endpoints of growing size in the others; a bulk interface has only bulk IN endpoints"),
        UvcProbe => ("UVC-6", "UVC 1.1 4.3.1.1 Tables 4-47, 4-48 (Probe and Commit control: 26 / 34 / 48 bytes, bFormatIndex, bFrameIndex, dwFrameInterval, dwMaxVideoFrameSize, dwMaxPayloadTransferSize; GET_LEN)", "the probe control has the length GET_LEN reports for the class version, its format and frame indexes exist, the frame interval is one the frame descriptor lists, GET_CUR keeps the format and frame the host asked for, and the frame and payload sizes are those of the frame and of an alternate setting"),
        UvcCommit => ("UVC-7", "UVC 1.1 4.3.1.1 Table 4-49 (VS_COMMIT_CONTROL), 2.4.3 (streaming starts after the commit)", "the host commits the values the device returned for the probe, and selects a streaming alternate setting only after a commit"),
        UvcPayloadHeader => ("UVC-8", "UVC Payload Uncompressed 1.1 2.2 / Transport 1.1 2.4.3.3 (payload header: bHeaderLength, bmHeaderInfo FID EOF PTS SCR STI ERR EOH; PTS 4 bytes, SCR 6 bytes)", "a payload header is 2 bytes plus 4 for PTS and 6 for SCR as its flags say, within the payload, with EOH set"),
        UvcFrame => ("UVC-9", "UVC Transport 1.1 2.4.3.3 (FID toggles at each new frame and is constant within one; EOF ends the frame); Payload Uncompressed 1.1 (a frame is width x height x bpp / 8 bytes)", "FID toggles from one frame to the next and does not change inside a frame, and the frame that ends with EOF has the size the frame descriptor gives (width x height x bits per pixel / 8)"),
        UvcPayloadSize => ("UVC-10", "UVC 1.1 4.3.1.1 (dwMaxPayloadTransferSize), Transport 1.1 2.4.3", "a payload transfer is at most the committed dwMaxPayloadTransferSize bytes"),
        // ---- UASP -----------------------------------------------------------------------------------------------------------------
        UaspIface => ("UASP-1", "UASP CTS 0.9b 5.3.10 DS_10 (class 08h, subclass 06h, protocol 62h), 5.3.11 DS_11; UASP bootability 1.0 (the BOT interface is alternate setting 0, the UAS interface a later one); four endpoints", "a UAS interface has class 08h, subclass 06h, protocol 62h, four endpoints, and is not alternate setting 0 (the Bulk-Only interface comes first)"),
        UaspPipes => ("UASP-2", "UASP CTS 0.9b 5.3.1 .. 5.3.8 DS_01 .. DS_08 (exactly one Pipe Usage descriptor per B PIPE ID: 01h command, 02h status, 03h data-in, 04h data-out; command and data-out are bulk OUT, status and data-in bulk IN)", "a UAS interface has exactly one Pipe Usage descriptor (4 bytes) for each of the four pipe IDs, following a bulk endpoint of the right direction"),
        UaspStreams => ("UASP-3", "UASP CTS 0.9b 4.34 (SuperSpeed: the tag is the stream ID of data, status and response), 4.31 (the command pipe is not blocked)", "on SuperSpeed the status, data-in and data-out pipes have MaxStreams in their endpoint companion and the command pipe has none"),
        UaspIu => ("UASP-4", "UASP CTS 0.9b 4.36 .. 4.38 (an IU is contained in a single USB packet and shares it with no other IU); IU layouts defined here (T10 UAS, not in the specification set)", "an information unit has the length of its type (COMMAND 32 + n x 4 bytes, TASK MANAGEMENT 16, SENSE 16 + sense length, RESPONSE 8, READ / WRITE READY 4), a defined ID and a zero reserved byte"),
        UaspTag => ("UASP-5", "UASP CTS 0.9b 4.33 (tags 0 and FFF0h..FFFFh are not valid), 4.34 (SuperSpeed: tag of COMMAND = stream ID of data and status), 4.35 (high speed: SENSE, READ READY, WRITE READY and RESPONSE carry the tag of their command)", "a tag is 1..FFEFh, an IU answers an outstanding tag, and on SuperSpeed the stream ID of status and data transfers is that tag"),
        UaspOrder => ("UASP-6", "UASP CTS 0.9b 6.3.4, 6.3.5 (COMMAND IU, READ READY or WRITE READY IU on the status pipe, data, then SENSE IU)", "a data-in command is answered with READ READY before its data and a data-out command with WRITE READY before its data, no READY IU comes for a command without that data, and the SENSE IU follows the data"),
        UaspTm => ("UASP-7", "UASP CTS 0.9b 4.52 (a task management function that is not supported gets a RESPONSE IU with TASK MANAGEMENT FUNCTION NOT SUPPORTED), 6.3.6 (TASK MANAGEMENT IU answered by a RESPONSE IU with its tag)", "a TASK MANAGEMENT IU is answered with a RESPONSE IU (function complete, succeeded, not supported or invalid IU) and never with a SENSE IU, and a command is answered with SENSE (a RESPONSE only for an invalid IU or an overlapped tag)"),
        UaspSense => ("UASP-8", "UASP CTS 0.9b 6.3.2, 6.3.3 (SENSE IU on the status pipe), 4.32 (TASK SET FULL); defined here: the SAM status codes", "a SENSE IU carries a SCSI status of GOOD (00h), CHECK CONDITION (02h, with sense data), CONDITION MET, BUSY, RESERVATION CONFLICT, TASK SET FULL (28h) or ACA ACTIVE / ABORTED, not a reserved status"),
        UaspOverlap => ("UASP-9", "UASP CTS 0.9b 4.33 (tags are unique among outstanding commands: sparse tag assignments)", "the host does not reuse a tag while the command that holds it is outstanding"),
    }
}

/// Rules in which the host is at fault (a stimulus run that sends such behaviour on purpose, to test a device, can ask the checker to
/// leave them out: [`crate::mon::Checker::side`]).
pub const HOST_RULES: &[Rule] = &[
    Rule::HidRequest,
    Rule::EcmFilter,
    Rule::UacData,
    Rule::UvcCommit,
    Rule::UaspOverlap,
    Rule::NcmRequest,
    Rule::BotCbwFlags,
    Rule::BotCbLength,
    Rule::BotLun,
    Rule::BotQueue,
    Rule::BotCbwValid,
    Rule::BotRecovery,
    Rule::BotClearStall,
    Rule::BotDataLength,
    Rule::BotClassRequest,
    Rule::ScsiCdbLength,
];

/// The violations of one checker run.
#[derive(Clone, Debug, Default)]
pub struct Vs {
    pub list: Vec<Violation<Rule>>,
    /// Time stamped on the next violation.
    pub t: Ps,
}

impl Vs {
    pub fn viol(&mut self, rule: Rule, msg: String) {
        self.list.push(Violation { rule, t: self.t, msg });
    }
    pub fn rules(&self) -> Vec<Rule> {
        let mut v: Vec<Rule> = self.list.iter().map(|x| x.rule).collect();
        v.sort();
        v.dedup();
        v
    }
}
