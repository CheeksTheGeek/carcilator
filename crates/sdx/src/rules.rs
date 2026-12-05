// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The sdx rule catalogue of the Physical Layer 9.10 deltas (`SDX-U*` SDUC, `SDX-E*` extension registers, `SDX-Q*` command queue,
//! `SDX-P*` performance enhancement / cache, `SDX-X*` SD Express), the SDIO rules (`SDX-S*`), the UHS-II link rules (`SDX-L*`) and the
//! SD Host Controller rules (`SDX-H*`). Every rule has its stable ID, its citation (document, section) and its sentence; `docs/ref/sdx/rules.md`
//! is generated from this table and gated against it by `tests/catalogue.rs`.
//!
//! `PD` = SD Physical Layer Simplified Specification Version 9.10 (2023-11); `SDIO` = SDIO Simplified Specification 3.00; `UHS2` = UHS-II
//! Simplified Addendum 1.02; `SDHC` = SD Host Controller Simplified Specification (see `docs/ref/sdx/README.md` for the revision actually used);
//! `defined here` = chosen by this crate, explained in the README.

periph::rule_enum! {
    /// One sdx checker rule.
    pub enum Rule {
        // ---------------------------------------------------------------- Physical Layer 9.10: SDUC (over 2 TB)
        AcmdSducReady => ("SDX-U1", "PD 4.20.2, Figure 4-75", "an SDUC card completes ACMD41 (busy bit 1, CO2T = 1) only for a host that sent HCS = 1 and HO2T = 1"),
        Co2tCcs => ("SDX-U2", "PD 4.20.2, Figure 4-75 (CCS/CO2T = 01b is not used)", "a completed ACMD41 response with CO2T = 1 also has CCS = 1"),
        Ho2tHcs => ("SDX-U3", "PD 4.20.2, Figure 4-75 (HCS/HO2T = 01b is not used)", "a host does not send ACMD41 with HO2T = 1 and HCS = 0"),
        Cmd22Arg => ("SDX-U4", "PD 4.20.3, Figure 4-76", "the argument of CMD22 is the 6-bit address extension in bits 5:0, bits 31:6 are zero"),
        Cmd22Busy => ("SDX-U5", "PD 4.20.3 (the response type of CMD22 is R1, no busy is indicated)", "the card does not signal busy on DAT0 after the response to CMD22"),
        Cmd22Missing => ("SDX-U6", "PD 4.20.3 (CMD22 shall always precede a memory read/write command)", "a host sends CMD22 before every CMD17, CMD18, CMD24, CMD25, CMD32, CMD33 and CMD20 (Set Free AU) to an SDUC card"),
        Cmd22Order => ("SDX-U7", "PD 4.20.3 (CMD23 shall precede CMD22)", "a host does not send CMD23 between CMD22 and the memory command it extends"),
        AddrErrAfter22 => ("SDX-U8", "PD 4.20.3", "after CMD22 a command other than CMD12, CMD13, CMD17, CMD18, CMD20, CMD23, CMD24, CMD25, CMD32, CMD33 is answered with ADDRESS_ERROR in R1"),
        Acmd22Block => ("SDX-U9", "PD 4.20.4.1, Figure 4-79", "ACMD22 of an SDUC card returns one data block of 64 bits and a valid CRC16"),
        Acmd23Sduc => ("SDX-U10", "PD 4.20.4.2", "an SDUC card either gives no response to ACMD23 (ILLEGAL_COMMAND in the next R1) or answers with no error bit set"),
        Cmd12Tran => ("SDX-U11", "PD 4.20.6, Table 4-77", "an SDUC card accepts CMD12 in the transfer state and answers with R1 (state tran)"),
        CsdV3 => ("SDX-U12", "PD 4.20.1 (2), 5.3.4 (CSD Version 3.0)", "the CSD of an SDUC card has CSD_STRUCTURE = 2 and a valid CRC7"),
        OutOfRange => ("SDX-U13", "PD 4.20.3, Table 4-42 OUT_OF_RANGE", "a memory command whose 38-bit address is beyond the capacity is answered with OUT_OF_RANGE in its R1 or in the R1 of the next command, and moves no data"),
        // ---------------------------------------------------------------- Extension registers (CMD48 / CMD49 / CMD58 / CMD59)
        ExtRsvd => ("SDX-E1", "PD 5.7.2.1, Figure 5-4", "bit 26 of the CMD48 argument is zero"),
        ExtIoFno => ("SDX-E2", "PD 5.7.2.1, Figure 5-4 (I/O space: FNO is 3 bits, bit 35 = 0)", "with MIO = 1 argument bit 27 (frame bit 35) of CMD48 / CMD49 / CMD58 / CMD59 is zero (the FNO of the I/O space is bits 38:36)"),
        ExtPage => ("SDX-E3", "PD 5.7.1, 5.7.2.1, 5.7.2.2 (CMD48/49 cannot access data across a page boundary)", "the page offset (ADDR[8:0]) plus LEN plus 1 of a CMD48 / CMD49 register access does not exceed 512"),
        ExtMask => ("SDX-E4", "PD 5.7.2.2, Figure 5-7 (MW = 1: the mask is bits 15:8, the length is fixed to 1)", "a CMD49 with MW = 1 has bit 16 of the argument zero"),
        ExtReadTime => ("SDX-E5", "PD 5.7.2.1, 5.7.2.3 (3)", "the data of CMD48 starts within 1 second of the end bit of the command"),
        ExtWriteBusy => ("SDX-E6", "PD 5.7.2.2, 5.7.2.3 (3)", "the busy period of CMD49 is at most 1 second"),
        // ---------------------------------------------------------------- Command queue (CMD43 .. CMD47, Task Status)
        Q44Invalid => ("SDX-Q1", "PD 4.19.5, Table 4.19.9-1", "a CMD44 with a task ID that is already queued, larger than the queue depth, or with zero blocks gets no response"),
        Q45NotImmediate => ("SDX-Q2", "PD 4.19.5, Table 4.19.9-1", "a CMD45 that does not immediately follow a valid CMD44 gets no response"),
        Q4647Invalid => ("SDX-Q3", "PD 4.19.7, Table 4.19.9-1", "a CMD46 / CMD47 for a task that is not queued, has the other data direction, is not ready (voluntary mode) or is out of order (sequential mode) gets no response"),
        QDisabled => ("SDX-Q4", "PD 4.19.1, 4.19.2, Table 4-74", "with command queue disabled the class 1 commands CMD43 .. CMD47 get no response"),
        QEnabledIllegal => ("SDX-Q5", "PD 4.19.2, Table 4-74", "with command queue enabled a command outside the list of Table 4-74 gets no response"),
        QState => ("SDX-Q6", "PD 4.19.3, 4.19.4, Tables 4-75 and 4.19.4-1", "in command queue mode CURRENT_STATE of R1 is CQ tran (4) when idle, Rdt (5) during a task read, Wdt (6) during a task write and Bsy (7) while busy"),
        QReady => ("SDX-Q7", "PD 4.19.6", "at least one task is ready (task status) within 250 ms of the R1 of a successful task submission"),
        QReadStart => ("SDX-Q8", "PD 4.19.7", "the data of CMD46 starts within 100 ms of the R1"),
        QWriteBusy => ("SDX-Q9", "PD 4.19.7", "the busy time per block of a CMD47 write is at most 250 ms (500 ms for SDXC and SDUC)"),
        QAbortOp => ("SDX-Q10", "PD 4.19.8, Table 4.19.9-1", "CMD43 with an operation code other than 0001b / 0010b sets ERROR in R1; with an empty queue or an unknown task ID it sets no error"),
        QNeedsCache => ("SDX-Q11", "PD 4.19.1 (Cache Feature should be enabled before enabling Command Queue)", "a host does not enable command queue while the cache is disabled"),
        // ---------------------------------------------------------------- Speed classes: CMD20 (Video Speed Class), SD Status
        Cmd20Fields => ("SDX-V1", "PD 4.13.4.7.1, Figure 4-62", "CMD20 with VSC = 1 has bits 23:22 zero and a defined SCC value (0000b, 0001b, 0100b .. 1000b)"),
        Cmd20Busy => ("SDX-V2", "PD 4.13.4.7.2.3, 4.13.4.7.7.3, 4.13.4.7.8.3", "the busy of CMD20 is at most 1 s for Start Recording, 250 ms for Set Free AU and 50 ms for Release DIR"),
        SdStatus => ("SDX-V3", "PD 4.10.2 (Table 4.10.2-1: DAT_BUS_WIDTH, SPEED_CLASS)", "the SD Status block (ACMD13) reports DAT_BUS_WIDTH as the selected bus width (00b / 10b) and a SPEED_CLASS code of at most 04h"),
        // ---------------------------------------------------------------- SD Express: CMD8 (the sideband rules are SDX-X3 .. SDX-X6)
        Cmd8Rsvd => ("SDX-X1", "PD 4.3.13, Table 4-18", "the reserved bits 31:14 of the CMD8 argument are zero"),
        Cmd8Echo => ("SDX-X2", "PD 4.3.13", "the R7 response to CMD8 echoes the voltage supplied and the check pattern (argument bits 11:0)"),
        PvCrl => ("SDX-X3", "PD 3.7, Table 3-13 TPVCRL, Figure 3-25", "the card asserts CLKREQ# within TPVCRL = 1 ms of power valid on VDD2 / VDD3"),
        PerstClk => ("SDX-X4", "PD 3.7, Table 3-13 TPERST-CLK", "PERST# is de-asserted at least TPERST-CLK = 100 us after REFCLK is stable"),
        PcieSdClk => ("SDX-X5", "PD 3.7 (SD CLK shall only be provided when the host is entering SD mode)", "the host provides no SD CLK while the interface is in PCIe mode"),
        PcieDrive => ("SDX-X6", "PD 3.6 (an SD Express card shall not drive unused lines of the SD interface in PCIe mode)", "the card does not drive CMD, DAT0 and DAT1 while the interface is in PCIe mode"),
        // ---------------------------------------------------------------- SDIO 3.00
        CccrVersions => ("SDX-S1", "SDIO 6.9, Table 6-1 (00h, 01h) and the version code tables", "the CCCR/FBR format version reads at most 03h, the SDIO revision at most 04h and the SD format version at most 03h with bits 7:4 of 01h zero"),
        RfuReadZero => ("SDX-S2", "SDIO 6.9 (RFU bits are read-only and return 0; bits of functions that do not exist read 0), Table 6-1", "the reserved bits of a CCCR register and the bits of IOE, IOR, IEN and INT for functions the card does not have read as 0"),
        ResetZero => ("SDX-S3", "SDIO 6.9 (all writable bits are set to 0 after power-up or reset), 06h RES", "after the I/O card reset (CCCR 06h RES) the I/O enable and interrupt enable registers read 0"),
        IorTimeout => ("SDX-S4", "SDIO 6.9 03h IORx, 16.7.4 TPLFE_ENABLE_TIMEOUT_VAL (10 ms steps)", "IORx is set within TPLFE_ENABLE_TIMEOUT_VAL x 10 ms after IOEx was set"),
        IntEnable => ("SDX-S5", "SDIO 6.3 (an interrupt is signalled only if the function's enable and the master enable are set)", "the card signals an interrupt on DAT1 only while IENM and an IENx are set"),
        IntHeld => ("SDX-S6", "SDIO 6.3 (level sensitive: the function shall not release the interrupt until the cause is removed or commanded by the host)", "an interrupt on DAT1 is not released before the host accessed a function or the enable registers"),
        IntClear => ("SDX-S7", "SDIO 6.3, 8.1.7 (the card removes the interrupt after the cause is cleared), 16 clocks defined here", "DAT1 is released within 16 clocks of a read of INTx that shows no interrupt pending"),
        AccessTime => ("SDX-S8", "SDIO 6.2 (register read and write transfers complete in less than one second)", "the read data of CMD53 starts, and the busy of a CMD53 write ends, within 1 second"),
        R5Flags => ("SDX-S9", "SDIO 5.2.1, Figure 5-2, Table 5-1", "an R5 has the 16 stuff bits and the RFU flag bit 2 clear; for CMD53 the data field is 00h"),
        R5Raw => ("SDX-S10", "SDIO 5.2.1 (a write without RAW returns the data of the command)", "the R5 of a CMD52 write with RAW = 0 returns the byte that was written"),
        FnError => ("SDX-S11", "SDIO 5.2.1, Table 5-1 FUNCTION_NUMBER", "a CMD52 / CMD53 to a function number above the number of functions sets FUNCTION_NUMBER in R5"),
        R4Fields => ("SDX-S12", "SDIO 3.3, Figure 3-5, Table 3-1", "R4 has its stuff bits and the reserved I/O OCR bits 7:0 clear, and C stays set once it was set until the next reset"),
        Cmd5Fields => ("SDX-S13", "SDIO 3.2, Figure 3-4", "the stuff bits (31:25) of CMD5 are zero"),
        Cmd52Fields => ("SDX-S14", "SDIO 5.1, Figure 5-1", "CMD52 has bits 26 and 8 clear, and the write data field clear for a read"),
        Cmd53Block => ("SDX-S15", "SDIO 5.3, 6.13, Table 6-2 SMB", "CMD53 in block mode is sent only to a card with SMB set and after the block size of the function was written (non-zero)"),
        CisChain => ("SDX-S16", "SDIO 16.2 (tuple chain, link field, FFh terminators, 257-byte limit), 6.11 (CIS space of function 0)", "the tuple chain of a CIS lies inside the CIS space (001000h - 017FFFh), each tuple's link stays inside it and the chain ends with CISTPL_END or a link of FFh"),
        CisTuples => ("SDX-S17", "SDIO 16.5 Table 16-2, 16.6, 16.7.1 - 16.7.4", "the common CIS has CISTPL_MANFID, CISTPL_FUNCID (0Ch) and CISTPL_FUNCE type 00h; every function CIS has CISTPL_FUNCID (0Ch) immediately followed by CISTPL_FUNCE type 01h; the maximum block sizes are not zero"),
        SuspendHalt => ("SDX-S18", "SDIO 6.9 0Ch BR / BS, 6.4", "after the card reports a function suspended (BS and BR clear) no data block of that transfer starts"),
        Fn0Suspend => ("SDX-S19", "SDIO 6.9 0Ch BS (an access to the CIA cannot be suspended: BS stays 1)", "a bus release request for a transfer of function 0 leaves BS set"),
        AbortHalt => ("SDX-S20", "SDIO 6.9 06h ASx (the addressed function returns to the CMD state, pending data transfer is halted)", "no data block starts after the response to an I/O abort (CCCR 06h ASx) of the function that transfers"),
        // ---------------------------------------------------------------- SDIO in SPI mode
        SpiEntry => ("SDX-I1", "SDIO 4.2.1, 3.1 Figure 3-3 (CMD0 with CS low selects SPI mode); PD 7.2.1", "CMD0 sent with CS low is answered with the SPI R1 of the idle state (01h)"),
        SpiR1Format => ("SDX-I2", "SDIO 3.3 Figure 3-7, 5.2.2 Figure 5-3 (modified R1)", "the modified R1 byte has its start bit (bit 7) and its RFU bits 1 and 5 clear"),
        SpiNcr => ("SDX-I3", "PD 7.3.2; NCR 0 .. 8 bytes defined here as periph::sd SDP-R2 (PD 7.5 timing diagrams are removed in the Simplified Specification)", "the R1 of a command starts within 8 bytes of the end of the command"),
        SpiR4 => ("SDX-I4", "SDIO 3.3 Figure 3-6 (R4 in SPI mode)", "the stuff bits (26:24) of the 32 bits after the R1 of CMD5 are zero"),
        SpiR5 => ("SDX-I5", "SDIO 5.2.2 Figure 5-3, 5.2.1 (RAW = 0 returns the byte written), 5.3 (the CMD53 data field reads 00h)", "the byte after the R1 of a CMD52 write without RAW is the byte written and after the R1 of a CMD53 it is 00h"),
        SpiIllegal => ("SDX-I6", "SDIO 4.10.2 - 4.10.8 (an I/O only card in SPI mode answers an unsupported command with the invalid command response), Table C-2", "a command outside CMD0 / CMD5 / CMD52 / CMD53 / CMD59 is answered with the illegal command bit of R1 and those commands are not"),
        SpiFnError => ("SDX-I7", "SDIO 3.3 Figure 3-7 and 5.2.2 Figure 5-3 (function number error)", "CMD52 / CMD53 to a function number above the number of functions sets bit 4 of R1 and to an existing function does not"),
        SpiData => ("SDX-I8", "PD 7.2.3, 7.2.4, 7.3.3.1, 7.3.3.2", "a read block is the start block token FEh, the data and a valid CRC16; the data response token of a written block is xxx0sss1 with status 010 (accepted)"),
        SpiIrq => ("SDX-I9", "SDIO 8.1.1 (not selected: no interrupt unless SCSI and ECSI), 6.9 07h", "pin 8 is low only while an interrupt is pending and the card is selected, or while it is not selected with SCSI and ECSI set"),
        SpiCrc => ("SDX-I10", "SDIO 4.10.8 Note 1, 3.4.5 (CMD59); PD 7.2.8", "with CRC on (CMD59) a command with a bad CRC7 is answered with the com CRC error bit and a good one without it"),
        // ---------------------------------------------------------------- UHS-II 1.02 link and transaction packets
        HeaderFields => ("SDX-L1", "UHS2 5.2.3 (Figure 5-2, Table 5-3), 6.2.2.8", "a packet header has a defined packet type (CCMD 000b, DCMD 001b, RES 010b, DATA 011b, MSG 111b), the reserved bit clear and NP = 1 in a MSG"),
        Broadcast => ("SDX-L2", "UHS2 5.2.3 (broadcast packets are applicable only for CCMD), 6.2.2.3", "a packet with SID = DID is a CCMD"),
        MsgFormat => ("SDX-L3", "UHS2 5.2.4.1, Table 5-4, 5.2.4.2, Tables 5-5 and 5-6", "a MSG is 4 bytes with CTG = LMSG (000b), IDX FCREQ (0), FCRDY (1) or STAT (2), and the reserved bits of the index and code bytes clear"),
        MsgDup => ("SDX-L4", "UHS2 5.2.4.3", "every MSG is sent twice with the same content and no gap between the two packets"),
        CcmdLen => ("SDX-L5", "UHS2 6.2.2.2, Table 6-2", "a write CCMD carries a payload of the length PLEN gives (0, 4, 8 or 16 bytes), a read CCMD none, and the reserved bit is clear"),
        ResFormat => ("SDX-L6", "UHS2 6.2.2.5", "a RES (NACK = 0) echoes bits 6:0 of byte 2 and byte 3 of its CCMD and carries the PLEN payload of a read CCMD (and none for a write)"),
        NackEcode => ("SDX-L7", "UHS2 6.2.2.6, Table 6-4", "a RES (NACK = 1) is 4 bytes with ECODE COND_ERR (001b), ARG_ERR (010b) or GEN_ERR (011b) and the reserved bits clear"),
        FrameCrc => ("SDX-L8", "UHS2 5.2.1, 6.2.2 (all TLPs are added CRC16 in the Link Layer); polynomial defined here", "every framed packet carries a valid CRC16"),
        Framing => ("SDX-L9", "UHS2 5.2.1, 5.2.6 (packets are framed with SOP and EOP)", "only data symbols lie between SOP and EOP and a frame holds at least a header and its CRC16"),
        EnumNodeId => ("SDX-L10", "UHS2 5.2.3 (Node ID 15 after power cycle or FULL_RESET), 6.2.7", "a Device answers with SID 15 before ENUMERATE and with the first node ID of the ENUMERATE command after it"),
        DormantQuiet => ("SDX-L11", "UHS2 6.2.4, 5.2.8.1 (the Lanes go through STB.H to EIDL)", "after a GO_DORMANT_STATE is accepted the Device sends STB.H and then no symbol until the link is woken up"),
        EidlLength => ("SDX-L12", "UHS2 4.7 (Time A: EIDL Length 200 us min.)", "a Lane stays in EIDL at least 200 us before the wakeup STB.L"),
        DataFlow => ("SDX-L13", "UHS2 5.2.4.1 (FCREQ / FCRDY), 5.2.4.2", "a DATA packet is sent only after the receiver of the DATA has sent FCRDY"),
        CmdPlen => ("SDX-L14", "UHS2 6.2.12, Table 6-20 (PLEN column)", "a native command CCMD (CMD_REG write) has the PLEN of its Table 6-20 row: 00b for FULL_RESET and TRANS_ABORT, 01b (4 bytes) for GO_DORMANT_STATE, DEVICE_INIT and ENUMERATE"),
        CmdCategory => ("SDX-L15", "UHS2 6.2.12, Table 6-20 (CMD category column)", "DEVICE_INIT and ENUMERATE are broadcast CCMDs (DID = SID) and TRANS_ABORT is a P2P CCMD (DID != SID)"),
        RoRegWrite => ("SDX-L16", "UHS2 6.2.9.2 (P2P CCMD write to an RO / HwInit register: RES with NACK = 0, the bit value is not changed), Table 6-6", "a CCMD write to a Capabilities or Preset register is answered with RES (NACK = 0) and a later read returns the value read before"),
        InitState => ("SDX-L17", "UHS2 6.2.6 (DEVICE_INIT is accepted only in Config state), 5.2.9 Figure 5-15, 6.2.9.2.4 Config Completion (Config -> Active)", "DEVICE_INIT is answered with RES (NACK = 0) in the Config state and with a NACK once Config Completion has moved the Device to Active"),
        // ---------------------------------------------------------------- SD Host Controller (register interface)
        CmdInhibit => ("SDX-H1", "SDHC 3.00 2.2.6 (the Host Driver shall check Command Inhibit (DAT) and Command Inhibit (CMD) before writing the Command register), 2.2.9", "the Command register is written only while Command Inhibit (CMD) in Present State is 0"),
        AdmaValid => ("SDX-H2", "SDHC 3.00 1.13.4 (Valid = 0 generates ADMA Error Interrupt and stops ADMA)", "a descriptor line with Valid = 0 raises the ADMA Error interrupt (Error Interrupt Status bit 9) and stops the transfer"),
        AdmaLen => ("SDX-H3", "SDHC 3.00 1.13.3 (total length of the descriptor table is a multiple of the block size; equal to block size x block count when Block Count Enable is set)", "the Tran lines of a descriptor table add up to block size x block count"),
        AdmaAlign => ("SDX-H4", "SDHC 3.00 1.13.3, 1.13.4 (the minimum unit of address is 4 bytes; the address of a 32-bit descriptor line is on a 32-bit boundary)", "the address of a Tran or Link descriptor line has its lower two bits clear"),
        HcIntClear => ("SDX-H5", "SDHC 3.00 2.2.17 / 2.2.18 (status bits are RW1C: written 1 clears, written 0 leaves)", "writing the Normal / Error Interrupt Status register clears exactly the bits written as 1"),
        ResetSelf => ("SDX-H6", "SDHC 3.00 2.2.16, Table 2-22 (the Host Controller resets the Software Reset bits when the reset is done)", "the Software Reset bits read 0 within 10 microseconds of the write"),
        ClockStable => ("SDX-H7", "SDHC 3.00 2.2.14 (the Host Driver shall wait to set SD Clock Enable until Internal Clock Stable is 1)", "SD Clock Enable is set only while Internal Clock Stable reads 1"),
        InhibitClear => ("SDX-H8", "SDHC 3.00 2.2.9, Figures 2-11 to 2-13 (Command Inhibit (CMD) timing)", "Command Inhibit (CMD) reads 0 when Command Complete is set"),
        BufWrEnable => ("SDX-H9", "SDHC 3.00 1.7.1 (3), 2.2.9 bit 10 (Buffer Write Enable: data can be written to the buffer only while it is 1)", "the Buffer Data Port is written only while Buffer Write Enable in Present State is 1 (after Buffer Write Ready)"),
        BufWrReady => ("SDX-H10", "SDHC 3.00 2.2.9 bit 10 (neither Buffer Write Enable nor Buffer Write Ready after the last block data is written)", "Buffer Write Enable and the Buffer Write Ready interrupt are not set once the last block of a PIO write was written"),
        BufWrFull => ("SDX-H11", "SDHC 3.00 1.7.1 (3), 2.2.9 bit 10 (a change from 1 to 0 occurs when all the block data is written to the buffer)", "Buffer Write Enable reads 0 once a full block (block size bytes) was written to the Buffer Data Port"),
        Auto23Use => ("SDX-H12", "SDHC 3.00 2.2.5 Auto CMD Enable (2) (only when CMD18 or CMD25 is issued; if DMA is used, it shall be ADMA)", "a host sets Auto CMD23 Enable only for CMD18 / CMD25 and, with DMA, only with ADMA"),
        AutoCmdRsvd => ("SDX-H13", "SDHC 3.00 2.2.5 Auto CMD Enable (11b is reserved in 3.00; defined as Auto CMD Auto Select from 4.10)", "a host does not write 11b to the Auto CMD Enable field of a Version 3.00 controller"),
        Auto23Arg => ("SDX-H14", "SDHC 3.00 2.2.1 (2), 2.2.5 Auto CMD Enable (2) (CMD23 first, its argument is the Argument 2 register)", "an Auto CMD23 puts CMD23 on the SD bus before the command of the Command register and its 32-bit argument is the Argument 2 register"),
        Auto23Inhibit => ("SDX-H15", "SDHC 3.00 2.2.9 Command Inhibit (CMD), 2.2.17 bit 0 (not cleared / not generated by the response of CMD23)", "the response of CMD23 neither clears Command Inhibit (CMD) nor sets Command Complete: they follow the response of the main command"),
        AutoRespReg => ("SDX-H16", "SDHC 3.00 2.2.7 Table 2-12 (Auto CMD12 / Auto CMD23 response in REP[127:96], the command response in REP[31:0], unmodified bits preserved)", "the response of CMD23 (or Auto CMD12) is stored in REP[127:96] and the response of the main command in REP[31:0]"),
        Auto23Issue => ("SDX-H17", "SDHC 3.00 2.2.5 Auto CMD Enable (2) (if response errors of CMD23 are detected, the second command is not issued)", "no command is put on the SD bus after a CMD23 whose response had an error"),
        Auto23Err => ("SDX-H18", "SDHC 3.00 2.2.18 bit 8, 2.2.23 (Auto CMD Timeout Error: no response within 64 SDCLK cycles; D00 and D07 are 0 for Auto CMD23)", "a CMD23 response error sets Auto CMD Error in the Error Interrupt Status and exactly its bit (timeout D01 / CRC D02 / index D04) in the Auto CMD Error Status register; a missing response is a timeout exactly when it is later than 64 SDCLK cycles after the command"),
        // ---------------------------------------------------------------- SD Host Controller 4.00 / 4.10 / 4.20: Version 4 mode and ADMA3
        A64Cap => ("SDX-H19", "SDHC 4.20 2.2.25 bit 13, 2.2.26 bit 27 (64-bit Addressing is set only when 64-bit System Address Support for V4 is 1)", "a host sets 64-bit Addressing in Host Control 2 only when the Capabilities register says the controller supports 64-bit system addressing of Version 4 mode"),
        DmaSel01 => ("SDX-H20", "SDHC 4.20 2.2.11 bits 4-3 (2) (01b is \"Not Used\", a new assignment is not allowed)", "a host in Version 4 mode does not write DMA Select = 01b"),
        Ver410Feat => ("SDX-H21", "SDHC 4.20 2.2.25 bits 11 / 10, 2.2.5 Auto CMD Enable (3), 2.2.3, 1.13.3.1 (added in 4.10); 2.3.16 Table 2-63", "a host uses a field added in 4.10 (ADMA2 Length Mode, CMD23 Enable, Auto CMD Auto Select, the 32-bit Block Count, ADMA3) only on a controller whose Host Controller Version register reads 04h or more"),
        A3Select => ("SDX-H22", "SDHC 4.20 1.13.4.1 Figure 1-14 / 2.2.11 (2) / 2.2.26 bit 59", "a host starts ADMA3 (write to the ADMA3 Integrated Descriptor Address register) only with Host Version 4 Enable = 1, DMA Select = 11b and ADMA3 Support = 1"),
        A3Infinite => ("SDX-H23", "SDHC 4.20 1.13.4.2 (1)", "a Command Descriptor does not set Block Count Enable = 0 for a multiple block transfer (infinite transfer)"),
        A3Count => ("SDX-H24", "SDHC 4.20 1.13.4.2 (2)", "a Command Descriptor of ADMA3 has the 16-bit Block Count = 0000h and a non-zero 32-bit Block Count for a multiple block transfer"),
        A3NoData => ("SDX-H25", "SDHC 4.20 1.13.4.2 (3)", "a Command Descriptor with Data Present Select = 1 has a non-zero Block Size"),
        A3AutoSel => ("SDX-H26", "SDHC 4.20 1.13.4.2 (4), 2.2.5 Auto CMD Enable", "a Command Descriptor of a multiple block memory command (CMD18 / CMD25) uses Auto CMD Auto Select (11b), every other Command Descriptor uses Auto Command Disabled (00b)"),
        A3RespChk => ("SDX-H27", "SDHC 4.20 1.13.4.4", "a Command Descriptor sets Response Interrupt Disable = 1, Response Error Check Enable = 1 and Response Type R1 / R5 = 0 for a memory command (1 for CMD52 / CMD53)"),
        A3Last => ("SDX-H28", "SDHC 4.20 1.13.4.1 Table 1-15 ST3_SREG (b) (prior to 4.20 the last Command Descriptor shall be an SD command with data transfer)", "on a controller older than 4.20 the last Command Descriptor of an Integrated Descriptor list has Data Present Select = 1"),
        V4Sdma => ("SDX-H29", "SDHC 4.20 2.2.1 (2), 2.2.31 (1)", "in Version 4 mode SDMA reads and writes the system address held in the 64-bit ADMA System Address register, offset 000h is the 32-bit Block Count"),
        V4BlkCnt => ("SDX-H30", "SDHC 4.20 1.15.1, 2.2.3", "the 16-bit Block Count (007h-006h) is used when Host Version 4 Enable = 0 or it is non-zero, the 32-bit Block Count (003h-000h) when Host Version 4 Enable = 1 and the 16-bit Block Count is 0000h"),
        V4Desc128 => ("SDX-H31", "SDHC 4.20 1.13.2, 1.13.3.1 Figure 1-11, Host Control 2 bit 12 (3) / bit 13", "in Version 4 mode with 64-bit Addressing = 1 ADMA descriptor lines are 128 bits with the address in bits 95:32; with 64-bit Addressing = 0 they are 64 bits"),
        V4Len26 => ("SDX-H32", "SDHC 4.20 1.13.3.1 Tables 1-12 / 1-13", "with ADMA2 Length Mode = 1 the length of a descriptor line is the 26-bit value {bits 15:6, bits 31:16} (0 = 64 MB), with 0 the 16-bit value of bits 31:16 (0 = 64 KB)"),
        AutoSelect => ("SDX-H33", "SDHC 4.20 2.2.5 Auto CMD Enable (3), 2.2.25 bit 11", "Auto CMD Auto Select (11b) issues Auto CMD23 when CMD23 Enable = 1 and Auto CMD12 when CMD23 Enable = 0"),
        V4Auto12 => ("SDX-H34", "SDHC 4.20 2.2.5 Auto CMD Enable (1)", "with Host Version 4 Enable = 1 Auto CMD12 is issued when the 16-bit or the 32-bit Block Count has expired"),
        A3Trigger => ("SDX-H35", "SDHC 4.20 1.13.4.3, 2.2.33, Figure 1-14", "ADMA3 starts with the write to offset 07Bh in 32-bit addressing mode and to offset 07Fh in 64-bit addressing mode, not before"),
        A3CmdWrite => ("SDX-H36", "SDHC 4.20 1.13.4.2 Figure 1-15", "the four lines of a Command Descriptor are written to offsets 003h-000h, 007h-004h, 00Bh-008h and 00Fh-00Ch and the SD command put on the bus has the index and argument of the descriptor"),
        A3Adma2Addr => ("SDX-H37", "SDHC 4.20 1.13.4.1 Table 1-15 ST3_ADMA2, 1.13.4.2", "when ADMA3 starts the ADMA2 data transfer of a command, the ADMA System Address register points at the ADMA2 Descriptor placed right after its Command Descriptor"),
        A3Valid => ("SDX-H38", "SDHC 4.20 1.13.2 (Valid), 1.13.3.4, 2.2.30", "an Integrated or Command Descriptor line with Valid = 0 raises the ADMA Error interrupt (ADMA Error State ST_FDS) and stops ADMA3"),
        A3Complete => ("SDX-H39", "SDHC 4.20 1.13.4.1 Table 1-15 ST3_STOP", "Transfer Complete is raised once, on the transition to ST3_STOP after the last descriptor pair, not between pairs"),
        A3Cdend => ("SDX-H40", "SDHC 4.20 1.13.4.1 Table 1-15 ST3_SREG (a)", "from Host Controller Version 4.20 a Command Descriptor with CDEnd = 1 and no data transfer that is the last of the Integrated Descriptor list ends ADMA3 (ST3_STOP, Transfer Complete)"),
        RespIntDis => ("SDX-H41", "SDHC 4.20 2.2.5 bit 8, 2.2.18 bit 0", "with Response Interrupt Disable = 1 no Command Complete is raised, whatever the signal enables"),
        RespErr => ("SDX-H42", "SDHC 4.20 2.2.5 bits 7 / 6, 1.13.4.4, 1.17.3", "with Response Error Check Enable = 1 an error bit in the R1 (31, 30, 29, 26, 25, 23, 21, 20, 19) or R5 (COM_CRC_ERROR, ERROR, FUNCTION_NUMBER, OUT_OF_RANGE) of the response sets Response Error (Error Interrupt Status bit 11) and stops ADMA3"),
        InhibitHold => ("SDX-H43", "SDHC 4.20 1.17.1, 2.2.9 Command Inhibit (CMD), 2.2.17 bit 1 (added in 4.10)", "Command Inhibit (CMD) stays 1 while a response error status is set or a command was not issued by an error, until Software Reset For CMD Line"),
        SubCmd => ("SDX-H44", "SDHC 4.20 2.2.6 bit 2, 1.17.2, 2.2.9 bit 28 (added in 4.10)", "Sub Command Status in Present State reads the Sub Command Flag of the last write to the Command register"),
        // ---------------------------------------------------------------- Performance enhancement: cache
        FlushTime => ("SDX-P1", "PD 5.8.2.2, Table 5-30 byte 261", "the card clears Flush Cache within 1 second of it being set"),
        CfgReadback => ("SDX-P2", "PD 5.8.2.2, Table 5-30 bytes 260 and 262 (R/W)", "a read of the Cache Enable or Enable CQ bit returns the value last written when the feature is supported"),
    }
}

impl Rule {
    /// The rule is checked on host behaviour (the host program breaks it) rather than card behaviour.
    pub fn is_host(self) -> bool {
        matches!(
            self,
            Rule::Ho2tHcs
                | Rule::CmdInhibit
                | Rule::AdmaLen
                | Rule::AdmaAlign
                | Rule::ClockStable
            | Rule::BufWrEnable
            | Rule::Auto23Use
            | Rule::AutoCmdRsvd
            | Rule::A64Cap
            | Rule::DmaSel01
            | Rule::Ver410Feat
            | Rule::A3Select
            | Rule::A3Infinite
            | Rule::A3Count
            | Rule::A3NoData
            | Rule::A3AutoSel
            | Rule::A3RespChk
            | Rule::A3Last
                | Rule::HeaderFields
                | Rule::CcmdLen
                | Rule::Broadcast
                | Rule::FrameCrc
                | Rule::Framing
                | Rule::EidlLength
                | Rule::DataFlow
            | Rule::CmdPlen
            | Rule::CmdCategory
                | Rule::Cmd5Fields
                | Rule::Cmd52Fields
                | Rule::Cmd53Block
                | Rule::Cmd20Fields
                | Rule::Cmd8Rsvd
                | Rule::PerstClk
                | Rule::PcieSdClk
                | Rule::Cmd22Arg
                | Rule::Cmd22Missing
                | Rule::Cmd22Order
                | Rule::ExtRsvd
                | Rule::ExtIoFno
                | Rule::ExtPage
                | Rule::ExtMask
                | Rule::QNeedsCache
        )
    }
}
