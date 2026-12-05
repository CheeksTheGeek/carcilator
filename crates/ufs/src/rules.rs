// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The UFS rule catalogue. Sources: JESD220 UFS 4.0 ("UFS", JESD220F) with the revision it was added in named in `rev.rs`; JESD223G UFSHCI
//! 5.0 ("HCI"); clause and table numbers as printed in those texts (the 4.0 text numbers its reference clock tables 6.4 / 6.5 inconsistently,
//! the number of the body is cited). "(should)" marks a recommendation; `defined here` marks a number the specification leaves open.

use periph::rule_enum;

rule_enum! {
    /// A UFS rule. `U`: UPIU framing; `C`: COMMAND UPIU; `D`: RESPONSE and DATA IN; `W`: write path (READY TO TRANSFER, DATA OUT); `Q`: query
    /// function; `S`: SCSI commands and logical units; `P`: power modes; `M`: task management; `T`: reset, power and timing; `H`: host
    /// software use of the UFSHCI; `X`: host controller behaviour.
    pub enum Rule {
        // ---- U: UPIU framing ---------------------------------------------------------------------------------------------------
        TxnCodeDefined => ("UFS-U1", "UFS 10.5 Table 10.1; 10.7.10", "the Transaction Code of a UPIU is one of the defined codes and its direction bit matches the sender"),
        HdDdZero => ("UFS-U2", "UFS 10.6.2 b, c", "the HD and DD bits of the Transaction Type are 0 (end-to-end CRC is not supported)"),
        UpiuSize => ("UFS-U3", "UFS 10.6.1; 10.6.2 o, p", "a UPIU is a multiple of 4 bytes long: 32 + 32 x Total EHS Length + the Data Segment Length rounded up to 4"),
        EhsRules => ("UFS-U4", "UFS 10.6.2 o, r; Table 10.3 note 1", "Total EHS Length is 0 to 3 and nonzero only in COMMAND and RESPONSE UPIUs"),
        ReservedZero => ("UFS-U5", "UFS 10.6.2 h; Tables 10.13, 10.15, 10.21 - 10.33", "reserved fields of the UPIU header contain zero"),
        TaskTagUnique => ("UFS-U6", "UFS 10.6.2 j; Table 10.9", "the Task Tag of a new request differs from every outstanding request of the same initiator and logical unit"),
        RespMatchesReq => ("UFS-U7", "UFS 10.6.2 j; Table 10.9", "a UPIU from the device carries the Task Tag, LUN and IID of an outstanding request and is of a type that request allows"),
        UtpResponseValue => ("UFS-U8", "UFS 10.6.2 f; Table 10.8", "the Response field of a UPIU from the device is Target Success (00h), Target Failure (01h) or vendor specific (80h - FFh)"),
        RejectFormat => ("UFS-U9", "UFS 10.7.10.1 b - i; Table 10.59", "a REJECT UPIU has Flags 0, Response 01h, no data segment, Basic Header Status 01h and echoes the LUN, Task Tag and IID of the rejected UPIU"),
        RejectInvalid => ("UFS-U10", "UFS 10.7.10", "the device answers a UPIU with an invalid Transaction Type with a REJECT UPIU and answers a valid one with something else"),
        CmdSetType => ("UFS-U11", "UFS 10.6.2 l; 10.7.10; Table 10.11", "the Command Set Type of a COMMAND UPIU is 0h (SCSI) or vendor specific; the device answers an incorrect one with a RESPONSE UPIU with an empty data segment"),
        // ---- C: COMMAND UPIU ---------------------------------------------------------------------------------------------------
        RwFlags => ("UFS-C1", "UFS 10.7.1.1 b; Table 10.14", "Flags.R and Flags.W of a COMMAND UPIU are not both 1"),
        CmdDslZero => ("UFS-C2", "UFS 10.7.1.1 c", "the Data Segment Length of a COMMAND UPIU is 0"),
        EdtlBlocks => ("UFS-C3", "UFS 10.7.1.1 d", "for READ and WRITE (6, 10, 16) the Expected Data Transfer Length is bLogicalBlockSize x the TRANSFER LENGTH of the CDB"),
        DirectionFlag => ("UFS-C4", "UFS 10.7.1.1 b", "a command that transfers data to the host has Flags.R = 1, a command that transfers data from the host has Flags.W = 1"),
        TaskAttr => ("UFS-C5", "UFS Table 10.7; 10.7.1.1 b", "the task attribute of a COMMAND UPIU is not ACA (11b, not used)"),
        // ---- D: RESPONSE and DATA IN -------------------------------------------------------------------------------------------
        ResidualFlags => ("UFS-D1", "UFS 10.7.2.1 b, j; Table 10.18", "Flags.O and Flags.U are not both 1 and the Residual Transfer Count is 0 unless one of them is 1"),
        SenseFormat => ("UFS-D2", "UFS 10.7.2.1 g, i, l, m, n", "a CHECK CONDITION RESPONSE carries 18 bytes of fixed format sense data (Data Segment Length 20, Sense Data Length 18, response code 70h) and a GOOD one carries none"),
        StatusValue => ("UFS-D3", "UFS 10.7.2.1 g; Table 10.17", "the SCSI status of a RESPONSE UPIU is GOOD, CHECK CONDITION, BUSY, RESERVATION CONFLICT or TASK SET FULL"),
        DataInShape => ("UFS-D4", "UFS 10.7.4 f, g", "a DATA IN UPIU has Data Transfer Count equal to its Data Segment Length, an offset that follows the previous DATA IN of the command and offset + count within the Expected Data Transfer Length"),
        DataInBlocks => ("UFS-D5", "UFS 11.3.6.2", "the data segment of a DATA IN UPIU of a READ command holds a whole number of logical blocks"),
        DataInMax => ("UFS-D6", "UFS 14.3 Table 14.28 (bMaxDataInSize)", "a DATA IN UPIU carries at most bMaxDataInSize x 512 bytes"),
        ReadData => ("UFS-D7", "UFS 11.3.6", "a READ returns the data last written to the logical blocks"),
        DevInfoReserved => ("UFS-D8", "UFS 10.7.2.1 h", "bits 7:1 of the Device Information field of a RESPONSE UPIU are 0"),
        ResidualMatch => ("UFS-D9", "UFS 10.7.2.1 j; Table 10.18", "the bytes transferred plus the residual count equal the Expected Data Transfer Length (underflow) or the bytes the command needs (overflow)"),
        // ---- W: write path -------------------------------------------------------------------------------------------------------
        RttBeforeData => ("UFS-W1", "UFS 10.7.1.1 e; 10.7.13 rule 1", "the host sends DATA OUT UPIUs only in answer to a READY TO TRANSFER UPIU, one DATA OUT UPIU for each (never an unsolicited or a second one)"),
        DataOutShape => ("UFS-W2", "UFS 10.7.3 f, g; 10.7.13 rule 1", "a DATA OUT UPIU repeats the offset and count of its READY TO TRANSFER UPIU, has Data Transfer Count equal to its Data Segment Length and offset + count within the Expected Data Transfer Length"),
        RttShape => ("UFS-W3", "UFS 10.7.5.1 f, g", "a READY TO TRANSFER UPIU of a WRITE has an offset and a count that are multiples of the logical block size and a window inside the Expected Data Transfer Length"),
        RttMax => ("UFS-W4", "UFS 10.7.5.1 g; 14.3 Table 14.28 (bMaxDataOutSize)", "a READY TO TRANSFER UPIU requests at most bMaxDataOutSize x 512 bytes"),
        RttOutstanding => ("UFS-W5", "UFS 10.7.13 rule 2", "the device has at most bMaxNumOfRTT READY TO TRANSFER UPIUs outstanding"),
        RespAfterData => ("UFS-W6", "UFS 10.7.2", "the device sends the RESPONSE of a write only after every DATA OUT UPIU of its outstanding READY TO TRANSFER UPIUs has arrived"),
        DataOutMismatch => ("UFS-W7", "UFS 10.7.13 rule 1; Table 10.16 (Flags.D)", "a DATA OUT UPIU that does not match its READY TO TRANSFER UPIU is answered with CHECK CONDITION, ABORTED COMMAND and Flags.D = 1, and a matching one is not"),
        // ---- Q: query ------------------------------------------------------------------------------------------------------------
        QueryFunction => ("UFS-Q1", "UFS 10.7.8.2; Table 10.34", "the Query Function of a QUERY REQUEST UPIU is 01h (read) or 81h (write) or vendor specific"),
        QueryOpcode => ("UFS-Q2", "UFS 10.7.8.3; Table 10.36; 10.7.9.5 a", "the opcode of a QUERY REQUEST UPIU is defined and matches its Query Function; a mismatch is answered with Invalid OPCODE or General failure"),
        QueryEcho => ("UFS-Q3", "UFS 10.7.9.2, 10.7.9.5", "a QUERY RESPONSE UPIU echoes the Query Function, opcode, IDN, INDEX and SELECTOR of its request"),
        QueryRespCode => ("UFS-Q4", "UFS 10.7.9.3; Table 10.47", "the Query Response field is one of the defined codes"),
        QueryOne => ("UFS-Q5", "UFS 10.7.8", "the host sends no new QUERY REQUEST UPIU before the QUERY RESPONSE of the pending one"),
        QueryReadOnly => ("UFS-Q6", "UFS 14.2 Table 14.25; 14.3 Table 14.27; 10.7.9.3 Table 10.47", "writing a read only flag or attribute fails with Parameter not writeable (F7h)"),
        QueryWriteOnce => ("UFS-Q7", "UFS 14.2 Table 14.25; 14.3 Table 14.27; Table 10.47 note 1", "writing a write once flag or attribute a second time fails with Parameter already written (F8h)"),
        QueryIdn => ("UFS-Q8", "UFS 10.7.8.4 - 10.7.8.8; Table 10.47", "a query for an IDN that is not defined fails with Invalid IDN (FDh)"),
        QueryIndex => ("UFS-Q9", "UFS 10.7.8.4; 14.1.2; Table 10.47", "a query with an INDEX the parameter does not have fails with Invalid INDEX (FCh)"),
        QuerySelector => ("UFS-Q10", "UFS 10.7.8.4; Table 10.47", "a query with a nonzero SELECTOR fails with Invalid SELECTOR (FBh)"),
        QueryNotReadable => ("UFS-Q11", "UFS 14.2 Table 14.25; Table 14.26 (fPurgeEnable); Table 10.47", "reading a write only flag or attribute fails with Parameter not readable (F6h)"),
        FlagSemantics => ("UFS-Q12", "UFS 10.7.8.8 - 10.7.8.11; 14.2", "after Set Flag, Clear Flag or Toggle Flag a Read Flag returns 1, 0 or the inverse of the value before"),
        AttrReadback => ("UFS-Q13", "UFS 10.7.8.6, 10.7.8.7; 14.3", "a Read Attribute returns the value a successful Write Attribute wrote"),
        DescHeader => ("UFS-Q14", "UFS 14.1.4.1 Tables 14.2, 14.3", "a descriptor starts with bLength (its size) and bDescriptorIDN (its IDN) and a Read Descriptor returns min(LENGTH, bLength) bytes"),
        ValueRange => ("UFS-Q15", "UFS 10.7.13 rule 2; 10.7.9.3 Table 10.47 note 2; Table 14.28 (bActiveICCLevel 00h - 0Fh)", "writing an attribute above its largest value (bMaxNumOfRTT above bDeviceRTTCap, bActiveICCLevel above 0Fh) fails with Invalid VALUE (FAh)"),
        SpecVersion => ("UFS-Q16", "UFS 14.1.4.2 Table 14.4 (wSpecVersion); Table 14.17", "the Device Descriptor wSpecVersion and the Interconnect Descriptor versions are those of the revision the device implements"),
        QuerySuccess => ("UFS-Q18", "UFS 10.7.8, 10.7.9.3 Table 10.47", "a valid query (defined IDN, INDEX 0, SELECTOR 0, access allowed) succeeds"),
        InitFlagClears => ("UFS-Q17", "UFS Table 14.26 (fDeviceInit)", "the device clears fDeviceInit when device initialization has completed, within the initialization time (defined here)"),
        // ---- S: SCSI commands and logical units ------------------------------------------------------------------------------------
        InquiryData => ("UFS-S1", "UFS 11.3.2.3, 11.3.2.4 Table 11.4", "Standard INQUIRY data is min(36, allocation length) bytes: device type 00h or 1Eh (W-LUN), VERSION 06h, response data format 2, additional length 31, CMDQUE 1"),
        CapacityData => ("UFS-S2", "UFS 11.3.8.2 Table 11.14; 14.1.4.5 Table 14.14", "READ CAPACITY (10) returns the last LBA and a block length of at least 4096 that agree with the Unit Descriptor"),
        LbaRange => ("UFS-S3", "UFS 11.3.6.1, 11.3.6.3; 11.3.15", "a READ or WRITE beyond the capacity of the logical unit fails with CHECK CONDITION and ILLEGAL REQUEST, one inside it does not"),
        UnitAttention => ("UFS-S4", "UFS 10.8.9; Tables 10.66, 10.67", "after a reset the first command to a logical unit (except INQUIRY, REPORT LUNS, REQUEST SENSE) fails with CHECK CONDITION and UNIT ATTENTION and later ones do not"),
        UacExempt => ("UFS-S5", "UFS 10.8.9 Table 10.67; 11.3.2.5", "INQUIRY and REPORT LUNS succeed with a pending unit attention and do not clear it"),
        WlunCommands => ("UFS-S6", "UFS 10.8.5 Table 10.64", "a well known logical unit fails a command outside its list with CHECK CONDITION, ILLEGAL REQUEST"),
        ReportLuns => ("UFS-S7", "UFS 11.3.12; 10.8.6 Table 10.65", "REPORT LUNS lists every enabled logical unit (LUN format) and the well known logical units (W-LUN format C1h)"),
        GroupNumber => ("UFS-S8", "UFS 11.3.6.1", "a READ or WRITE (10) with a reserved GROUP NUMBER (10000b - 11111b) fails with CHECK CONDITION and ILLEGAL REQUEST"),
        SenseKey => ("UFS-S9", "UFS 10.7.2.1 l; Table 10.20; 11.3.6.3", "a command that fails for a range or CDB error returns the sense key of Table 10.20 that names it (ILLEGAL REQUEST), an unsupported opcode is ILLEGAL REQUEST"),
        // ---- P: power ----------------------------------------------------------------------------------------------------------------
        SsuPowerMode => ("UFS-P1", "UFS 7.4.1.10.11; Table 7.9; Table 7.10", "START STOP UNIT to the Device W-LUN with IMMED 0 completes GOOD only when bCurrentPowerMode holds the requested mode (Active 11h, UFS-Sleep 22h, UFS-PowerDown 33h)"),
        SsuInvalid => ("UFS-P2", "UFS 7.4.1.11 Table 7.5", "START STOP UNIT with a power condition the current mode does not accept fails with CHECK CONDITION, ILLEGAL REQUEST"),
        NoCmdInSleep => ("UFS-P3", "UFS 7.4.1.10.11 Table 7.4", "in UFS-Sleep and UFS-PowerDown the host sends only START STOP UNIT and REQUEST SENSE to the Device W-LUN and no command to other logical units"),
        PowerModeValue => ("UFS-P4", "UFS 7.4.3 Table 7.10", "bCurrentPowerMode reads one of 00h, 10h, 11h, 20h, 22h, 30h, 33h"),
        // ---- M: task management -------------------------------------------------------------------------------------------------------
        TmFunction => ("UFS-M1", "UFS 10.7.6.1 d; Table 10.28; 10.7.10", "the Task Management Function is one of 01h, 02h, 04h, 08h, 80h, 81h; the device answers any value with a TASK MANAGEMENT RESPONSE UPIU"),
        TmParams => ("UFS-M2", "UFS 10.7.6.1 e; Table 10.29", "Input Parameter 1 holds the LUN and equals the LUN field, Input Parameter 3 holds the IID and equals the IID field"),
        TmService => ("UFS-M3", "UFS 10.7.6.1 d; Table 10.28; Table 10.32", "QUERY TASK and QUERY TASK SET answer Function Succeeded when the task (task set) is present and Function Complete when not; a task management function on an unknown LUN answers Incorrect Logical Unit Number"),
        TmAbortWrite => ("UFS-M4", "UFS 10.7.7; 10.9.8.1", "after ABORT TASK completes the aborted write sends no more READY TO TRANSFER UPIUs and no RESPONSE UPIU"),
        // ---- T: reset, power and timing ---------------------------------------------------------------------------------------------
        RstDetect => ("UFS-T1", "UFS 7.1.2 Table 7.1 (tRSTW)", "the device detects a RST_n pulse of 1 us or more and resets"),
        RstFilter => ("UFS-T2", "UFS 7.1.2 Table 7.1 (tRSTF)", "the device does not detect a RST_n pulse of 100 ns or less"),
        RstWidth => ("UFS-T3", "UFS 7.1.2 Table 7.1 (tRSTW)", "the host holds RST_n low at least 1 us when it intends a hardware reset"),
        RstHigh => ("UFS-T4", "UFS 7.1.2 Table 7.1 (tRSTH)", "the host keeps RST_n high at least 1 us between two reset pulses"),
        VccRamp => ("UFS-T5", "UFS 6.3 Table 6.5 (tPRUH)", "the VCC supply reaches its minimum operating value within 35 ms of crossing 300 mV"),
        Vccq2Ramp => ("UFS-T6", "UFS 6.3 Table 6.5 (tPRUL)", "the VCCQ2 supply reaches its minimum operating value within 25 ms of crossing 300 mV"),
        VccqRamp => ("UFS-T7", "UFS 6.3 Table 6.5 (tPRUV)", "the VCCQ supply reaches its minimum operating value within 20 ms of crossing 300 mV"),
        ResetDefaults => ("UFS-T8", "UFS 7.1.6 Table 7.3; 14.2, 14.3", "after a reset flags and attributes read their default values (fBackgroundOpsEn 1, bMaxDataInSize / bMaxDataOutSize / bActiveICCLevel their defaults) except the write once and persistent ones"),
        NopResponse => ("UFS-T9", "UFS 10.7.11, 10.7.12; Table 10.9", "the device answers a NOP OUT UPIU with a NOP IN UPIU within the response time (defined here: 50 us) and the NOP IN has no data segment"),
        // ---- H: host software use of the UFSHCI ----------------------------------------------------------------------------------------
        HceFirst => ("HCI-H1", "HCI 7.1.1 steps 2, 3", "the host writes no register but HCE before it has read HCE = 1"),
        UicReady => ("HCI-H2", "HCI 5.3.4 (UCRDY); 5.6.1", "the host writes UICCMD only while HCS.UCRDY is 1"),
        RunStopReady => ("HCI-H3", "HCI 5.4.5 (UTRLRSR); 5.5.5 (UTMRLRSR); 5.3.4 (UTRLRDY, UTMRLRDY)", "the host sets UTRLRSR (UTMRLRSR) only while HCS.UTRLRDY (UTMRLRDY) is 1"),
        DoorbellRunning => ("HCI-H4", "HCI 5.4.3 (UTRLDBR); 5.5.3 (UTMRLDBR)", "the host rings a doorbell only while the corresponding run-stop register is 1"),
        ListBaseAlign => ("HCI-H5", "HCI 5.4.1 (UTRLBA); 5.5.1 (UTMRLBA)", "the transfer request list and the task management request list base addresses are 1 KB aligned"),
        UcdbaAlign => ("HCI-H6", "HCI 6.1.1 (UCDBA)", "the UTP Command Descriptor Base Address is 128 byte aligned"),
        UtrdCt => ("HCI-H7", "HCI 6.1.1 (CT); 7.2.1 step 2A", "the Command Type of a UTRD is 1h (UFS Storage)"),
        UtrdOcsInit => ("HCI-H8", "HCI 7.2.1 step 2D", "the host initialises the OCS of a UTRD to Fh before ringing its doorbell"),
        PrdtDirection => ("HCI-H9", "HCI 6.1.1 (DD, PRDTL)", "DD is 00b exactly when PRDTL is 0, and 11b is not used"),
        PrdtEntry => ("HCI-H10", "HCI 6.1.2 (DBA, DBC)", "a PRDT entry has a Dword aligned address and a Data Byte Count whose bits 1:0 are 11b (at most 256 KB)"),
        RespOffset => ("HCI-H11", "HCI 6.1.1 (RUO, RUL, PRDTO)", "the Response UPIU offset and the PRDT offset are even Dword offsets and the Response UPIU does not overlap the Command UPIU or the PRDT"),
        IaWrite => ("HCI-H12", "HCI 5.3.11 (IAPWEN, IACTH, IATOVAL); 7.1.1 note", "IACTH and IATOVAL are written only with IAPWEN = 1 and only while no transfer request is outstanding"),
        DoorbellSlot => ("HCI-H13", "HCI 7.2.1 steps 1, 13; 5.4.3", "the host rings the doorbell only for slots whose bit is 0 and writes 1 only to the bit of the new slot"),
        // ---- X: host controller behaviour ----------------------------------------------------------------------------------------------
        HceReady => ("HCI-X1", "HCI 5.3.5 (HCE); 7.1.1 step 2, 3", "HCE reads 1 within the enable time (defined here) after the host wrote 1 and reads 0 before"),
        OcsReport => ("HCI-X2", "HCI 6.1.1 (OCS); 7.2.3", "a successful request completes with OCS = 0h and a request with an invalid command type or PRDT with the OCS that names it"),
        CompletionBits => ("HCI-X3", "HCI 5.4.3, 5.4.6 (UTRLCNR)", "at completion the controller clears the UTRLDBR bit and sets the UTRLCNR bit of the slot"),
        IaTimer => ("HCI-X4", "HCI 5.3.11 (IATOVAL); 7.2.3", "the interrupt aggregation timer starts with the first regular response and IS.UTRCS is set when it reaches IATOVAL x 40 us"),
        IaCount => ("HCI-X5", "HCI 5.3.11 (IACTH); 7.2.3", "IS.UTRCS is set when the response counter reaches IACTH"),
        InterruptCmd => ("HCI-X6", "HCI 6.1.1 (I); 7.2.3", "a request with UTRD.I = 1 sets IS.UTRCS on completion"),
        DispatchOrder => ("HCI-X7", "HCI 5.4.3 (UTRLDBR)", "requests rung together are sent to the device in slot order"),
        ResponseStored => ("HCI-X8", "HCI 6.1.2; 7.2.2.3", "the Response UPIU written to the command descriptor equals the UPIU the device sent"),
        DataInPlaced => ("HCI-X9", "HCI 7.2.2.4 Table 4", "DATA IN payload is written to the memory the PRDT describes at the Data Buffer Offset"),
        DataOutBuilt => ("HCI-X10", "HCI 7.2.2.2 Table 2; 7.2.2.4 Table 5", "a DATA OUT UPIU repeats the Data Buffer Offset and Data Transfer Count of its READY TO TRANSFER UPIU and carries the data the PRDT describes"),
        UicComplete => ("HCI-X11", "HCI 5.3.1 (UCCS); 5.3.4 (UCRDY); 7.1.1 steps 7, 8", "a UIC command completion sets IS.UCCS and HCS.UCRDY and DME_LINKSTARTUP success sets HCS.DP"),
        NoCountQuery => ("HCI-X12", "HCI 5.3.11 notes; 6.1.1 (I) notes", "NOP IN and QUERY RESPONSE completions are not counted towards interrupt aggregation"),
        TmComplete => ("HCI-X13", "HCI 6.3.1; 7.3", "a task management request completes with OCS = 0h, the response UPIU stored in the descriptor and UTMRLDBR cleared"),
    }
}

/// The revision of the specification that introduced a rule (JESD220 / JESD223 Annex E / Annex A, see docs/ref/ufs/versions.md).
pub fn since(r: Rule) -> &'static str {
    match r {
        Rule::EhsRules | Rule::TaskTagUnique => "3.1 (EHS use for Advanced RPMB: 4.0)",
        Rule::VccRamp => "3.1 (VCC 3.3 V option dropped: 4.0)",
        Rule::SpecVersion => "3.1 (values differ per revision)",
        _ => "3.1",
    }
}
