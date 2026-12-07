<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# NVMe rule catalogue

Generated from the rule enum by `crates/nvme/tests/catalogue.rs` (`NVME_WRITE_CATALOGUE=1`); the test fails if this file and the enum disagree.
`ID` is stable. `Source` is the document revision and section or figure (Base = NVM Express Base Specification 2.4, NVM = NVM Command Set 1.3, Transport = NVMe over PCIe Transport 1.4; every Source names its revision). The citations written in round 1 (Base 2.1, NVM 1.1, Transport 1.3 numbering) are kept per rule in `docs/ref/nvme/versions.md`; `defined here` marks a number the specification leaves open; `(should)` marks a recommendation. Every row has a negative test that must report exactly that ID.

Groups: R = registers, enable, reset, shutdown (host); V = what the controller shows the driver; D = doorbells; Q = queues; P = data pointers (PRP, SGL); C = completion queue entries; A = Admin commands; N = NVM commands; I = interrupts.

| ID | Name | Source | Rule |
|----|------|--------|------|
| NVME-R1 | EnBeforeAdminQueue | Base 2.4 3.5.1 steps 2, 5; Figure 44 - 46 | CC.EN is set only after AQA, ASQ and ACQ have been programmed |
| NVME-R2 | AdminQueueWhileEnabled | Base 2.4 Figures 44, 45, 46 (AQA, ASQ, ACQ), Figure 41 (EN) | AQA, ASQ and ACQ are written only while CC.EN is cleared |
| NVME-R3 | AdminQueueSize | Base 2.4 Figure 44 (ACQS, ASQS) | the Admin queue sizes in AQA are at least two entries (a 0's based value of at least 1) when the controller is enabled |
| NVME-R4 | AdminQueueAlign | Base 2.4 Figures 45, 46 | the ASQ and ACQ base addresses are aligned to the memory page size CC.MPS selects |
| NVME-R5 | MpsRange | Base 2.4 Figure 36 (MPSMIN, MPSMAX), Figure 41 (MPS) | CC.MPS selects a page size between CAP.MPSMIN and CAP.MPSMAX |
| NVME-R6 | CcWhileEnabled | Base 2.4 Figure 41 (MPS, CSS, AMS) | CC.MPS, CC.CSS and CC.AMS are modified only while CC.EN is cleared |
| NVME-R7 | QueueEntrySize | Base 2.4 3.3.1.1 step 2; Figure 41 (IOSQES, IOCQES); 5.3.1, 5.3.2 (Invalid Queue Size) | CC.IOSQES and CC.IOCQES hold the entry sizes of the Identify Controller SQES / CQES (6 and 4) before an I/O queue is created |
| NVME-R8 | EnableToggle | Base 2.4 Figure 41 (EN) | CC.EN is set only while CSTS.RDY is 0 and cleared only while CSTS.RDY is 1 |
| NVME-R9 | SubmitBeforeReady | Base 2.4 Figure 42 (RDY) | no command is submitted (no submission queue doorbell is written) while CSTS.RDY is 0 after enabling (should) |
| NVME-R10 | DoorbellStride | Transport 1.4 3.1.2.1, 3.1.2.2 (offsets 1000h + n * (4 << CAP.DSTRD)) | doorbell registers are written at 1000h plus a multiple of the stride 4 << CAP.DSTRD |
| NVME-R11 | ShutdownQueues | Base 2.4 3.6.1 step 1b, 1c | a normal shutdown (CC.SHN = 01b) is preceded by deleting all I/O Submission and Completion Queues (should) |
| NVME-R12 | SubmitAfterShutdown | Base 2.4 3.6.1 step 1a | no new command is submitted after CC.SHN has been written (should) |
| NVME-R13 | DoorbellRead | Transport 1.4 3.1.2.1, 3.1.2.2 | the host does not read doorbell registers (should) |
| NVME-V1 | RdyWithinTo | Base 2.4 Figure 36 (TO), 3.5.4 | CSTS.RDY becomes 1 within CAP.TO (500 ms units; one unit is 2048 clocks, defined here) after CC.EN is set |
| NVME-V2 | RdyClearWithinTo | Base 2.4 Figure 36 (TO), Figure 42 (RDY) | CSTS.RDY becomes 0 within CAP.TO after CC.EN is cleared |
| NVME-V3 | ShutdownWithinTo | Base 2.4 3.6.1; Figure 42 (SHST) | CSTS.SHST reaches 10b (shutdown complete) within CAP.TO after CC.SHN is written (window defined here) |
| NVME-V4 | AdminQueuePersist | Base 2.4 3.7.2; Figures 44, 45, 46 (not reset by Controller Reset) | AQA, ASQ and ACQ read back the value written, also after a Controller Reset |
| NVME-V5 | CapSanity | Base 2.4 Figure 36 (MQES, MPSMIN, MPSMAX) | CAP.MQES is at least 1 (two entries), CAP.MPSMIN is not greater than CAP.MPSMAX and the reserved bits of CAP (63:62, 23:19) read 0 |
| NVME-V6 | VersionDefined | Base 2.4 Figures 37, 38 (VS) | VS holds a version the specification defines (1.0 to 2.4) |
| NVME-R14 | PmrAccessReady | Base 2.4 Figure 59 (PMRCTL.EN), Figure 60 (PMRSTS.NRDY) | the Persistent Memory Region is read or written only while PMRCTL.EN is 1 and PMRSTS.NRDY is 0 |
| NVME-D1 | SqTailRange | Transport 1.4 Figure 5; Base 2.4 3.3.1.2 | a Submission Queue Tail doorbell value is smaller than the queue size |
| NVME-D2 | SqFull | Base 2.4 3.3.1.5 (Full Queue); 3.3.1.2 | no entry is added to a full Submission Queue (the tail never reaches the head the controller reported) |
| NVME-D3 | CqHeadRange | Transport 1.4 Figure 6; Base 2.4 3.3.1.2 | a Completion Queue Head doorbell value is smaller than the queue size |
| NVME-D4 | CqHeadPast | Base 2.4 3.3.1.2, 3.3.1.4 (Empty Queue) | the Completion Queue Head doorbell never passes the entries the host has seen posted (removing an entry from an empty queue) |
| NVME-D5 | DoorbellNoQueue | Transport 1.4 3.1.2.1, 3.1.2.2 | a doorbell is written only for a queue that exists |
| NVME-Q1 | CidUnique | Base 2.4 Figure 92 (CID) | the Command Identifier is unique among the commands outstanding in a Submission Queue |
| NVME-Q2 | PsdtReserved | Base 2.4 Figure 92 (PSDT) | the PSDT field is not the reserved value 11b |
| NVME-Q3 | SqBeforeCq | Base 2.4 3.3.1.1 steps 5, 6; 3.3.1.2; Figure 577 (CQID); Figure 579 (Completion Queue Invalid) | an I/O Submission Queue is created only for an I/O Completion Queue that exists |
| NVME-Q4 | CqDeleteOrder | Base 2.4 3.3.1.2; 5.3.3 (Invalid Queue Deletion) | an I/O Completion Queue is deleted only after all Submission Queues using it are deleted |
| NVME-Q5 | QueueSize | Base 2.4 Figures 572, 576 (QSIZE); Figure 36 (MQES) | the size of an I/O queue is at least 2 entries and at most CAP.MQES + 1 (QSIZE is 0's based) |
| NVME-Q6 | QueueId | Base 2.4 Figures 572, 576 (QID); 5.2.30.1.5 | an I/O queue identifier is not 0, not above the number of queues the Number of Queues feature allocated and not in use |
| NVME-Q7 | QueueAlign | Base 2.4 Figures 571, 575 (PRP1) | the base address of a queue (or its PRP List pointer) is memory page aligned with an offset of 0 |
| NVME-Q8 | NumQueuesOnce | Base 2.4 5.2.30.1.5 | the Number of Queues feature is set only before any I/O queue is created |
| NVME-Q9 | QueueContiguous | Base 2.4 Figures 573, 577 (PC); Figure 36 (CQR) | Physically Contiguous is 1 when CAP.CQR is 1 |
| NVME-Q10 | InterruptVector | Base 2.4 Figure 573 (IV); Transport 1.4 Figure 7 (IV), 3.5 | the Interrupt Vector of a Completion Queue is one of the vectors the host allocated |
| NVME-Q11 | QueueListEntry | Base 2.4 Figures 573, 577 (PC); 4.3.1 (PRP List entries) | every entry of the PRP List of a non-contiguous queue (CAP.CQR = 0, PC = 0) is memory page aligned |
| NVME-Q12 | QueueListLength | Base 2.4 Figures 573, 577 (PC); 4.3.1 (PRP List) | the PRP List of a non-contiguous queue names one memory page per page of the queue (queue size times entry size, rounded up); an entry of 0 is an empty entry (defined here) |
| NVME-Q13 | CmbQueueSupport | Base 2.4 Figure 48 (CMBSZ.SQS, CQS); 8.2.1 | an I/O Submission (Completion) Queue is placed in the Controller Memory Buffer only if CMBSZ.SQS (CQS) is set |
| NVME-P1 | Prp1Dword | Base 2.4 4.3.1 (Figure 111) | the offset of PRP1 is dword aligned (bits 1:0 are 0) |
| NVME-P2 | Prp2Offset | Base 2.4 4.3.1 | a second PRP entry that points at a data page has an offset of 0 and is memory page aligned |
| NVME-P3 | PrpListAlign | Base 2.4 4.3.1 | a PRP List pointer is qword aligned |
| NVME-P4 | PrpListEntry | Base 2.4 4.3.1 | every PRP entry inside a PRP List (including the pointer to the next list) has an offset of 0 |
| NVME-P5 | TransferSize | Base 2.4 Figure 338 (MDTS) | a command transfers at most the Maximum Data Transfer Size (a command that exceeds it is aborted with Invalid Field in Command) |
| NVME-P6 | SglSegmentLast | Base 2.4 4.3.2 (SGL segment) | an SGL Segment or Last Segment descriptor is the last descriptor of its segment |
| NVME-P7 | SglLastSegment | Base 2.4 4.3.2 (Figure 122) | the segment an SGL Last Segment descriptor points at holds no SGL Segment or Last Segment descriptor |
| NVME-P8 | SglSegmentLength | Base 2.4 4.3.2 (Figures 121, 122) | the length of an SGL Segment or Last Segment descriptor is nonzero and a multiple of 16 |
| NVME-P9 | SglType | Base 2.4 4.3.2 (Figures 116, 117, 118; Figure 338 SGLS) | every SGL descriptor is of a type and subtype the controller supports (Data Block, Bit Bucket, Segment, Last Segment with subtype 0) |
| NVME-P10 | SglCoversTransfer | Base 2.4 4.3.2 | the Data Block and Bit Bucket lengths of an SGL together cover the amount of data to transfer |
| NVME-P11 | SglDwordAligned | Base 2.4 4.3.2 (Figure 119); Figure 338 (SGLS 10b) | Data Block descriptors have dword aligned address and length when the controller requires dword alignment |
| NVME-P12 | PrpPresent | Base 2.4 4.3.1 | PRP2 holds a data page or a list pointer whenever the transfer extends beyond the page of PRP1 |
| NVME-P13 | CmbListLocation | Base 2.4 8.2.1 (CMBLOC.CDPCILS); Figure 47 | a command of a Submission Queue in host memory has no PRP List in the Controller Memory Buffer (the controller aborts it with Invalid Use of Controller Memory Buffer, 12h) |
| NVME-C1 | CqePhase | Base 2.4 4.2.4 (Phase Tag); Figure 99 (P) | the Phase Tag of an entry written over a previous entry of a Completion Queue slot is inverted |
| NVME-C2 | CqeSqId | Base 2.4 Figure 98 (SQID) | the SQ Identifier of a completion names the Submission Queue the command was submitted to |
| NVME-C3 | CqeCid | Base 2.4 Figure 99 (CID) | the Command Identifier of a completion names an outstanding command of that Submission Queue |
| NVME-C4 | CqeSqHead | Base 2.4 Figure 98 (SQHD); 3.3.1.2 | SQ Head Pointer is smaller than the queue size and never passes the tail the host submitted |
| NVME-C5 | StatusDefined | Base 2.4 Figures 102, 103, 104; NVM 1.3 Figures 18, 19, 20 | the status of a completion is a status code the specification defines for its status code type |
| NVME-C6 | CqeReserved | Base 2.4 Figure 97 (DW1; Command Specific, not defined by the commands the model implements) | Dword 1 of a completion queue entry is 0 |
| NVME-A1 | NumQueuesMax | Base 2.4 Figure 472 (NCQR, NSQR) | the Number of Queues Requested is not 65535 (the value 65534 is the maximum) |
| NVME-A2 | LogPageOffset | Base 2.4 Figure 206 (LPOL) | the Get Log Page offset is dword aligned |
| NVME-A3 | AerLimit | Base 2.4 Figure 338 (AERL); 5.2.2 | no more Asynchronous Event Request commands are outstanding than AERL + 1 |
| NVME-A4 | FormatLbaf | Base 2.4 Figure 195 (LBAFL, LBAFU); Figure 196 (Invalid Format) | the Format NVM LBA Format index is one the namespace supports (at most NLBAF) |
| NVME-A5 | IdentifyNsid | Base 2.4 5.2.14 (Identify); Figure 93 (NSID) | Identify Namespace names namespace 1..NN or FFFFFFFFh |
| NVME-A6 | FeatureSave | Base 2.4 Figure 554 (Feature Identifier Not Saveable); Figure 464 (SV) | Set Features sets SV only for a feature the controller can save |
| NVME-A7 | FeatureId | Base 2.4 Figures 200, 466 (Feature Identifiers) | Get / Set Features names a defined and supported Feature Identifier |
| NVME-A8 | LogPageId | Base 2.4 Figure 209 (Log Page Identifiers); Figure 331 (Invalid Log Page) | Get Log Page names a supported Log Page Identifier |
| NVME-N1 | LbaRange | NVM 1.3 3.3.4 (Read), 3.3.6 (Write), 3.3.1 (Compare), 3.3.8 (Write Zeroes); Figure 18 (LBA Out of Range) | SLBA + number of logical blocks does not exceed the namespace size NSZE |
| NVME-N2 | NamespaceId | NVM 1.3 Figure 22 (NSID note 2); Base 2.4 Figure 103 (Invalid Namespace or Format) | an I/O command names an active namespace (FFFFFFFFh only for Flush) |
| NVME-N3 | DsmRange | NVM 1.3 3.3.3 (Dataset Management, Context Attributes) | every Dataset Management range lies inside the namespace |
| NVME-N4 | UnsupportedOpcode | NVM 1.3 Figure 22; Base 2.4 Figure 338 (ONCS) | an I/O command opcode is one the controller supports (Compare, Write Zeroes and Dataset Management as ONCS reports) |
| NVME-I1 | IrqUnusedVector | Transport 1.4 3.5.1 (Pin Based, Single MSI, and Multiple MSI Behavior; IS register) | an interrupt is signalled only on a vector a Completion Queue with interrupts enabled uses |
| NVME-I2 | IrqMasked | Base 2.4 Figure 39 (INTMS); Transport 1.4 3.5.1 | no interrupt is signalled on a vector masked by INTMS (pin / MSI) |
| NVME-I3 | IrqDisabledQueue | Base 2.4 Figure 573 (IEN); Transport 1.4 3.5.1 | no interrupt is signalled on a vector used only by Completion Queues created with interrupts disabled |
| NVME-I4 | IrqAggTime | Base 2.4 5.2.30.2.1 (TIME); Transport 1.4 3.5 | an interrupt follows a posted completion within the Aggregation Time (100 us units; 16 clocks each, defined here) plus a settle margin (defined here) |
| NVME-I5 | IntmsInMsix | Base 2.4 Figures 39, 40 (INTMS, INTMC) | the host does not access INTMS / INTMC when MSI-X is used |
| NVME-I6 | MsixMasked | Transport 1.4 3.5 (MSI-X Based Behavior) | no MSI-X message is sent for a vector whose MSI-X Table Vector Control mask bit is 1 |
| NVME-I7 | MsixPending | Transport 1.4 3.5 (MSI-X Based Behavior) | the PBA bit of a vector whose message is held back by a mask bit reads 1 |
| NVME-I8 | MsixUnmask | Transport 1.4 3.5 (MSI-X Based Behavior); window defined here | a held MSI-X message is sent when its vector is unmasked, within 2048 clocks (defined here) |
| NVME-I9 | MsixProgrammed | Transport 1.4 3.5 (unique message data per vector); the ordering is defined here | the MSI-X Table entry (address and data) of a vector is programmed before a Completion Queue that uses the vector is created |
| NVME-V16 | PmrReadback | Base 2.4 Figure 58 (PMRWBM), 8.2.5; Figures 59, 60 | a read of a Persistent Memory Region location returns the data last written, also after a write barrier and a Controller Reset, a PMR disable and enable, or a power cycle |
| NVME-V17 | PmrReady | Base 2.4 Figure 58 (PMRTO, PMRTU), Figure 60 (NRDY) | PMRSTS.NRDY clears within PMRCAP.PMRTO units of PMRCAP.PMRTU after PMRCTL.EN is set (500 ms units are 2048 clocks each, defined here; a minute is 120 such units, defined here; the slack is 64 clocks, defined here) |
| NVME-V18 | CmbRegisters | Base 2.4 Figure 52 (CMBMSC.CRE), 3.1.4.11, 3.1.4.12 | CMBLOC and CMBSZ read 0 while CMBMSC.CRE is 0 |
| NVME-V19 | CmbReadback | Base 2.4 8.2.1 | a read of the Controller Memory Buffer through its BAR returns the data the host last wrote there (the first 4 KiB scratch area, defined here) |
| NVME-V20 | CmbBaseInvalid | Base 2.4 Figure 53 (CMBSTS.CBAI) | CMBSTS.CBAI reads 1 when CMBMSC.CRE and CMSE are set and the controller base address is invalid, and 0 otherwise |
| NVME-V21 | CntrlType | Base 2.4 Figure 338 (CNTRLTYPE, byte 111) | Identify Controller reports a controller type (1h: I/O controller); 0h is reserved for implementations of revision 1.4 and later |
| NVME-V22 | IdentifyIndependent | Base 2.4 Figure 336 (CNS 08h), Figure 346 (NSFEAT, NMIC, FPI, reserved bits) | Identify CNS 08h returns the I/O Command Set Independent Identify Namespace data structure with its reserved fields cleared |
| NVME-V23 | SupportedLists | Base 2.4 Figures 210, 211 (LSUPP), 216, 217 (CSUPP), 270, 271 (FSUPP); Figures 28, 30, 31, 32 | the Supported Log Pages, Commands Supported and Effects and Feature Identifiers Supported and Effects log pages mark the mandatory log pages, commands and features of an I/O controller as supported (bit 0 = 1) and keep every other field of an unsupported entry 0 |
| NVME-V24 | CrtoDefined | Base 2.4 Figure 57 (CRTO), Figure 36 (CAP.CRMS) | CRTO (mandatory from revision 2.0) holds CRIMT = 0 when CAP.CRMS.CRIMS is 0 and a nonzero CRWMT when CAP.CRMS.CRWMS is 1 |
| NVME-V7 | ReadData | NVM 1.3 3.3.4 (Read), 3.3.8 (Write Zeroes), 3.3.3.2.1 (deallocated blocks) | a Read returns the data last written to the logical blocks (zeroes for blocks never written, written as zeroes or deallocated) |
| NVME-V8 | CompareResult | NVM 1.3 3.3.1 (Compare) | Compare completes successfully when the data equals the logical blocks and with Compare Failure otherwise |
| NVME-V9 | RangeAccept | NVM 1.3 3.3.4, 3.3.6; Figure 18 (LBA Out of Range) | a command whose blocks lie inside the namespace is not rejected with LBA Out of Range |
| NVME-V10 | StatusForInvalid | Base 2.4 Figures 102, 103; NVM 1.3 Figure 18 (status of each invalid command) | a deliberately invalid command completes with the status code the specification names for it |
| NVME-V11 | IdentifyEntrySize | Base 2.4 Figure 338 (SQES, CQES) | Identify Controller reports 6 and 4 as the required and maximum entry sizes of the NVM command set queues |
| NVME-V12 | QueueAlloc | Base 2.4 5.2.30.1.5, 5.3.1, 5.3.2 | a Create I/O queue command within the number of queues allocated and otherwise valid completes successfully |
| NVME-V13 | AerEventType | Base 2.4 Figure 151 (Asynchronous Event Type) | the Asynchronous Event Type of an Asynchronous Event Request completion is a defined type |
| NVME-V14 | SmartCounters | Base 2.4 Figure 213 (Host Read Commands, Host Write Commands) | the SMART / Health Host Read and Host Write Commands counts equal the commands the controller completed successfully (since the last reset of the counters: power-on) |
| NVME-V25 | IdentifyStrings | Base 2.4 Figure 338 (SN, MN, FR); 1.4.2 (ASCII strings) | the Serial Number, Model Number and Firmware Revision fields contain only 7-bit ASCII values 20h to 7Eh and are not all spaces (the second part is defined here) |
| NVME-V26 | FirmwareRevisionMatch | Base 2.4 Figure 338 (FR); 5.2.13.1.4, Figure 215 (AFI, FRS1 .. FRS7) | the Firmware Revision of Identify Controller equals the firmware revision of the active slot (AFI bits 2:0) in the Firmware Slot Information log page |
| NVME-V27 | IdentifyVersion | Base 2.4 Figure 338 (VER); Figures 37, 38 (VS) | the Version field of Identify Controller equals the VS property and is nonzero (from revision 1.2) |
| NVME-V28 | IeeeOui | Base 2.4 Figure 338 (IEEE, bytes 75:73) | the IEEE OUI Identifier of Identify Controller is nonzero (whether it is registered cannot be checked here: defined here) |
| NVME-V29 | ControllerIdRange | Base 2.4 Figure 338 (CNTLID); Figure 27 (Controller IDs FFF0h to FFFFh) | the Controller Identifier of Identify Controller is not in the range FFF0h to FFFFh |
| NVME-V30 | ControllerLists | Base 2.4 5.2.14.2.11, 5.2.14.2.12 (CNS 12h, 13h); 4.6.1, Figure 139 (Controller List) | the Controller Lists of Identify CNS 12h and 13h hold at most 2,047 identifiers in ascending order and name the controller (CNTLID) when it is at or above the CNTID of the command |
| NVME-V31 | Rtd3Entry | Base 2.4 Figure 338 (RTD3E); 8.1.19.4 (RTD3 entry latency) | CSTS.SHST reads 10b at the latest RTD3E microseconds after CC.SHN is set to 01b (judged on the reads of CSTS, not on the first read that shows completion) |
| NVME-V32 | Rtd3Resume | Base 2.4 Figure 338 (RTD3R); 8.1.19.4 (RTD3 resume latency); the enable-to-ready part is defined here | CSTS.RDY reads 1 at the latest RTD3R microseconds after CC.EN is set (judged on the reads of CSTS) |
| NVME-V33 | OaesDefined | Base 2.4 Figure 338 (OAES); Figure 155 (Attached Namespace Attribute Changed); Figure 474 (bit 8) | the reserved bits of OAES are 0 and OAES.NSAN (bit 8) is 1 when the controller sends the Namespace Attribute Changed notice |
| NVME-V34 | OptionalEventEnabled | Base 2.4 Figure 338 (OAES, optional events are not sent before the host enables them); Figure 474 (NAN, bit 8); 5.2.30.1.6 | the Namespace Attribute Changed notice is sent only after Set Features Asynchronous Event Configuration set bit 8 |
| NVME-V35 | CtrattDefined | Base 2.4 Figure 338 (CTRATT) | the reserved bits 31:25 of CTRATT are 0, IIELLSS is not 11b, FDPS and FCM are not both set and NG is clear unless OACS.NMS is set |
| NVME-V36 | RpmbBpWriteProtection | Base 2.4 Figure 338 (RPMBBPWPS, byte 102 bits 1:0); 8.1.3.3 | RPMBBPWPS is 01b or 10b for a controller of revision 2.1 or later (00b only up to 2.0, 11b is reserved) |
| NVME-V37 | LogPageAttributes | Base 2.4 Figure 338 (LPA); 5.2.13.1.1, 5.2.13.1.6, 5.2.13.1.18 (log pages 00h, 05h, 12h) | LPA bit 7 is 0, MLPS implies CSES, and a controller that returned the Supported Log Pages, Commands Supported and Effects and Feature Identifiers Supported and Effects log pages reports MLPS and CSES (MLPS part defined here) |
| NVME-V38 | FirmwareSlots | Base 2.4 Figure 338 (FRMW); Figure 215 (AFI) | the reserved bits 7:6 of FRMW are 0, the number of firmware slots (bits 3:1) is 1 to 7 and the active slot of the Firmware Slot Information log page is one of them |
| NVME-V39 | CompositeTemperature | Base 2.4 Figure 338 (WCTEMP, CCTEMP); the order of the two is defined here | WCTEMP and CCTEMP are nonzero (revision 1.2 or later) and WCTEMP does not exceed CCTEMP |
| NVME-V40 | RecommendedLimits | Base 2.4 Figure 338 (ACL, AERL) | the Abort Command Limit and the Asynchronous Event Request Limit allow at least four commands (should) |
| NVME-V41 | PowerStateDescriptor | Base 2.4 Figure 338 (NPSS, PSD0); Figure 340 (Power State Descriptor) | NPSS is at most 31 and the Power State 0 Descriptor has its reserved bits clear, defined scales, vault times of at most 99 and relative read / write latency / throughput below the number of power states |
| NVME-V42 | SubsystemNqn | Base 2.4 Figure 338 (SUBNQN); 4.7 (NVMe Qualified Names), 1.4.2 | SUBNQN is a NUL terminated NQN of at most 223 bytes in the format nqn.yyyy-mm.reverse-domain[:identifier], padded with NUL bytes (padding: should) |
| NVME-V43 | VolatileWriteCache | Base 2.4 Figure 338 (VWC); 7.2 (Flush), 5.2.30.1.4 (Volatile Write Cache feature) | VWC.FB is 11b exactly when Flush with NSID FFFFFFFFh succeeds (10b when it fails with Invalid Namespace or Format; 00b only up to 1.3, 01b reserved) and VWC.VWCP is 1 exactly when the Volatile Write Cache feature is supported |
| NVME-V44 | FormatAttributes | Base 2.4 Figure 338 (FNA); 5.2.11 (Format NVM) | the reserved bits 7:4 of FNA are 0, FNA.FNVMBS is 0 exactly when Format NVM with NSID FFFFFFFFh succeeds and SENS and FNS are 0 when FNVMBS is 1 |
| NVME-V45 | IdentifyReserved | Base 2.4 Figure 338 (reserved bits and bytes, KAS, CQT, CCRL); 5.2.14.2.1 | the reserved bits and bytes of the Identify Controller data structure are 0, and the fields of capabilities this controller does not offer (Keep Alive, command quiesce, cross-controller reset: defined here) are 0 |
| NVME-V46 | OacsFormat | Base 2.4 Figure 338 (OACS, FNVMS bit 1); 5.2.11 (Format NVM) | OACS.FNVMS is 1 exactly when Format NVM is supported (it completes successfully; with the bit clear it is rejected with Invalid Command Opcode) |
| NVME-V47 | PmrCapabilitiesDefined | Base 2.4 Figure 58 (PMRCAP: reserved bits, PMRTU, BIR, PMRWBM, CMSS, WDS, RDS) | PMRCAP has its reserved bits 31:25, 15:14 and 2:0 clear, PMRTU is 00b or 01b, BIR is 010b to 101b and names the BAR the host used, PMRWBM is nonzero with bits 3:2 clear, and RDS and WDS are clear when CMSS is clear |
| NVME-V48 | PmrElasticityDefined | Base 2.4 Figure 61 (PMREBS: reserved bits 7:5, PMRSZU) | PMREBS has its reserved bits 7:5 clear and PMRSZU is 0h to 3h (bytes, KiB, MiB, GiB) |
