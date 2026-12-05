// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The NVMe rule catalogue. Sources: NVM Express Base Specification 2.4 ("Base"), NVM Express NVM Command Set 1.3 ("NVM"),
//! NVM Express over PCIe Transport 1.4 ("Transport"), by section or figure; every Source names its revision. The round-1 citations
//! (Base 2.1, NVM 1.1, Transport 1.3 numbering) are kept per rule in docs/ref/nvme/versions.md (tools/nvme/citations_round1.tsv).
//! "(should)" marks a recommendation of the specification; `defined here` marks a number the specification leaves open.

use periph::rule_enum;

rule_enum! {
    /// An NVMe rule seen from the driver. `R`: registers, enable, reset, shutdown (host); `V`: what the controller shows the driver;
    /// `D`: doorbells; `Q`: queues and queue creation; `P`: data pointers (PRP, SGL); `C`: completion queue entries; `A`: Admin commands;
    /// `N`: NVM commands; `I`: interrupts.
    pub enum Rule {
        // ---- R: registers, enable, reset, shutdown -------------------------------------------------------------------------
        EnBeforeAdminQueue => ("NVME-R1", "Base 2.4 3.5.1 steps 2, 5; Figure 44 - 46", "CC.EN is set only after AQA, ASQ and ACQ have been programmed"),
        AdminQueueWhileEnabled => ("NVME-R2", "Base 2.4 Figures 44, 45, 46 (AQA, ASQ, ACQ), Figure 41 (EN)", "AQA, ASQ and ACQ are written only while CC.EN is cleared"),
        AdminQueueSize => ("NVME-R3", "Base 2.4 Figure 44 (ACQS, ASQS)", "the Admin queue sizes in AQA are at least two entries (a 0's based value of at least 1) when the controller is enabled"),
        AdminQueueAlign => ("NVME-R4", "Base 2.4 Figures 45, 46", "the ASQ and ACQ base addresses are aligned to the memory page size CC.MPS selects"),
        MpsRange => ("NVME-R5", "Base 2.4 Figure 36 (MPSMIN, MPSMAX), Figure 41 (MPS)", "CC.MPS selects a page size between CAP.MPSMIN and CAP.MPSMAX"),
        CcWhileEnabled => ("NVME-R6", "Base 2.4 Figure 41 (MPS, CSS, AMS)", "CC.MPS, CC.CSS and CC.AMS are modified only while CC.EN is cleared"),
        QueueEntrySize => ("NVME-R7", "Base 2.4 3.3.1.1 step 2; Figure 41 (IOSQES, IOCQES); 5.3.1, 5.3.2 (Invalid Queue Size)", "CC.IOSQES and CC.IOCQES hold the entry sizes of the Identify Controller SQES / CQES (6 and 4) before an I/O queue is created"),
        EnableToggle => ("NVME-R8", "Base 2.4 Figure 41 (EN)", "CC.EN is set only while CSTS.RDY is 0 and cleared only while CSTS.RDY is 1"),
        SubmitBeforeReady => ("NVME-R9", "Base 2.4 Figure 42 (RDY)", "no command is submitted (no submission queue doorbell is written) while CSTS.RDY is 0 after enabling (should)"),
        DoorbellStride => ("NVME-R10", "Transport 1.4 3.1.2.1, 3.1.2.2 (offsets 1000h + n * (4 << CAP.DSTRD))", "doorbell registers are written at 1000h plus a multiple of the stride 4 << CAP.DSTRD"),
        ShutdownQueues => ("NVME-R11", "Base 2.4 3.6.1 step 1b, 1c", "a normal shutdown (CC.SHN = 01b) is preceded by deleting all I/O Submission and Completion Queues (should)"),
        SubmitAfterShutdown => ("NVME-R12", "Base 2.4 3.6.1 step 1a", "no new command is submitted after CC.SHN has been written (should)"),
        DoorbellRead => ("NVME-R13", "Transport 1.4 3.1.2.1, 3.1.2.2", "the host does not read doorbell registers (should)"),
        // ---- V: what the controller shows the driver (registers, timing) -----------------------------------------------------
        RdyWithinTo => ("NVME-V1", "Base 2.4 Figure 36 (TO), 3.5.4", "CSTS.RDY becomes 1 within CAP.TO (500 ms units; one unit is 2048 clocks, defined here) after CC.EN is set"),
        RdyClearWithinTo => ("NVME-V2", "Base 2.4 Figure 36 (TO), Figure 42 (RDY)", "CSTS.RDY becomes 0 within CAP.TO after CC.EN is cleared"),
        ShutdownWithinTo => ("NVME-V3", "Base 2.4 3.6.1; Figure 42 (SHST)", "CSTS.SHST reaches 10b (shutdown complete) within CAP.TO after CC.SHN is written (window defined here)"),
        AdminQueuePersist => ("NVME-V4", "Base 2.4 3.7.2; Figures 44, 45, 46 (not reset by Controller Reset)", "AQA, ASQ and ACQ read back the value written, also after a Controller Reset"),
        CapSanity => ("NVME-V5", "Base 2.4 Figure 36 (MQES, MPSMIN, MPSMAX)", "CAP.MQES is at least 1 (two entries), CAP.MPSMIN is not greater than CAP.MPSMAX and the reserved bits of CAP (63:62, 23:19) read 0"),
        VersionDefined => ("NVME-V6", "Base 2.4 Figures 37, 38 (VS)", "VS holds a version the specification defines (1.0 to 2.4)"),
        PmrAccessReady => ("NVME-R14", "Base 2.4 Figure 59 (PMRCTL.EN), Figure 60 (PMRSTS.NRDY)", "the Persistent Memory Region is read or written only while PMRCTL.EN is 1 and PMRSTS.NRDY is 0"),
        // ---- D: doorbells -----------------------------------------------------------------------------------------------------
        SqTailRange => ("NVME-D1", "Transport 1.4 Figure 5; Base 2.4 3.3.1.2", "a Submission Queue Tail doorbell value is smaller than the queue size"),
        SqFull => ("NVME-D2", "Base 2.4 3.3.1.5 (Full Queue); 3.3.1.2", "no entry is added to a full Submission Queue (the tail never reaches the head the controller reported)"),
        CqHeadRange => ("NVME-D3", "Transport 1.4 Figure 6; Base 2.4 3.3.1.2", "a Completion Queue Head doorbell value is smaller than the queue size"),
        CqHeadPast => ("NVME-D4", "Base 2.4 3.3.1.2, 3.3.1.4 (Empty Queue)", "the Completion Queue Head doorbell never passes the entries the host has seen posted (removing an entry from an empty queue)"),
        DoorbellNoQueue => ("NVME-D5", "Transport 1.4 3.1.2.1, 3.1.2.2", "a doorbell is written only for a queue that exists"),
        // ---- Q: queues -----------------------------------------------------------------------------------------------------------
        CidUnique => ("NVME-Q1", "Base 2.4 Figure 92 (CID)", "the Command Identifier is unique among the commands outstanding in a Submission Queue"),
        PsdtReserved => ("NVME-Q2", "Base 2.4 Figure 92 (PSDT)", "the PSDT field is not the reserved value 11b"),
        SqBeforeCq => ("NVME-Q3", "Base 2.4 3.3.1.1 steps 5, 6; 3.3.1.2; Figure 577 (CQID); Figure 579 (Completion Queue Invalid)", "an I/O Submission Queue is created only for an I/O Completion Queue that exists"),
        CqDeleteOrder => ("NVME-Q4", "Base 2.4 3.3.1.2; 5.3.3 (Invalid Queue Deletion)", "an I/O Completion Queue is deleted only after all Submission Queues using it are deleted"),
        QueueSize => ("NVME-Q5", "Base 2.4 Figures 572, 576 (QSIZE); Figure 36 (MQES)", "the size of an I/O queue is at least 2 entries and at most CAP.MQES + 1 (QSIZE is 0's based)"),
        QueueId => ("NVME-Q6", "Base 2.4 Figures 572, 576 (QID); 5.2.30.1.5", "an I/O queue identifier is not 0, not above the number of queues the Number of Queues feature allocated and not in use"),
        QueueAlign => ("NVME-Q7", "Base 2.4 Figures 571, 575 (PRP1)", "the base address of a queue (or its PRP List pointer) is memory page aligned with an offset of 0"),
        NumQueuesOnce => ("NVME-Q8", "Base 2.4 5.2.30.1.5", "the Number of Queues feature is set only before any I/O queue is created"),
        QueueContiguous => ("NVME-Q9", "Base 2.4 Figures 573, 577 (PC); Figure 36 (CQR)", "Physically Contiguous is 1 when CAP.CQR is 1"),
        InterruptVector => ("NVME-Q10", "Base 2.4 Figure 573 (IV); Transport 1.4 Figure 7 (IV), 3.5", "the Interrupt Vector of a Completion Queue is one of the vectors the host allocated"),
        QueueListEntry => ("NVME-Q11", "Base 2.4 Figures 573, 577 (PC); 4.3.1 (PRP List entries)", "every entry of the PRP List of a non-contiguous queue (CAP.CQR = 0, PC = 0) is memory page aligned"),
        QueueListLength => ("NVME-Q12", "Base 2.4 Figures 573, 577 (PC); 4.3.1 (PRP List)", "the PRP List of a non-contiguous queue names one memory page per page of the queue (queue size times entry size, rounded up); an entry of 0 is an empty entry (defined here)"),
        CmbQueueSupport => ("NVME-Q13", "Base 2.4 Figure 48 (CMBSZ.SQS, CQS); 8.2.1", "an I/O Submission (Completion) Queue is placed in the Controller Memory Buffer only if CMBSZ.SQS (CQS) is set"),
        // ---- P: data pointers ----------------------------------------------------------------------------------------------------
        Prp1Dword => ("NVME-P1", "Base 2.4 4.3.1 (Figure 111)", "the offset of PRP1 is dword aligned (bits 1:0 are 0)"),
        Prp2Offset => ("NVME-P2", "Base 2.4 4.3.1", "a second PRP entry that points at a data page has an offset of 0 and is memory page aligned"),
        PrpListAlign => ("NVME-P3", "Base 2.4 4.3.1", "a PRP List pointer is qword aligned"),
        PrpListEntry => ("NVME-P4", "Base 2.4 4.3.1", "every PRP entry inside a PRP List (including the pointer to the next list) has an offset of 0"),
        TransferSize => ("NVME-P5", "Base 2.4 Figure 338 (MDTS)", "a command transfers at most the Maximum Data Transfer Size (a command that exceeds it is aborted with Invalid Field in Command)"),
        SglSegmentLast => ("NVME-P6", "Base 2.4 4.3.2 (SGL segment)", "an SGL Segment or Last Segment descriptor is the last descriptor of its segment"),
        SglLastSegment => ("NVME-P7", "Base 2.4 4.3.2 (Figure 122)", "the segment an SGL Last Segment descriptor points at holds no SGL Segment or Last Segment descriptor"),
        SglSegmentLength => ("NVME-P8", "Base 2.4 4.3.2 (Figures 121, 122)", "the length of an SGL Segment or Last Segment descriptor is nonzero and a multiple of 16"),
        SglType => ("NVME-P9", "Base 2.4 4.3.2 (Figures 116, 117, 118; Figure 338 SGLS)", "every SGL descriptor is of a type and subtype the controller supports (Data Block, Bit Bucket, Segment, Last Segment with subtype 0)"),
        SglCoversTransfer => ("NVME-P10", "Base 2.4 4.3.2", "the Data Block and Bit Bucket lengths of an SGL together cover the amount of data to transfer"),
        SglDwordAligned => ("NVME-P11", "Base 2.4 4.3.2 (Figure 119); Figure 338 (SGLS 10b)", "Data Block descriptors have dword aligned address and length when the controller requires dword alignment"),
        PrpPresent => ("NVME-P12", "Base 2.4 4.3.1", "PRP2 holds a data page or a list pointer whenever the transfer extends beyond the page of PRP1"),
        CmbListLocation => ("NVME-P13", "Base 2.4 8.2.1 (CMBLOC.CDPCILS); Figure 47", "a command of a Submission Queue in host memory has no PRP List in the Controller Memory Buffer (the controller aborts it with Invalid Use of Controller Memory Buffer, 12h)"),
        // ---- C: completion queue entries ---------------------------------------------------------------------------------------
        CqePhase => ("NVME-C1", "Base 2.4 4.2.4 (Phase Tag); Figure 99 (P)", "the Phase Tag of an entry written over a previous entry of a Completion Queue slot is inverted"),
        CqeSqId => ("NVME-C2", "Base 2.4 Figure 98 (SQID)", "the SQ Identifier of a completion names the Submission Queue the command was submitted to"),
        CqeCid => ("NVME-C3", "Base 2.4 Figure 99 (CID)", "the Command Identifier of a completion names an outstanding command of that Submission Queue"),
        CqeSqHead => ("NVME-C4", "Base 2.4 Figure 98 (SQHD); 3.3.1.2", "SQ Head Pointer is smaller than the queue size and never passes the tail the host submitted"),
        StatusDefined => ("NVME-C5", "Base 2.4 Figures 102, 103, 104; NVM 1.3 Figures 18, 19, 20", "the status of a completion is a status code the specification defines for its status code type"),
        CqeReserved => ("NVME-C6", "Base 2.4 Figure 97 (DW1; Command Specific, not defined by the commands the model implements)", "Dword 1 of a completion queue entry is 0"),
        // ---- A: Admin commands --------------------------------------------------------------------------------------------------
        NumQueuesMax => ("NVME-A1", "Base 2.4 Figure 472 (NCQR, NSQR)", "the Number of Queues Requested is not 65535 (the value 65534 is the maximum)"),
        LogPageOffset => ("NVME-A2", "Base 2.4 Figure 206 (LPOL)", "the Get Log Page offset is dword aligned"),
        AerLimit => ("NVME-A3", "Base 2.4 Figure 338 (AERL); 5.2.2", "no more Asynchronous Event Request commands are outstanding than AERL + 1"),
        FormatLbaf => ("NVME-A4", "Base 2.4 Figure 195 (LBAFL, LBAFU); Figure 196 (Invalid Format)", "the Format NVM LBA Format index is one the namespace supports (at most NLBAF)"),
        IdentifyNsid => ("NVME-A5", "Base 2.4 5.2.14 (Identify); Figure 93 (NSID)", "Identify Namespace names namespace 1..NN or FFFFFFFFh"),
        FeatureSave => ("NVME-A6", "Base 2.4 Figure 554 (Feature Identifier Not Saveable); Figure 464 (SV)", "Set Features sets SV only for a feature the controller can save"),
        FeatureId => ("NVME-A7", "Base 2.4 Figures 200, 466 (Feature Identifiers)", "Get / Set Features names a defined and supported Feature Identifier"),
        LogPageId => ("NVME-A8", "Base 2.4 Figure 209 (Log Page Identifiers); Figure 331 (Invalid Log Page)", "Get Log Page names a supported Log Page Identifier"),
        // ---- N: NVM commands ----------------------------------------------------------------------------------------------------
        LbaRange => ("NVME-N1", "NVM 1.3 3.3.4 (Read), 3.3.6 (Write), 3.3.1 (Compare), 3.3.8 (Write Zeroes); Figure 18 (LBA Out of Range)", "SLBA + number of logical blocks does not exceed the namespace size NSZE"),
        NamespaceId => ("NVME-N2", "NVM 1.3 Figure 22 (NSID note 2); Base 2.4 Figure 103 (Invalid Namespace or Format)", "an I/O command names an active namespace (FFFFFFFFh only for Flush)"),
        DsmRange => ("NVME-N3", "NVM 1.3 3.3.3 (Dataset Management, Context Attributes)", "every Dataset Management range lies inside the namespace"),
        UnsupportedOpcode => ("NVME-N4", "NVM 1.3 Figure 22; Base 2.4 Figure 338 (ONCS)", "an I/O command opcode is one the controller supports (Compare, Write Zeroes and Dataset Management as ONCS reports)"),
        // ---- I: interrupts --------------------------------------------------------------------------------------------------------
        IrqUnusedVector => ("NVME-I1", "Transport 1.4 3.5.1 (Pin Based, Single MSI, and Multiple MSI Behavior; IS register)", "an interrupt is signalled only on a vector a Completion Queue with interrupts enabled uses"),
        IrqMasked => ("NVME-I2", "Base 2.4 Figure 39 (INTMS); Transport 1.4 3.5.1", "no interrupt is signalled on a vector masked by INTMS (pin / MSI)"),
        IrqDisabledQueue => ("NVME-I3", "Base 2.4 Figure 573 (IEN); Transport 1.4 3.5.1", "no interrupt is signalled on a vector used only by Completion Queues created with interrupts disabled"),
        IrqAggTime => ("NVME-I4", "Base 2.4 5.2.30.2.1 (TIME); Transport 1.4 3.5", "an interrupt follows a posted completion within the Aggregation Time (100 us units; 16 clocks each, defined here) plus a settle margin (defined here)"),
        IntmsInMsix => ("NVME-I5", "Base 2.4 Figures 39, 40 (INTMS, INTMC)", "the host does not access INTMS / INTMC when MSI-X is used"),
        MsixMasked => ("NVME-I6", "Transport 1.4 3.5 (MSI-X Based Behavior)", "no MSI-X message is sent for a vector whose MSI-X Table Vector Control mask bit is 1"),
        MsixPending => ("NVME-I7", "Transport 1.4 3.5 (MSI-X Based Behavior)", "the PBA bit of a vector whose message is held back by a mask bit reads 1"),
        MsixUnmask => ("NVME-I8", "Transport 1.4 3.5 (MSI-X Based Behavior); window defined here", "a held MSI-X message is sent when its vector is unmasked, within 2048 clocks (defined here)"),
        MsixProgrammed => ("NVME-I9", "Transport 1.4 3.5 (unique message data per vector); the ordering is defined here", "the MSI-X Table entry (address and data) of a vector is programmed before a Completion Queue that uses the vector is created"),
        PmrReadback => ("NVME-V16", "Base 2.4 Figure 58 (PMRWBM), 8.2.5; Figures 59, 60", "a read of a Persistent Memory Region location returns the data last written, also after a write barrier and a Controller Reset, a PMR disable and enable, or a power cycle"),
        PmrReady => ("NVME-V17", "Base 2.4 Figure 58 (PMRTO, PMRTU), Figure 60 (NRDY)", "PMRSTS.NRDY clears within PMRCAP.PMRTO (500 ms units; 2048 clocks each, defined here) after PMRCTL.EN is set"),
        CmbRegisters => ("NVME-V18", "Base 2.4 Figure 52 (CMBMSC.CRE), 3.1.4.11, 3.1.4.12", "CMBLOC and CMBSZ read 0 while CMBMSC.CRE is 0"),
        CmbReadback => ("NVME-V19", "Base 2.4 8.2.1", "a read of the Controller Memory Buffer through its BAR returns the data the host last wrote there (the first 4 KiB scratch area, defined here)"),
        CmbBaseInvalid => ("NVME-V20", "Base 2.4 Figure 53 (CMBSTS.CBAI)", "CMBSTS.CBAI reads 1 when CMBMSC.CRE and CMSE are set and the controller base address is invalid, and 0 otherwise"),
        CntrlType => ("NVME-V21", "Base 2.4 Figure 338 (CNTRLTYPE, byte 111)", "Identify Controller reports a controller type (1h: I/O controller); 0h is reserved for implementations of revision 1.4 and later"),
        IdentifyIndependent => ("NVME-V22", "Base 2.4 Figure 336 (CNS 08h), Figure 346 (NSFEAT, NMIC, FPI, reserved bits)", "Identify CNS 08h returns the I/O Command Set Independent Identify Namespace data structure with its reserved fields cleared"),
        SupportedLists => ("NVME-V23", "Base 2.4 Figures 210, 211 (LSUPP), 216, 217 (CSUPP), 270, 271 (FSUPP); Figures 28, 30, 31, 32", "the Supported Log Pages, Commands Supported and Effects and Feature Identifiers Supported and Effects log pages mark the mandatory log pages, commands and features of an I/O controller as supported (bit 0 = 1) and keep every other field of an unsupported entry 0"),
        CrtoDefined => ("NVME-V24", "Base 2.4 Figure 57 (CRTO), Figure 36 (CAP.CRMS)", "CRTO (mandatory from revision 2.0) holds CRIMT = 0 when CAP.CRMS.CRIMS is 0 and a nonzero CRWMT when CAP.CRMS.CRWMS is 1"),
        // ---- V: command semantics ---------------------------------------------------------------------------------------------
        ReadData => ("NVME-V7", "NVM 1.3 3.3.4 (Read), 3.3.8 (Write Zeroes), 3.3.3.2.1 (deallocated blocks)", "a Read returns the data last written to the logical blocks (zeroes for blocks never written, written as zeroes or deallocated)"),
        CompareResult => ("NVME-V8", "NVM 1.3 3.3.1 (Compare)", "Compare completes successfully when the data equals the logical blocks and with Compare Failure otherwise"),
        RangeAccept => ("NVME-V9", "NVM 1.3 3.3.4, 3.3.6; Figure 18 (LBA Out of Range)", "a command whose blocks lie inside the namespace is not rejected with LBA Out of Range"),
        StatusForInvalid => ("NVME-V10", "Base 2.4 Figures 102, 103; NVM 1.3 Figure 18 (status of each invalid command)", "a deliberately invalid command completes with the status code the specification names for it"),
        IdentifyEntrySize => ("NVME-V11", "Base 2.4 Figure 338 (SQES, CQES)", "Identify Controller reports 6 and 4 as the required and maximum entry sizes of the NVM command set queues"),
        QueueAlloc => ("NVME-V12", "Base 2.4 5.2.30.1.5, 5.3.1, 5.3.2", "a Create I/O queue command within the number of queues allocated and otherwise valid completes successfully"),
        AerEventType => ("NVME-V13", "Base 2.4 Figure 151 (Asynchronous Event Type)", "the Asynchronous Event Type of an Asynchronous Event Request completion is a defined type"),
        SmartCounters => ("NVME-V14", "Base 2.4 Figure 213 (Host Read Commands, Host Write Commands)", "the SMART / Health Host Read and Host Write Commands counts equal the commands the controller completed successfully (since the last reset of the counters: power-on)"),
    }
}
