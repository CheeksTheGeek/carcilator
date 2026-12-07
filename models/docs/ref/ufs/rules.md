<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# UFS rule catalogue

Generated from the rule enum by `crates/ufs/tests/catalogue.rs` (`UFS_WRITE_CATALOGUE=1`); the test fails if this file and the enum disagree.
`ID` is stable. `Source`: UFS = JESD220F (UFS 4.0) clause / table / figure, HCI = JESD223G (UFSHCI 5.0); `defined here` marks a number the specification leaves open; `(should)` marks a recommendation. `Since` is the first revision whose text states the rule (see `versions.md`). Every row has a negative test that must report exactly that ID.

Groups: U = UPIU framing; C = COMMAND UPIU; D = RESPONSE and DATA IN; W = write path; Q = query; S = SCSI commands and logical units; P = power modes; M = task management; T = reset, power and timing; H = host software use of the UFSHCI; X = host controller behaviour.

| ID | Name | Source | Since | Revision differences | Rule |
|----|------|--------|-------|----------------------|------|
| UFS-U1 | TxnCodeDefined | UFS 10.5 Table 10.1; 10.7.10 | UFS 3.1 | - | the Transaction Code of a UPIU is one of the defined codes and its direction bit matches the sender |
| UFS-U2 | HdDdZero | UFS 10.6.2 b, c | UFS 3.1 | - | the HD and DD bits of the Transaction Type are 0 (end-to-end CRC is not supported) |
| UFS-U3 | UpiuSize | UFS 10.6.1; 10.6.2 o, p | UFS 3.1 | - | a UPIU is a multiple of 4 bytes long: 32 + 32 x Total EHS Length + the Data Segment Length rounded up to 4 |
| UFS-U4 | EhsRules | UFS 10.6.2 o, r; Table 10.3 note 1 | UFS 3.1 | 3.1: Total EHS Length is 0 in every UPIU ("Extra Header Segments are not used in this standard"); 4.0: 0 - 3 in COMMAND and RESPONSE UPIUs (Annex E.1.3) | Total EHS Length is 0 to 3 and nonzero only in COMMAND and RESPONSE UPIUs |
| UFS-U5 | ReservedZero | UFS 10.6.2 h; Tables 10.13, 10.15, 10.21 - 10.33 | UFS 3.1 | 3.1: byte 7 of a COMMAND UPIU and byte 5 of a RESPONSE UPIU are reserved; 4.0: bits 7:4 are EXT_IID (Annex E.1.1) | reserved fields of the UPIU header contain zero |
| UFS-U6 | TaskTagUnique | UFS 10.6.2 j; Table 10.9 | UFS 3.1 | 4.0 extends the Initiator ID by EXT_IID (bEXTIIDEn); 3.1 has the 4 bit IID only | the Task Tag of a new request differs from every outstanding request of the same initiator and logical unit |
| UFS-U7 | RespMatchesReq | UFS 10.6.2 j; Table 10.9 | UFS 3.1 | - | a UPIU from the device carries the Task Tag, LUN and IID of an outstanding request and is of a type that request allows |
| UFS-U8 | UtpResponseValue | UFS 10.6.2 f; Table 10.8 | UFS 3.1 | - | the Response field of a UPIU from the device is Target Success (00h), Target Failure (01h) or vendor specific (80h - FFh) |
| UFS-U9 | RejectFormat | UFS 10.7.10.1 b - i; Table 10.59 | UFS 3.1 | - | a REJECT UPIU has Flags 0, Response 01h, no data segment, Basic Header Status 01h and echoes the LUN, Task Tag and IID of the rejected UPIU |
| UFS-U10 | RejectInvalid | UFS 10.7.10 | UFS 3.1 | - | the device answers a UPIU with an invalid Transaction Type with a REJECT UPIU and answers a valid one with something else |
| UFS-U11 | CmdSetType | UFS 10.6.2 l; 10.7.10; Table 10.11 | UFS 3.1 | - | the Command Set Type of a COMMAND UPIU is 0h (SCSI) or vendor specific; the device answers an incorrect one with a RESPONSE UPIU with an empty data segment |
| UFS-C1 | RwFlags | UFS 10.7.1.1 b; Table 10.14 | UFS 3.1 | - | Flags.R and Flags.W of a COMMAND UPIU are not both 1 |
| UFS-C2 | CmdDslZero | UFS 10.7.1.1 c | UFS 3.1 | - | the Data Segment Length of a COMMAND UPIU is 0 |
| UFS-C3 | EdtlBlocks | UFS 10.7.1.1 d | UFS 3.1 | - | for READ and WRITE (6, 10, 16) the Expected Data Transfer Length is bLogicalBlockSize x the TRANSFER LENGTH of the CDB |
| UFS-C4 | DirectionFlag | UFS 10.7.1.1 b | UFS 3.1 | - | a command that transfers data to the host has Flags.R = 1, a command that transfers data from the host has Flags.W = 1 |
| UFS-C5 | TaskAttr | UFS Table 10.7; 10.7.1.1 b | UFS 3.1 | - | the task attribute of a COMMAND UPIU is not ACA (11b, not used) |
| UFS-D1 | ResidualFlags | UFS 10.7.2.1 b, j; Table 10.18 | UFS 3.1 | - | Flags.O and Flags.U are not both 1 and the Residual Transfer Count is 0 unless one of them is 1 |
| UFS-D2 | SenseFormat | UFS 10.7.2.1 g, i, l, m, n | UFS 3.1 | - | a CHECK CONDITION RESPONSE carries 18 bytes of fixed format sense data (Data Segment Length 20, Sense Data Length 18, response code 70h) and a GOOD one carries none |
| UFS-D3 | StatusValue | UFS 10.7.2.1 g; Table 10.17 | UFS 3.1 | - | the SCSI status of a RESPONSE UPIU is GOOD, CHECK CONDITION, BUSY, RESERVATION CONFLICT or TASK SET FULL |
| UFS-D4 | DataInShape | UFS 10.7.4 f, g | UFS 3.1 | 4.0 adds the Hint fields (HintControl, HintIID, HintLUN, HintTaskTag, Hint Data Buffer Offset / Count) of out of order data transfer in bytes 12 - 27 of RTT and DATA IN; 3.1 reserves them (not modelled: HintControl is always 0) | a DATA IN UPIU has Data Transfer Count equal to its Data Segment Length, an offset that follows the previous DATA IN of the command and offset + count within the Expected Data Transfer Length |
| UFS-D5 | DataInBlocks | UFS 11.3.6.2 | UFS 3.1 | - | the data segment of a DATA IN UPIU of a READ command holds a whole number of logical blocks |
| UFS-D6 | DataInMax | UFS 14.3 Table 14.28 (bMaxDataInSize) | UFS 3.1 | - | a DATA IN UPIU carries at most bMaxDataInSize x 512 bytes |
| UFS-D7 | ReadData | UFS 11.3.6 | UFS 3.1 | - | a READ returns the data last written to the logical blocks |
| UFS-D8 | DevInfoReserved | UFS 10.7.2.1 h | UFS 3.1 | - | bits 7:1 of the Device Information field of a RESPONSE UPIU are 0 |
| UFS-D9 | ResidualMatch | UFS 10.7.2.1 j; Table 10.18 | UFS 3.1 | - | the bytes transferred plus the residual count equal the Expected Data Transfer Length (underflow) or the bytes the command needs (overflow) |
| UFS-W1 | RttBeforeData | UFS 10.7.1.1 e; 10.7.13 rule 1 | UFS 3.1 | - | the host sends DATA OUT UPIUs only in answer to a READY TO TRANSFER UPIU, one DATA OUT UPIU for each (never an unsolicited or a second one) |
| UFS-W2 | DataOutShape | UFS 10.7.3 f, g; 10.7.13 rule 1 | UFS 3.1 | UFSHCI 4.0 adds out of order data delivery (CAP.OODDS) and EXT_IID in DATA OUT (not modelled) | a DATA OUT UPIU repeats the offset and count of its READY TO TRANSFER UPIU, has Data Transfer Count equal to its Data Segment Length and offset + count within the Expected Data Transfer Length |
| UFS-W3 | RttShape | UFS 10.7.5.1 f, g | UFS 3.1 | 4.0 adds the Hint fields (HintControl, HintIID, HintLUN, HintTaskTag, Hint Data Buffer Offset / Count) of out of order data transfer in bytes 12 - 27 of RTT and DATA IN; 3.1 reserves them (not modelled: HintControl is always 0) | a READY TO TRANSFER UPIU of a WRITE has an offset and a count that are multiples of the logical block size and a window inside the Expected Data Transfer Length |
| UFS-W4 | RttMax | UFS 10.7.5.1 g; 14.3 Table 14.28 (bMaxDataOutSize) | UFS 3.1 | - | a READY TO TRANSFER UPIU requests at most bMaxDataOutSize x 512 bytes |
| UFS-W5 | RttOutstanding | UFS 10.7.13 rule 2 | UFS 3.1 | - | the device has at most bMaxNumOfRTT READY TO TRANSFER UPIUs outstanding |
| UFS-W6 | RespAfterData | UFS 10.7.2 | UFS 3.1 | - | the device sends the RESPONSE of a write only after every DATA OUT UPIU of its outstanding READY TO TRANSFER UPIUs has arrived |
| UFS-W7 | DataOutMismatch | UFS 10.7.13 rule 1; Table 10.16 (Flags.D) | UFS 3.1 | - | a DATA OUT UPIU that does not match its READY TO TRANSFER UPIU is answered with CHECK CONDITION, ABORTED COMMAND and Flags.D = 1, and a matching one is not |
| UFS-Q1 | QueryFunction | UFS 10.7.8.2; Table 10.34 | UFS 3.1 | - | the Query Function of a QUERY REQUEST UPIU is 01h (read) or 81h (write) or vendor specific |
| UFS-Q2 | QueryOpcode | UFS 10.7.8.3; Table 10.36; 10.7.9.5 a | UFS 3.1 | - | the opcode of a QUERY REQUEST UPIU is defined and matches its Query Function; a mismatch is answered with Invalid OPCODE or General failure |
| UFS-Q3 | QueryEcho | UFS 10.7.9.2, 10.7.9.5 | UFS 3.1 | - | a QUERY RESPONSE UPIU echoes the Query Function, opcode, IDN, INDEX and SELECTOR of its request |
| UFS-Q4 | QueryRespCode | UFS 10.7.9.3; Table 10.47 | UFS 3.1 | - | the Query Response field is one of the defined codes |
| UFS-Q5 | QueryOne | UFS 10.7.8 | UFS 3.1 | - | the host sends no new QUERY REQUEST UPIU before the QUERY RESPONSE of the pending one |
| UFS-Q6 | QueryReadOnly | UFS 14.2 Table 14.25; 14.3 Table 14.27; 10.7.9.3 Table 10.47 | UFS 3.1 | - | writing a read only flag or attribute fails with Parameter not writeable (F7h) |
| UFS-Q7 | QueryWriteOnce | UFS 14.2 Table 14.25; 14.3 Table 14.27; Table 10.47 note 1 | UFS 3.1 | - | writing a write once flag or attribute a second time fails with Parameter already written (F8h) |
| UFS-Q8 | QueryIdn | UFS 10.7.8.4 - 10.7.8.8; Table 10.47 | UFS 3.1 | bEXTIIDEn (attribute 2Ah) exists in 4.0 only: in 3.1 it is an undefined IDN (FDh) | a query for an IDN that is not defined fails with Invalid IDN (FDh) |
| UFS-Q9 | QueryIndex | UFS 10.7.8.4; 14.1.2; Table 10.47 | UFS 3.1 | - | a query with an INDEX the parameter does not have fails with Invalid INDEX (FCh) |
| UFS-Q10 | QuerySelector | UFS 10.7.8.4; Table 10.47 | UFS 3.1 | - | a query with a nonzero SELECTOR fails with Invalid SELECTOR (FBh) |
| UFS-Q11 | QueryNotReadable | UFS 14.2 Table 14.25; Table 14.26 (fPurgeEnable); Table 10.47 | UFS 3.1 | - | reading a write only flag or attribute fails with Parameter not readable (F6h) |
| UFS-Q12 | FlagSemantics | UFS 10.7.8.8 - 10.7.8.11; 14.2 | UFS 3.1 | - | after Set Flag, Clear Flag or Toggle Flag a Read Flag returns 1, 0 or the inverse of the value before |
| UFS-Q13 | AttrReadback | UFS 10.7.8.6, 10.7.8.7; 14.3 | UFS 3.1 | - | a Read Attribute returns the value a successful Write Attribute wrote |
| UFS-Q14 | DescHeader | UFS 14.1.4.1 Tables 14.2, 14.3 | UFS 3.1 | - | a descriptor starts with bLength (its size) and bDescriptorIDN (its IDN) and a Read Descriptor returns min(LENGTH, bLength) bytes |
| UFS-Q15 | ValueRange | UFS 10.7.13 rule 2; 10.7.9.3 Table 10.47 note 2; Table 14.28 (bActiveICCLevel 00h - 0Fh) | UFS 3.1 | - | writing an attribute above its largest value (bMaxNumOfRTT above bDeviceRTTCap, bActiveICCLevel above 0Fh) fails with Invalid VALUE (FAh) |
| UFS-Q16 | SpecVersion | UFS 14.1.4.2 Table 14.4 (wSpecVersion); Table 14.17 | UFS 3.1 | wSpecVersion 0310h (3.1) / 0400h (4.0); Interconnect Descriptor UniPro 0180h / 0200h and M-PHY 0410h / 0500h (Table 14.17) | the Device Descriptor wSpecVersion and the Interconnect Descriptor versions are those of the revision the device implements |
| UFS-Q18 | QuerySuccess | UFS 10.7.8, 10.7.9.3 Table 10.47 | UFS 3.1 | - | a valid query (defined IDN, INDEX 0, SELECTOR 0, access allowed) succeeds |
| UFS-Q17 | InitFlagClears | UFS Table 14.26 (fDeviceInit) | UFS 3.1 | - | the device clears fDeviceInit when device initialization has completed, within the initialization time (defined here) |
| UFS-S1 | InquiryData | UFS 11.3.2.3, 11.3.2.4 Table 11.4 | UFS 3.1 | - | Standard INQUIRY data is min(36, allocation length) bytes: device type 00h or 1Eh (W-LUN), VERSION 06h, response data format 2, additional length 31, CMDQUE 1 |
| UFS-S2 | CapacityData | UFS 11.3.8.2 Table 11.14; 14.1.4.5 Table 14.14 | UFS 3.1 | - | READ CAPACITY (10) returns the last LBA and a block length of at least 4096 that agree with the Unit Descriptor |
| UFS-S3 | LbaRange | UFS 11.3.6.1, 11.3.6.3; 11.3.15 | UFS 3.1 | - | a READ or WRITE beyond the capacity of the logical unit fails with CHECK CONDITION and ILLEGAL REQUEST, one inside it does not |
| UFS-S4 | UnitAttention | UFS 10.8.9; Tables 10.66, 10.67 | UFS 3.1 | - | after a reset the first command to a logical unit (except INQUIRY, REPORT LUNS, REQUEST SENSE) fails with CHECK CONDITION and UNIT ATTENTION and later ones do not |
| UFS-S5 | UacExempt | UFS 10.8.9 Table 10.67; 11.3.2.5 | UFS 3.1 | - | INQUIRY and REPORT LUNS succeed with a pending unit attention and do not clear it |
| UFS-S6 | WlunCommands | UFS 10.8.5 Table 10.64 | UFS 3.1 | - | a well known logical unit fails a command outside its list with CHECK CONDITION, ILLEGAL REQUEST |
| UFS-S7 | ReportLuns | UFS 11.3.12; 10.8.6 Table 10.65 | UFS 3.1 | - | REPORT LUNS lists every enabled logical unit (LUN format) and the well known logical units (W-LUN format C1h) |
| UFS-S8 | GroupNumber | UFS 11.3.6.1 | UFS 3.1 | - | a READ or WRITE (10) with a reserved GROUP NUMBER (10000b - 11111b) fails with CHECK CONDITION and ILLEGAL REQUEST |
| UFS-S9 | SenseKey | UFS 10.7.2.1 l; Table 10.20; 11.3.6.3 | UFS 3.1 | - | a command that fails for a range or CDB error returns the sense key of Table 10.20 that names it (ILLEGAL REQUEST), an unsupported opcode is ILLEGAL REQUEST |
| UFS-P1 | SsuPowerMode | UFS 7.4.1.10.11; Table 7.9; Table 7.10 | UFS 3.1 | - | START STOP UNIT to the Device W-LUN with IMMED 0 completes GOOD only when bCurrentPowerMode holds the requested mode (Active 11h, UFS-Sleep 22h, UFS-PowerDown 33h) |
| UFS-P2 | SsuInvalid | UFS 7.4.1.11 Table 7.5 | UFS 3.1 | - | START STOP UNIT with a power condition the current mode does not accept fails with CHECK CONDITION, ILLEGAL REQUEST |
| UFS-P3 | NoCmdInSleep | UFS 7.4.1.10.11 Table 7.4 | UFS 3.1 | - | in UFS-Sleep and UFS-PowerDown the host sends only START STOP UNIT and REQUEST SENSE to the Device W-LUN and no command to other logical units |
| UFS-P4 | PowerModeValue | UFS 7.4.3 Table 7.10 | UFS 3.1 | - | bCurrentPowerMode reads one of 00h, 10h, 11h, 20h, 22h, 30h, 33h |
| UFS-M1 | TmFunction | UFS 10.7.6.1 d; Table 10.28; 10.7.10 | UFS 3.1 | - | the Task Management Function is one of 01h, 02h, 04h, 08h, 80h, 81h; the device answers any value with a TASK MANAGEMENT RESPONSE UPIU |
| UFS-M2 | TmParams | UFS 10.7.6.1 e; Table 10.29 | UFS 3.1 | - | Input Parameter 1 holds the LUN and equals the LUN field, Input Parameter 3 holds the IID and equals the IID field |
| UFS-M3 | TmService | UFS 10.7.6.1 d; Table 10.28; Table 10.32 | UFS 3.1 | - | QUERY TASK and QUERY TASK SET answer Function Succeeded when the task (task set) is present and Function Complete when not; a task management function on an unknown LUN answers Incorrect Logical Unit Number; a function Table 10.28 does not define answers Function Not Supported (04h) or Function Failed (05h) |
| UFS-M4 | TmAbortWrite | UFS 10.7.7; 10.9.8.1 | UFS 3.1 | - | after ABORT TASK completes the aborted write sends no more READY TO TRANSFER UPIUs and no RESPONSE UPIU |
| UFS-R1 | RpmbMac | UFS 12.4.3.2; 12.4.4.2 | UFS 3.1 | - | the MAC of an RPMB response is HMAC SHA-256 with the authentication key over bytes 228 - 511 of every frame of the message |
| UFS-R2 | RpmbCounter | UFS 12.4.3.4 Table 12.7 (Write Counter); 12.4.3.7 | UFS 3.1 | - | the Write Counter of a response counts the successful authenticated data writes: it increments by one for each and by nothing else |
| UFS-R3 | RpmbEcho | UFS 12.4.3.4 Table 12.7 (Nonce); 12.4.3.6 Table 12.9 | UFS 3.1 | - | a response carries the response message type of its request and copies the nonce of the request |
| UFS-R4 | RpmbAuth | UFS 12.4.3.7 Table 12.11 (0002h) | UFS 3.1 | - | an authenticated write with a MAC that does not match fails with Authentication failure and changes nothing |
| UFS-R5 | RpmbReplay | UFS 12.4.3.7 Table 12.11 (0003h) | UFS 3.1 | - | an authenticated write whose Write Counter differs from the device counter fails with Counter failure and changes nothing |
| UFS-R6 | RpmbAddress | UFS 12.4.3.7 Table 12.11 (0004h) | UFS 3.1 | - | an RPMB request with an address (plus block count) beyond the region fails with Address failure |
| UFS-R7 | RpmbKeyOnce | UFS 12.4.3.7 Table 12.11 (0007h, 0001h); 12.4.3.5 | UFS 3.1 | - | the authentication key can be programmed once: before it every result is 'key not yet programmed', a second programming request fails |
| UFS-R8 | RpmbReadData | UFS 12.4.3.5 (authenticated data read) | UFS 3.1 | - | an authenticated data read returns the data last written to the addresses |
| UFS-R9 | RpmbSwpParam | UFS 12.4.7.3.5; 12.4.3.7 Table 12.11 (0009h) | UFS 3.1 | the Secure Write Protect Configuration Block exists in 3.1 (Normal RPMB, 256 byte block); 4.0 adds the Advanced RPMB form (4 KB block, Table 12.2) | a Secure Write Protect Configuration Block write with an invalid LUN, DATA LENGTH, LBA range, overlapping entries or too many areas fails with 0009h and changes nothing |
| UFS-R10 | RpmbSwpRead | UFS 12.4.7.3.6; Tables 12.1, 12.2, 12.3 | UFS 3.1 | the Secure Write Protect Configuration Block exists in 3.1 (Normal RPMB, 256 byte block); 4.0 adds the Advanced RPMB form (4 KB block, Table 12.2) | a Secure Write Protect Configuration Block read returns the configuration last written for that logical unit |
| UFS-R11 | RpmbSwpEnforce | UFS 12.4.3.1 e | UFS 3.1 | - | a write to a block of a Secure Write Protect area with WPF = 1 fails with CHECK CONDITION, DATA PROTECT and a write elsewhere does not |
| UFS-R12 | RpmbSwpReset | UFS 12.4.3.1 d; Table 12.4 | UFS 3.1 | - | after a power cycle or hardware reset a P-type entry has WPF 0, an NV-AWP entry WPF 1 and an NV-type entry keeps its WPF |
| UFS-R13 | RpmbPurgeStatus | UFS 12.4.3.1 (RPMB Purge Status Read Response); 12.4.7.3.8; Table 12.5 | UFS 4.0 | RPMB Purge (request types 0008h / 0009h, result 000Ch) is new in 4.0 (Annex E.1.1; absent from the 3.1 text) | after an accepted RPMB Purge Enable the status reads 01h while the purge is in progress, then 02h once, then 00h (the purge time is defined here) |
| UFS-R14 | RpmbPurgeBusy | UFS 12.4.3.7 Table 12.11 (000Ch); 12.2.2.4.1 | UFS 4.0 | RPMB Purge (request types 0008h / 0009h, result 000Ch) is new in 4.0 (Annex E.1.1; absent from the 3.1 text) | an authenticated data read or write while an RPMB Purge is in progress is rejected with 000Ch |
| UFS-R15 | RpmbMode | UFS 12.4.1 | UFS 4.0 | 4.0 adds Advanced RPMB mode, selected by bit 4 of bRPMBRegionEnable (12.4.1); 3.1 has Normal RPMB only | a request of the RPMB mode the device is not configured for is terminated with CHECK CONDITION, ILLEGAL REQUEST |
| UFS-R16 | RpmbAdvEhs | UFS 12.4.5.1 Figure 12.2; Table 12.21 | UFS 4.0 | - | the EHS of an Advanced RPMB COMMAND or RESPONSE UPIU is 64 bytes: bLength 02h, bEHSType 01h, 28 bytes of meta information, 32 bytes of MAC / key |
| UFS-T1 | RstDetect | UFS 7.1.2 Table 7.1 (tRSTW) | UFS 3.1 | - | the device detects a RST_n pulse of 1 us or more and resets |
| UFS-T2 | RstFilter | UFS 7.1.2 Table 7.1 (tRSTF) | UFS 3.1 | - | the device does not detect a RST_n pulse of 100 ns or less |
| UFS-T3 | RstWidth | UFS 7.1.2 Table 7.1 (tRSTW) | UFS 3.1 | - | the host holds RST_n low at least 1 us when it intends a hardware reset |
| UFS-T4 | RstHigh | UFS 7.1.2 Table 7.1 (tRSTH) | UFS 3.1 | - | the host keeps RST_n high at least 1 us between two reset pulses |
| UFS-T5 | VccRamp | UFS 6.3 Table 6.5 (tPRUH) | UFS 3.1 | the 3.1 supply table also lists a 3.3 V VCC (tPRUH 35 ms); 4.0 dropped the 3.3 V option (Annex E.1.3); the limit is the same | the VCC supply reaches its minimum operating value within 35 ms of crossing 300 mV |
| UFS-T6 | Vccq2Ramp | UFS 6.3 Table 6.5 (tPRUL) | UFS 3.1 | - | the VCCQ2 supply reaches its minimum operating value within 25 ms of crossing 300 mV |
| UFS-T7 | VccqRamp | UFS 6.3 Table 6.5 (tPRUV) | UFS 3.1 | - | the VCCQ supply reaches its minimum operating value within 20 ms of crossing 300 mV |
| UFS-T8 | ResetDefaults | UFS 7.1.6 Table 7.3; 14.2, 14.3 | UFS 3.1 | bRefClkFreq default 01h = 26 MHz (3.1) / 03h = 52 MHz (4.0) (Annex E.1.3) | after a reset flags and attributes read their default values (fBackgroundOpsEn 1, bMaxDataInSize / bMaxDataOutSize / bActiveICCLevel their defaults) except the write once and persistent ones |
| UFS-T9 | NopResponse | UFS 10.7.11, 10.7.12; Table 10.9 | UFS 3.1 | - | the device answers a NOP OUT UPIU with a NOP IN UPIU within the response time (defined here: 50 us) and the NOP IN has no data segment |
| HCI-H1 | HceFirst | HCI 7.1.1 steps 2, 3 | UFSHCI 2.1 | - | the host writes no register but HCE before it has read HCE = 1 |
| HCI-H2 | UicReady | HCI 5.3.4 (UCRDY); 5.6.1 | UFSHCI 2.1 | - | the host writes UICCMD only while HCS.UCRDY is 1 |
| HCI-H3 | RunStopReady | HCI 5.4.5 (UTRLRSR); 5.5.5 (UTMRLRSR); 5.3.4 (UTRLRDY, UTMRLRDY) | UFSHCI 2.1 | - | the host sets UTRLRSR (UTMRLRSR) only while HCS.UTRLRDY (UTMRLRDY) is 1 |
| HCI-H4 | DoorbellRunning | HCI 5.4.3 (UTRLDBR); 5.5.3 (UTMRLDBR) | UFSHCI 2.1 | - | the host rings a doorbell only while the corresponding run-stop register is 1 |
| HCI-H5 | ListBaseAlign | HCI 5.4.1 (UTRLBA); 5.5.1 (UTMRLBA) | UFSHCI 2.1 | - | the transfer request list and the task management request list base addresses are 1 KB aligned |
| HCI-H6 | UcdbaAlign | HCI 6.1.1 (UCDBA) | UFSHCI 2.1 | - | the UTP Command Descriptor Base Address is 128 byte aligned |
| HCI-H7 | UtrdCt | HCI 6.1.1 (CT); 7.2.1 step 2A | UFSHCI 2.1 | UFSHCI 4.0 (JESD223E) adds LDBC / CDS to DW2 of the UTRD and the 2DW PRDT format, used only when Config.2DWPRDTEN = 1 (not modelled: the 4DW format and DW2 bits 31:8 = 0) | the Command Type of a UTRD is 1h (UFS Storage) |
| HCI-H8 | UtrdOcsInit | HCI 7.2.1 step 2D | UFSHCI 2.1 | - | the host initialises the OCS of a UTRD to Fh before ringing its doorbell |
| HCI-H9 | PrdtDirection | HCI 6.1.1 (DD, PRDTL) | UFSHCI 2.1 | - | DD is 00b exactly when PRDTL is 0, and 11b is not used |
| HCI-H10 | PrdtEntry | HCI 6.1.2 (DBA, DBC) | UFSHCI 2.1 | UFSHCI 4.0 (JESD223E) adds LDBC / CDS to DW2 of the UTRD and the 2DW PRDT format, used only when Config.2DWPRDTEN = 1 (not modelled: the 4DW format and DW2 bits 31:8 = 0) | a PRDT entry has a Dword aligned address and a Data Byte Count whose bits 1:0 are 11b (at most 256 KB) |
| HCI-H11 | RespOffset | HCI 6.1.1 (RUO, RUL, PRDTO) | UFSHCI 2.1 | UFSHCI 4.0 (JESD223E) adds LDBC / CDS to DW2 of the UTRD and the 2DW PRDT format, used only when Config.2DWPRDTEN = 1 (not modelled: the 4DW format and DW2 bits 31:8 = 0) | the Response UPIU offset and the PRDT offset are even Dword offsets and the Response UPIU does not overlap the Command UPIU or the PRDT |
| HCI-H12 | IaWrite | HCI 5.3.11 (IAPWEN, IACTH, IATOVAL); 7.1.1 note | UFSHCI 2.1 | - | IACTH and IATOVAL are written only with IAPWEN = 1 and only while no transfer request is outstanding |
| HCI-H13 | DoorbellSlot | HCI 7.2.1 steps 1, 13; 5.4.3 | UFSHCI 2.1 | - | the host rings the doorbell only for slots whose bit is 0 and writes 1 only to the bit of the new slot |
| HCI-H15 | McqEnable | HCI 4.4.5 (Queues Configuration); 5.9.4.1 (SQEN, CQID, SIZE); 5.9.5.1 (CQEN, SIZE); 5.9.4.2 (SQLBA) | UFSHCI 4.0 | - | a queue is configured before it is enabled: bases 1 KB aligned, SIZE at least 15, the completion queue of a submission queue enabled first |
| HCI-H16 | McqTail | HCI 4.4.1; 5.9.6.2 (SQTP) | UFSHCI 4.0 | - | a submission queue tail pointer written is a multiple of an entry (32 bytes) inside the queue, the queue is enabled and the new entries fit in front of the head |
| HCI-H17 | McqMode | HCI 5.9.1 (QT); 5.4.3 (UTRLDBR); 5.3.1 (UTRLDBR in QT = 1) | UFSHCI 4.0 | - | Config.QT is written only with no request outstanding and the legacy doorbell UTRLDBR is not rung in multi-circular queue mode |
| HCI-H14 | Ah8Write | HCI 5.2.7 (AHIT) | UFSHCI 2.1 | - | AHIT is written with a defined timer scale (000b - 101b) and zero reserved bits |
| HCI-X1 | HceReady | HCI 5.3.5 (HCE); 7.1.1 step 2, 3 | UFSHCI 2.1 | - | HCE reads 1 within the enable time (defined here) after the host wrote 1 and reads 0 before |
| HCI-X2 | OcsReport | HCI 6.1.1 (OCS); 7.2.3 | UFSHCI 2.1 | - | a successful request completes with OCS = 0h and a request with an invalid command type or PRDT with the OCS that names it |
| HCI-X3 | CompletionBits | HCI 5.4.3, 5.4.6 (UTRLCNR) | UFSHCI 2.1 | - | at completion the controller clears the UTRLDBR bit and sets the UTRLCNR bit of the slot |
| HCI-X4 | IaTimer | HCI 5.3.11 (IATOVAL); 7.2.3 | UFSHCI 2.1 | - | the interrupt aggregation timer starts with the first regular response and IS.UTRCS is set when it reaches IATOVAL x 40 us |
| HCI-X5 | IaCount | HCI 5.3.11 (IACTH); 7.2.3 | UFSHCI 2.1 | - | IS.UTRCS is set when the response counter reaches IACTH |
| HCI-X6 | InterruptCmd | HCI 6.1.1 (I); 7.2.3 | UFSHCI 2.1 | - | a request with UTRD.I = 1 sets IS.UTRCS on completion |
| HCI-X7 | DispatchOrder | HCI 5.4.3 (UTRLDBR) | UFSHCI 2.1 | - | requests rung together are sent to the device in slot order |
| HCI-X8 | ResponseStored | HCI 6.1.2; 7.2.2.3 | UFSHCI 2.1 | - | the Response UPIU written to the command descriptor equals the UPIU the device sent |
| HCI-X9 | DataInPlaced | HCI 7.2.2.4 Table 4 | UFSHCI 2.1 | - | DATA IN payload is written to the memory the PRDT describes at the Data Buffer Offset |
| HCI-X10 | DataOutBuilt | HCI 7.2.2.2 Table 2; 7.2.2.4 Table 5 | UFSHCI 2.1 | UFSHCI 4.0 adds out of order data delivery (CAP.OODDS) and EXT_IID in DATA OUT (not modelled) | a DATA OUT UPIU repeats the Data Buffer Offset and Data Transfer Count of its READY TO TRANSFER UPIU and carries the data the PRDT describes |
| HCI-X11 | UicComplete | HCI 5.3.1 (UCCS); 5.3.4 (UCRDY); 7.1.1 steps 7, 8 | UFSHCI 2.1 | - | a UIC command completion sets IS.UCCS and HCS.UCRDY and DME_LINKSTARTUP success sets HCS.DP |
| HCI-X12 | NoCountQuery | HCI 5.3.11 notes; 6.1.1 (I) notes | UFSHCI 2.1 | - | NOP IN and QUERY RESPONSE completions are not counted towards interrupt aggregation |
| HCI-X14 | Ah8Enter | HCI 5.2.7 (AH8ITV, TS) | UFSHCI 2.1 | - | the controller puts the link into Hibernate on its own only when the idle conditions (no task management request, no UIC command, no transfer request) have held and no register was accessed for AH8ITV x the timer scale, and AH8ITV is not 0 |
| HCI-X15 | Ah8Late | HCI 5.2.7 (AH8ITV) | UFSHCI 2.1 | - | when the idle timer ran out the link is in Hibernate within 1 us (defined here) |
| HCI-X16 | Ah8Exit | HCI 5.2.7 (AH8ITV) | UFSHCI 2.1 | - | a request or UIC command while the link is in auto-hibernate brings the link out of Hibernate within 100 us (defined here) |
| HCI-X17 | McqCqEntry | HCI 6.2.2.1; 4.4.5 steps 6, 7 | UFSHCI 4.0 | - | the completion queue entry of a command holds the SQ entry's UCDBA with the SQID, RUO / RUL, PRDTO / PRDTL, the OCS and the IID, LUN and Task Tag of the command |
| HCI-X18 | McqPointers | HCI 4.4.1; 5.9.6.1; 5.9.6.9 | UFSHCI 4.0 | - | a fetch moves the submission queue head by one entry, a push moves the completion queue tail by one entry, both wrap at the end of their queue, and the commands sent are the head entries |
| HCI-X19 | McqArb | HCI 5.9.2 (AS); 5.2.2 (RRP, SP); 5.9.4.1 (SQPL); 4.4.5 | UFSHCI 4.0 | - | with strict priority the queue with the lowest SQPL (then the lowest ID) that has an entry is served first, with round robin the queues with entries are served in turn |
| HCI-X20 | McqMac | HCI 5.9.2 (MAC) | UFSHCI 4.0 | - | the controller has at most MaxActiveCommand + 1 commands outstanding at the device |
| HCI-X21 | McqIrq | HCI 5.9.6.10 (TEPS); 4.4.5 step 7 | UFSHCI 4.0 | - | pushing a completion queue entry sets CQISy.TEPS |
| HCI-X13 | TmComplete | HCI 6.3.1; 7.3 | UFSHCI 2.1 | - | a task management request completes with OCS = 0h, the response UPIU stored in the descriptor and UTMRLDBR cleared |
