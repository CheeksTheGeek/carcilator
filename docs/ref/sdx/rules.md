<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# sdx rule catalogue

Generated from `sdx::Rule` by `crates/sdx/tests/catalogue.rs` (`SDX_WRITE_CATALOGUE=1`); the test fails if this file and the enum disagree.
`PD` = SD Physical Layer Simplified Specification 9.10; `since` = the Physical Layer revision that introduced the rule (`sdx::rev`); `side` = whose behaviour the rule checks. [README.md](README.md) lists every `defined here` choice.

## Physical Layer 9.10: SDUC (over 2 TB)

| ID | Name | Source | since | side | Rule |
|----|------|--------|-------|------|------|
| SDX-U1 | AcmdSducReady | PD 4.20.2, Figure 4-75 | 7.10 | card | an SDUC card completes ACMD41 (busy bit 1, CO2T = 1) only for a host that sent HCS = 1 and HO2T = 1 |
| SDX-U2 | Co2tCcs | PD 4.20.2, Figure 4-75 (CCS/CO2T = 01b is not used) | 7.10 | card | a completed ACMD41 response with CO2T = 1 also has CCS = 1 |
| SDX-U3 | Ho2tHcs | PD 4.20.2, Figure 4-75 (HCS/HO2T = 01b is not used) | 7.10 | host | a host does not send ACMD41 with HO2T = 1 and HCS = 0 |
| SDX-U4 | Cmd22Arg | PD 4.20.3, Figure 4-76 | 7.10 | host | the argument of CMD22 is the 6-bit address extension in bits 5:0, bits 31:6 are zero |
| SDX-U5 | Cmd22Busy | PD 4.20.3 (the response type of CMD22 is R1, no busy is indicated) | 7.10 | card | the card does not signal busy on DAT0 after the response to CMD22 |
| SDX-U6 | Cmd22Missing | PD 4.20.3 (CMD22 shall always precede a memory read/write command) | 7.10 | host | a host sends CMD22 before every CMD17, CMD18, CMD24, CMD25, CMD32, CMD33 and CMD20 (Set Free AU) to an SDUC card |
| SDX-U7 | Cmd22Order | PD 4.20.3 (CMD23 shall precede CMD22) | 7.10 | host | a host does not send CMD23 between CMD22 and the memory command it extends |
| SDX-U8 | AddrErrAfter22 | PD 4.20.3 | 7.10 | card | after CMD22 a command other than CMD12, CMD13, CMD17, CMD18, CMD20, CMD23, CMD24, CMD25, CMD32, CMD33 is answered with ADDRESS_ERROR in R1 |
| SDX-U9 | Acmd22Block | PD 4.20.4.1, Figure 4-79 | 7.10 | card | ACMD22 of an SDUC card returns one data block of 64 bits and a valid CRC16 |
| SDX-U10 | Acmd23Sduc | PD 4.20.4.2 | 7.10 | card | an SDUC card either gives no response to ACMD23 (ILLEGAL_COMMAND in the next R1) or answers with no error bit set |
| SDX-U11 | Cmd12Tran | PD 4.20.6, Table 4-77 | 7.10 | card | an SDUC card accepts CMD12 in the transfer state and answers with R1 (state tran) |
| SDX-U12 | CsdV3 | PD 4.20.1 (2), 5.3.4 (CSD Version 3.0) | 7.10 | card | the CSD of an SDUC card has CSD_STRUCTURE = 2 and a valid CRC7 |
| SDX-U13 | OutOfRange | PD 4.20.3, Table 4-42 OUT_OF_RANGE | 7.10 | card | a memory command whose 38-bit address is beyond the capacity is answered with OUT_OF_RANGE in its R1 or in the R1 of the next command, and moves no data |

## Physical Layer 9.10: extension registers (CMD48 / CMD49 / CMD58 / CMD59)

| ID | Name | Source | since | side | Rule |
|----|------|--------|-------|------|------|
| SDX-E1 | ExtRsvd | PD 5.7.2.1, Figure 5-4 | 4.10 | host | bit 26 of the CMD48 argument is zero |
| SDX-E2 | ExtIoFno | PD 5.7.2.1, Figure 5-4 (I/O space: FNO is 3 bits, bit 35 = 0) | 4.10 | host | with MIO = 1 argument bit 27 (frame bit 35) of CMD48 / CMD49 / CMD58 / CMD59 is zero (the FNO of the I/O space is bits 38:36) |
| SDX-E3 | ExtPage | PD 5.7.1, 5.7.2.1, 5.7.2.2 (CMD48/49 cannot access data across a page boundary) | 4.10 | host | the page offset (ADDR[8:0]) plus LEN plus 1 of a CMD48 / CMD49 register access does not exceed 512 |
| SDX-E4 | ExtMask | PD 5.7.2.2, Figure 5-7 (MW = 1: the mask is bits 15:8, the length is fixed to 1) | 4.10 | host | a CMD49 with MW = 1 has bit 16 of the argument zero |
| SDX-E5 | ExtReadTime | PD 5.7.2.1, 5.7.2.3 (3) | 4.10 | card | the data of CMD48 starts within 1 second of the end bit of the command |
| SDX-E6 | ExtWriteBusy | PD 5.7.2.2, 5.7.2.3 (3) | 4.10 | card | the busy period of CMD49 is at most 1 second |

## Physical Layer 9.10: command queue

| ID | Name | Source | since | side | Rule |
|----|------|--------|-------|------|------|
| SDX-Q1 | Q44Invalid | PD 4.19.5, Table 4.19.9-1 | 6.00 | card | a CMD44 with a task ID that is already queued, larger than the queue depth, or with zero blocks gets no response |
| SDX-Q2 | Q45NotImmediate | PD 4.19.5, Table 4.19.9-1 | 6.00 | card | a CMD45 that does not immediately follow a valid CMD44 gets no response |
| SDX-Q3 | Q4647Invalid | PD 4.19.7, Table 4.19.9-1 | 6.00 | card | a CMD46 / CMD47 for a task that is not queued, has the other data direction, is not ready (voluntary mode) or is out of order (sequential mode) gets no response |
| SDX-Q4 | QDisabled | PD 4.19.1, 4.19.2, Table 4-74 | 6.00 | card | with command queue disabled the class 1 commands CMD43 .. CMD47 get no response |
| SDX-Q5 | QEnabledIllegal | PD 4.19.2, Table 4-74 | 6.00 | card | with command queue enabled a command outside the list of Table 4-74 gets no response |
| SDX-Q6 | QState | PD 4.19.3, 4.19.4, Tables 4-75 and 4.19.4-1 | 6.00 | card | in command queue mode CURRENT_STATE of R1 is CQ tran (4) when idle, Rdt (5) during a task read, Wdt (6) during a task write and Bsy (7) while busy |
| SDX-Q7 | QReady | PD 4.19.6 | 6.00 | card | at least one task is ready (task status) within 250 ms of the R1 of a successful task submission |
| SDX-Q8 | QReadStart | PD 4.19.7 | 6.00 | card | the data of CMD46 starts within 100 ms of the R1 |
| SDX-Q9 | QWriteBusy | PD 4.19.7 | 6.00 | card | the busy time per block of a CMD47 write is at most 250 ms (500 ms for SDXC and SDUC) |
| SDX-Q10 | QAbortOp | PD 4.19.8, Table 4.19.9-1 | 6.00 | card | CMD43 with an operation code other than 0001b / 0010b sets ERROR in R1; with an empty queue or an unknown task ID it sets no error |
| SDX-Q11 | QNeedsCache | PD 4.19.1 (Cache Feature should be enabled before enabling Command Queue) | 6.00 | host | a host does not enable command queue while the cache is disabled |

## Physical Layer 9.10: speed classes (CMD20, SD Status)

| ID | Name | Source | since | side | Rule |
|----|------|--------|-------|------|------|
| SDX-V1 | Cmd20Fields | PD 4.13.4.7.1, Figure 4-62 | 5.10 | host | CMD20 with VSC = 1 has bits 23:22 zero and a defined SCC value (0000b, 0001b, 0100b .. 1000b) |
| SDX-V2 | Cmd20Busy | PD 4.13.4.7.2.3, 4.13.4.7.7.3, 4.13.4.7.8.3 | 5.10 | card | the busy of CMD20 is at most 1 s for Start Recording, 250 ms for Set Free AU and 50 ms for Release DIR |
| SDX-V3 | SdStatus | PD 4.10.2 (Table 4.10.2-1: DAT_BUS_WIDTH, SPEED_CLASS) | 5.10 | card | the SD Status block (ACMD13) reports DAT_BUS_WIDTH as the selected bus width (00b / 10b) and a SPEED_CLASS code of at most 04h |

## Physical Layer 9.10: SD Express

| ID | Name | Source | since | side | Rule |
|----|------|--------|-------|------|------|
| SDX-X1 | Cmd8Rsvd | PD 4.3.13, Table 4-18 | 7.10 | host | the reserved bits 31:14 of the CMD8 argument are zero |
| SDX-X2 | Cmd8Echo | PD 4.3.13 | 7.10 | card | the R7 response to CMD8 echoes the voltage supplied and the check pattern (argument bits 11:0) |
| SDX-X3 | PvCrl | PD 3.7, Table 3-13 TPVCRL, Figure 3-25 | 7.10 | card | the card asserts CLKREQ# within TPVCRL = 1 ms of power valid on VDD2 / VDD3 |
| SDX-X4 | PerstClk | PD 3.7, Table 3-13 TPERST-CLK | 7.10 | host | PERST# is de-asserted at least TPERST-CLK = 100 us after REFCLK is stable |
| SDX-X5 | PcieSdClk | PD 3.7 (SD CLK shall only be provided when the host is entering SD mode) | 7.10 | host | the host provides no SD CLK while the interface is in PCIe mode |
| SDX-X6 | PcieDrive | PD 3.6 (an SD Express card shall not drive unused lines of the SD interface in PCIe mode) | 7.10 | card | the card does not drive CMD, DAT0 and DAT1 while the interface is in PCIe mode |

## Physical Layer 9.10: performance enhancement (cache)

| ID | Name | Source | since | side | Rule |
|----|------|--------|-------|------|------|
| SDX-P1 | FlushTime | PD 5.8.2.2, Table 5-30 byte 261 | 6.00 | card | the card clears Flush Cache within 1 second of it being set |
| SDX-P2 | CfgReadback | PD 5.8.2.2, Table 5-30 bytes 260 and 262 (R/W) | 6.00 | card | a read of the Cache Enable or Enable CQ bit returns the value last written when the feature is supported |

## SDIO 3.00

| ID | Name | Source | since | side | Rule |
|----|------|--------|-------|------|------|
| SDX-S1 | CccrVersions | SDIO 6.9, Table 6-1 (00h, 01h) and the version code tables | 4.10 | card | the CCCR/FBR format version reads at most 03h, the SDIO revision at most 04h and the SD format version at most 03h with bits 7:4 of 01h zero |
| SDX-S2 | RfuReadZero | SDIO 6.9 (RFU bits are read-only and return 0; bits of functions that do not exist read 0), Table 6-1 | 4.10 | card | the reserved bits of a CCCR register and the bits of IOE, IOR, IEN and INT for functions the card does not have read as 0 |
| SDX-S3 | ResetZero | SDIO 6.9 (all writable bits are set to 0 after power-up or reset), 06h RES | 4.10 | card | after the I/O card reset (CCCR 06h RES) the I/O enable and interrupt enable registers read 0 |
| SDX-S4 | IorTimeout | SDIO 6.9 03h IORx, 16.7.4 TPLFE_ENABLE_TIMEOUT_VAL (10 ms steps) | 4.10 | card | IORx is set within TPLFE_ENABLE_TIMEOUT_VAL x 10 ms after IOEx was set |
| SDX-S5 | IntEnable | SDIO 6.3 (an interrupt is signalled only if the function's enable and the master enable are set) | 4.10 | card | the card signals an interrupt on DAT1 only while IENM and an IENx are set |
| SDX-S6 | IntHeld | SDIO 6.3 (level sensitive: the function shall not release the interrupt until the cause is removed or commanded by the host) | 4.10 | card | an interrupt on DAT1 is not released before the host accessed a function or the enable registers |
| SDX-S7 | IntClear | SDIO 6.3, 8.1.7 (the card removes the interrupt after the cause is cleared), 16 clocks defined here | 4.10 | card | DAT1 is released within 16 clocks of a read of INTx that shows no interrupt pending |
| SDX-S8 | AccessTime | SDIO 6.2 (register read and write transfers complete in less than one second) | 4.10 | card | the read data of CMD53 starts, and the busy of a CMD53 write ends, within 1 second |
| SDX-S9 | R5Flags | SDIO 5.2.1, Figure 5-2, Table 5-1 | 4.10 | card | an R5 has the 16 stuff bits and the RFU flag bit 2 clear; for CMD53 the data field is 00h |
| SDX-S10 | R5Raw | SDIO 5.2.1 (a write without RAW returns the data of the command) | 4.10 | card | the R5 of a CMD52 write with RAW = 0 returns the byte that was written |
| SDX-S11 | FnError | SDIO 5.2.1, Table 5-1 FUNCTION_NUMBER | 4.10 | card | a CMD52 / CMD53 to a function number above the number of functions sets FUNCTION_NUMBER in R5 |
| SDX-S12 | R4Fields | SDIO 3.3, Figure 3-5, Table 3-1 | 4.10 | card | R4 has its stuff bits and the reserved I/O OCR bits 7:0 clear, and C stays set once it was set until the next reset |
| SDX-S13 | Cmd5Fields | SDIO 3.2, Figure 3-4 | 4.10 | host | the stuff bits (31:25) of CMD5 are zero |
| SDX-S14 | Cmd52Fields | SDIO 5.1, Figure 5-1 | 4.10 | host | CMD52 has bits 26 and 8 clear, and the write data field clear for a read |
| SDX-S15 | Cmd53Block | SDIO 5.3, 6.13, Table 6-2 SMB | 4.10 | host | CMD53 in block mode is sent only to a card with SMB set and after the block size of the function was written (non-zero) |
| SDX-S16 | CisChain | SDIO 16.2 (tuple chain, link field, FFh terminators, 257-byte limit), 6.11 (CIS space of function 0) | 4.10 | card | the tuple chain of a CIS lies inside the CIS space (001000h - 017FFFh), each tuple's link stays inside it and the chain ends with CISTPL_END or a link of FFh |
| SDX-S17 | CisTuples | SDIO 16.5 Table 16-2, 16.6, 16.7.1 - 16.7.4 | 4.10 | card | the common CIS has CISTPL_MANFID, CISTPL_FUNCID (0Ch) and CISTPL_FUNCE type 00h; every function CIS has CISTPL_FUNCID (0Ch) immediately followed by CISTPL_FUNCE type 01h; the maximum block sizes are not zero |
| SDX-S18 | SuspendHalt | SDIO 6.9 0Ch BR / BS, 6.4 | 4.10 | card | after the card reports a function suspended (BS and BR clear) no data block of that transfer starts |
| SDX-S19 | Fn0Suspend | SDIO 6.9 0Ch BS (an access to the CIA cannot be suspended: BS stays 1) | 4.10 | card | a bus release request for a transfer of function 0 leaves BS set |
| SDX-S20 | AbortHalt | SDIO 6.9 06h ASx (the addressed function returns to the CMD state, pending data transfer is halted) | 4.10 | card | no data block starts after the response to an I/O abort (CCCR 06h ASx) of the function that transfers |

## SDIO 3.00 in SPI mode

| ID | Name | Source | since | side | Rule |
|----|------|--------|-------|------|------|
| SDX-I1 | SpiEntry | SDIO 4.2.1, 3.1 Figure 3-3 (CMD0 with CS low selects SPI mode); PD 7.2.1 | 4.10 | card | CMD0 sent with CS low is answered with the SPI R1 of the idle state (01h) |
| SDX-I2 | SpiR1Format | SDIO 3.3 Figure 3-7, 5.2.2 Figure 5-3 (modified R1) | 4.10 | card | the modified R1 byte has its start bit (bit 7) and its RFU bits 1 and 5 clear |
| SDX-I3 | SpiNcr | PD 7.3.2; NCR 0 .. 8 bytes defined here as periph::sd SDP-R2 (PD 7.5 timing diagrams are removed in the Simplified Specification) | 4.10 | card | the R1 of a command starts within 8 bytes of the end of the command |
| SDX-I4 | SpiR4 | SDIO 3.3 Figure 3-6 (R4 in SPI mode) | 4.10 | card | the stuff bits (26:24) of the 32 bits after the R1 of CMD5 are zero |
| SDX-I5 | SpiR5 | SDIO 5.2.2 Figure 5-3, 5.2.1 (RAW = 0 returns the byte written), 5.3 (the CMD53 data field reads 00h) | 4.10 | card | the byte after the R1 of a CMD52 write without RAW is the byte written and after the R1 of a CMD53 it is 00h |
| SDX-I6 | SpiIllegal | SDIO 4.10.2 - 4.10.8 (an I/O only card in SPI mode answers an unsupported command with the invalid command response), Table C-2 | 4.10 | card | a command outside CMD0 / CMD5 / CMD52 / CMD53 / CMD59 is answered with the illegal command bit of R1 and those commands are not |
| SDX-I7 | SpiFnError | SDIO 3.3 Figure 3-7 and 5.2.2 Figure 5-3 (function number error) | 4.10 | card | CMD52 / CMD53 to a function number above the number of functions sets bit 4 of R1 and to an existing function does not |
| SDX-I8 | SpiData | PD 7.2.3, 7.2.4, 7.3.3.1, 7.3.3.2 | 4.10 | card | a read block is the start block token FEh, the data and a valid CRC16; the data response token of a written block is xxx0sss1 with status 010 (accepted) |
| SDX-I9 | SpiIrq | SDIO 8.1.1 (not selected: no interrupt unless SCSI and ECSI), 6.9 07h | 4.10 | card | pin 8 is low only while an interrupt is pending and the card is selected, or while it is not selected with SCSI and ECSI set |
| SDX-I10 | SpiCrc | SDIO 4.10.8 Note 1, 3.4.5 (CMD59); PD 7.2.8 | 4.10 | card | with CRC on (CMD59) a command with a bad CRC7 is answered with the com CRC error bit and a good one without it |

## UHS-II 1.02 link

| ID | Name | Source | since | side | Rule |
|----|------|--------|-------|------|------|
| SDX-L1 | HeaderFields | UHS2 5.2.3 (Figure 5-2, Table 5-3), 6.2.2.8 | 4.10 | host | a packet header has a defined packet type (CCMD 000b, DCMD 001b, RES 010b, DATA 011b, MSG 111b), the reserved bit clear and NP = 1 in a MSG |
| SDX-L2 | Broadcast | UHS2 5.2.3 (broadcast packets are applicable only for CCMD), 6.2.2.3 | 4.10 | host | a packet with SID = DID is a CCMD |
| SDX-L3 | MsgFormat | UHS2 5.2.4.1, Table 5-4, 5.2.4.2, Tables 5-5 and 5-6 | 4.10 | card | a MSG is 4 bytes with CTG = LMSG (000b), IDX FCREQ (0), FCRDY (1) or STAT (2), and the reserved bits of the index and code bytes clear |
| SDX-L4 | MsgDup | UHS2 5.2.4.3 | 4.10 | card | every MSG is sent twice with the same content and no gap between the two packets |
| SDX-L5 | CcmdLen | UHS2 6.2.2.2, Table 6-2 | 4.10 | host | a write CCMD carries a payload of the length PLEN gives (0, 4, 8 or 16 bytes), a read CCMD none, and the reserved bit is clear |
| SDX-L6 | ResFormat | UHS2 6.2.2.5 | 4.10 | card | a RES (NACK = 0) echoes bits 6:0 of byte 2 and byte 3 of its CCMD and carries the PLEN payload of a read CCMD (and none for a write) |
| SDX-L7 | NackEcode | UHS2 6.2.2.6, Table 6-4 | 4.10 | card | a RES (NACK = 1) is 4 bytes with ECODE COND_ERR (001b), ARG_ERR (010b) or GEN_ERR (011b) and the reserved bits clear |
| SDX-L8 | FrameCrc | UHS2 5.2.1, 6.2.2 (all TLPs are added CRC16 in the Link Layer); polynomial defined here | 4.10 | host | every framed packet carries a valid CRC16 |
| SDX-L9 | Framing | UHS2 5.2.1, 5.2.6 (packets are framed with SOP and EOP) | 4.10 | host | only data symbols lie between SOP and EOP and a frame holds at least a header and its CRC16 |
| SDX-L10 | EnumNodeId | UHS2 5.2.3 (Node ID 15 after power cycle or FULL_RESET), 6.2.7 | 4.10 | card | a Device answers with SID 15 before ENUMERATE and with the first node ID of the ENUMERATE command after it |
| SDX-L11 | DormantQuiet | UHS2 6.2.4, 5.2.8.1 (the Lanes go through STB.H to EIDL) | 4.10 | card | after a GO_DORMANT_STATE is accepted the Device sends STB.H and then no symbol until the link is woken up |
| SDX-L12 | EidlLength | UHS2 4.7 (Time A: EIDL Length 200 us min.) | 4.10 | host | a Lane stays in EIDL at least 200 us before the wakeup STB.L |
| SDX-L13 | DataFlow | UHS2 5.2.4.1 (FCREQ / FCRDY), 5.2.4.2 | 4.10 | host | a DATA packet is sent only after the receiver of the DATA has sent FCRDY |
| SDX-L14 | CmdPlen | UHS2 6.2.12, Table 6-20 (PLEN column) | 4.10 | host | a native command CCMD (CMD_REG write) has the PLEN of its Table 6-20 row: 00b for FULL_RESET and TRANS_ABORT, 01b (4 bytes) for GO_DORMANT_STATE, DEVICE_INIT and ENUMERATE |
| SDX-L15 | CmdCategory | UHS2 6.2.12, Table 6-20 (CMD category column) | 4.10 | host | DEVICE_INIT and ENUMERATE are broadcast CCMDs (DID = SID) and TRANS_ABORT is a P2P CCMD (DID != SID) |
| SDX-L16 | RoRegWrite | UHS2 6.2.9.2 (P2P CCMD write to an RO / HwInit register: RES with NACK = 0, the bit value is not changed), Table 6-6 | 4.10 | card | a CCMD write to a Capabilities or Preset register is answered with RES (NACK = 0) and a later read returns the value read before |
| SDX-L17 | InitState | UHS2 6.2.6 (DEVICE_INIT is accepted only in Config state), 5.2.9 Figure 5-15, 6.2.9.2.4 Config Completion (Config -> Active) | 4.10 | card | DEVICE_INIT is answered with RES (NACK = 0) in the Config state and with a NACK once Config Completion has moved the Device to Active |

## SD Host Controller

`HC since` = the SD Host Controller Specification revision that introduced the rule (`sdx::sdhci::v4::rule_since`; 3.00 = defined by 3.00 or an older revision).

| ID | Name | Source | HC since | side | Rule |
|----|------|--------|----------|------|------|
| SDX-H1 | CmdInhibit | SDHC 3.00 2.2.6 (the Host Driver shall check Command Inhibit (DAT) and Command Inhibit (CMD) before writing the Command register), 2.2.9 | 3.00 | host | the Command register is written only while Command Inhibit (CMD) in Present State is 0 |
| SDX-H2 | AdmaValid | SDHC 3.00 1.13.4 (Valid = 0 generates ADMA Error Interrupt and stops ADMA) | 3.00 | card | a descriptor line with Valid = 0 raises the ADMA Error interrupt (Error Interrupt Status bit 9) and stops the transfer |
| SDX-H3 | AdmaLen | SDHC 3.00 1.13.3 (total length of the descriptor table is a multiple of the block size; equal to block size x block count when Block Count Enable is set) | 3.00 | host | the Tran lines of a descriptor table add up to block size x block count |
| SDX-H4 | AdmaAlign | SDHC 3.00 1.13.3, 1.13.4 (the minimum unit of address is 4 bytes; the address of a 32-bit descriptor line is on a 32-bit boundary) | 3.00 | host | the address of a Tran or Link descriptor line has its lower two bits clear |
| SDX-H5 | HcIntClear | SDHC 3.00 2.2.17 / 2.2.18 (status bits are RW1C: written 1 clears, written 0 leaves) | 3.00 | card | writing the Normal / Error Interrupt Status register clears exactly the bits written as 1 |
| SDX-H6 | ResetSelf | SDHC 3.00 2.2.16, Table 2-22 (the Host Controller resets the Software Reset bits when the reset is done) | 3.00 | card | the Software Reset bits read 0 within 10 microseconds of the write |
| SDX-H7 | ClockStable | SDHC 3.00 2.2.14 (the Host Driver shall wait to set SD Clock Enable until Internal Clock Stable is 1) | 3.00 | host | SD Clock Enable is set only while Internal Clock Stable reads 1 |
| SDX-H8 | InhibitClear | SDHC 3.00 2.2.9, Figures 2-11 to 2-13 (Command Inhibit (CMD) timing) | 3.00 | card | Command Inhibit (CMD) reads 0 when Command Complete is set |
| SDX-H9 | BufWrEnable | SDHC 3.00 1.7.1 (3), 2.2.9 bit 10 (Buffer Write Enable: data can be written to the buffer only while it is 1) | 3.00 | host | the Buffer Data Port is written only while Buffer Write Enable in Present State is 1 (after Buffer Write Ready) |
| SDX-H10 | BufWrReady | SDHC 3.00 2.2.9 bit 10 (neither Buffer Write Enable nor Buffer Write Ready after the last block data is written) | 3.00 | card | Buffer Write Enable and the Buffer Write Ready interrupt are not set once the last block of a PIO write was written |
| SDX-H11 | BufWrFull | SDHC 3.00 1.7.1 (3), 2.2.9 bit 10 (a change from 1 to 0 occurs when all the block data is written to the buffer) | 3.00 | card | Buffer Write Enable reads 0 once a full block (block size bytes) was written to the Buffer Data Port |
| SDX-H12 | Auto23Use | SDHC 3.00 2.2.5 Auto CMD Enable (2) (only when CMD18 or CMD25 is issued; if DMA is used, it shall be ADMA) | 3.00 | host | a host sets Auto CMD23 Enable only for CMD18 / CMD25 and, with DMA, only with ADMA |
| SDX-H13 | AutoCmdRsvd | SDHC 3.00 2.2.5 Auto CMD Enable (11b is reserved in 3.00; defined as Auto CMD Auto Select from 4.10) | 3.00 | host | a host does not write 11b to the Auto CMD Enable field of a Version 3.00 controller |
| SDX-H14 | Auto23Arg | SDHC 3.00 2.2.1 (2), 2.2.5 Auto CMD Enable (2) (CMD23 first, its argument is the Argument 2 register) | 3.00 | card | an Auto CMD23 puts CMD23 on the SD bus before the command of the Command register and its 32-bit argument is the Argument 2 register |
| SDX-H15 | Auto23Inhibit | SDHC 3.00 2.2.9 Command Inhibit (CMD), 2.2.17 bit 0 (not cleared / not generated by the response of CMD23) | 3.00 | card | the response of CMD23 neither clears Command Inhibit (CMD) nor sets Command Complete: they follow the response of the main command |
| SDX-H16 | AutoRespReg | SDHC 3.00 2.2.7 Table 2-12 (Auto CMD12 / Auto CMD23 response in REP[127:96], the command response in REP[31:0], unmodified bits preserved) | 3.00 | card | the response of CMD23 (or Auto CMD12) is stored in REP[127:96] and the response of the main command in REP[31:0] |
| SDX-H17 | Auto23Issue | SDHC 3.00 2.2.5 Auto CMD Enable (2) (if response errors of CMD23 are detected, the second command is not issued) | 3.00 | card | no command is put on the SD bus after a CMD23 whose response had an error |
| SDX-H18 | Auto23Err | SDHC 3.00 2.2.18 bit 8, 2.2.23 (Auto CMD Timeout Error: no response within 64 SDCLK cycles; D00 and D07 are 0 for Auto CMD23) | 3.00 | card | a CMD23 response error sets Auto CMD Error in the Error Interrupt Status and exactly its bit (timeout D01 / CRC D02 / index D04) in the Auto CMD Error Status register; a missing response is a timeout exactly when it is later than 64 SDCLK cycles after the command |
| SDX-H19 | A64Cap | SDHC 4.20 2.2.25 bit 13, 2.2.26 bit 27 (64-bit Addressing is set only when 64-bit System Address Support for V4 is 1) | 4.00 | host | a host sets 64-bit Addressing in Host Control 2 only when the Capabilities register says the controller supports 64-bit system addressing of Version 4 mode |
| SDX-H20 | DmaSel01 | SDHC 4.20 2.2.11 bits 4-3 (2) (01b is "Not Used", a new assignment is not allowed) | 4.00 | host | a host in Version 4 mode does not write DMA Select = 01b |
| SDX-H21 | Ver410Feat | SDHC 4.20 2.2.25 bits 11 / 10, 2.2.5 Auto CMD Enable (3), 2.2.3, 1.13.3.1 (added in 4.10); 2.3.16 Table 2-63 | 4.10 | host | a host uses a field added in 4.10 (ADMA2 Length Mode, CMD23 Enable, Auto CMD Auto Select, the 32-bit Block Count, ADMA3) only on a controller whose Host Controller Version register reads 04h or more |
| SDX-H22 | A3Select | SDHC 4.20 1.13.4.1 Figure 1-14 / 2.2.11 (2) / 2.2.26 bit 59 | 4.10 | host | a host starts ADMA3 (write to the ADMA3 Integrated Descriptor Address register) only with Host Version 4 Enable = 1, DMA Select = 11b and ADMA3 Support = 1 |
| SDX-H23 | A3Infinite | SDHC 4.20 1.13.4.2 (1) | 4.10 | host | a Command Descriptor does not set Block Count Enable = 0 for a multiple block transfer (infinite transfer) |
| SDX-H24 | A3Count | SDHC 4.20 1.13.4.2 (2) | 4.10 | host | a Command Descriptor of ADMA3 has the 16-bit Block Count = 0000h and a non-zero 32-bit Block Count for a multiple block transfer |
| SDX-H25 | A3NoData | SDHC 4.20 1.13.4.2 (3) | 4.10 | host | a Command Descriptor with Data Present Select = 1 has a non-zero Block Size |
| SDX-H26 | A3AutoSel | SDHC 4.20 1.13.4.2 (4), 2.2.5 Auto CMD Enable | 4.10 | host | a Command Descriptor of a multiple block memory command (CMD18 / CMD25) uses Auto CMD Auto Select (11b), every other Command Descriptor uses Auto Command Disabled (00b) |
| SDX-H27 | A3RespChk | SDHC 4.20 1.13.4.4 | 4.10 | host | a Command Descriptor sets Response Interrupt Disable = 1, Response Error Check Enable = 1 and Response Type R1 / R5 = 0 for a memory command (1 for CMD52 / CMD53) |
| SDX-H28 | A3Last | SDHC 4.20 1.13.4.1 Table 1-15 ST3_SREG (b) (prior to 4.20 the last Command Descriptor shall be an SD command with data transfer) | 4.10 | host | on a controller older than 4.20 the last Command Descriptor of an Integrated Descriptor list has Data Present Select = 1 |
| SDX-H29 | V4Sdma | SDHC 4.20 2.2.1 (2), 2.2.31 (1) | 4.00 | card | in Version 4 mode SDMA reads and writes the system address held in the 64-bit ADMA System Address register, offset 000h is the 32-bit Block Count |
| SDX-H30 | V4BlkCnt | SDHC 4.20 1.15.1, 2.2.3 | 4.10 | card | the 16-bit Block Count (007h-006h) is used when Host Version 4 Enable = 0 or it is non-zero, the 32-bit Block Count (003h-000h) when Host Version 4 Enable = 1 and the 16-bit Block Count is 0000h |
| SDX-H31 | V4Desc128 | SDHC 4.20 1.13.2, 1.13.3.1 Figure 1-11, Host Control 2 bit 12 (3) / bit 13 | 4.00 | card | in Version 4 mode with 64-bit Addressing = 1 ADMA descriptor lines are 128 bits with the address in bits 95:32; with 64-bit Addressing = 0 they are 64 bits |
| SDX-H32 | V4Len26 | SDHC 4.20 1.13.3.1 Tables 1-12 / 1-13 | 4.10 | card | with ADMA2 Length Mode = 1 the length of a descriptor line is the 26-bit value {bits 15:6, bits 31:16} (0 = 64 MB), with 0 the 16-bit value of bits 31:16 (0 = 64 KB) |
| SDX-H33 | AutoSelect | SDHC 4.20 2.2.5 Auto CMD Enable (3), 2.2.25 bit 11 | 4.10 | card | Auto CMD Auto Select (11b) issues Auto CMD23 when CMD23 Enable = 1 and Auto CMD12 when CMD23 Enable = 0 |
| SDX-H34 | V4Auto12 | SDHC 4.20 2.2.5 Auto CMD Enable (1) | 4.10 | card | with Host Version 4 Enable = 1 Auto CMD12 is issued when the 16-bit or the 32-bit Block Count has expired |
| SDX-H35 | A3Trigger | SDHC 4.20 1.13.4.3, 2.2.33, Figure 1-14 | 4.10 | card | ADMA3 starts with the write to offset 07Bh in 32-bit addressing mode and to offset 07Fh in 64-bit addressing mode, not before |
| SDX-H36 | A3CmdWrite | SDHC 4.20 1.13.4.2 Figure 1-15 | 4.10 | card | the four lines of a Command Descriptor are written to offsets 003h-000h, 007h-004h, 00Bh-008h and 00Fh-00Ch and the SD command put on the bus has the index and argument of the descriptor |
| SDX-H37 | A3Adma2Addr | SDHC 4.20 1.13.4.1 Table 1-15 ST3_ADMA2, 1.13.4.2 | 4.10 | card | when ADMA3 starts the ADMA2 data transfer of a command, the ADMA System Address register points at the ADMA2 Descriptor placed right after its Command Descriptor |
| SDX-H38 | A3Valid | SDHC 4.20 1.13.2 (Valid), 1.13.3.4, 2.2.30 | 4.10 | card | an Integrated or Command Descriptor line with Valid = 0 raises the ADMA Error interrupt (ADMA Error State ST_FDS) and stops ADMA3 |
| SDX-H39 | A3Complete | SDHC 4.20 1.13.4.1 Table 1-15 ST3_STOP | 4.10 | card | Transfer Complete is raised once, on the transition to ST3_STOP after the last descriptor pair, not between pairs |
| SDX-H40 | A3Cdend | SDHC 4.20 1.13.4.1 Table 1-15 ST3_SREG (a) | 4.20 | card | from Host Controller Version 4.20 a Command Descriptor with CDEnd = 1 and no data transfer that is the last of the Integrated Descriptor list ends ADMA3 (ST3_STOP, Transfer Complete) |
| SDX-H41 | RespIntDis | SDHC 4.20 2.2.5 bit 8, 2.2.18 bit 0 | 4.00 | card | with Response Interrupt Disable = 1 no Command Complete is raised, whatever the signal enables |
| SDX-H42 | RespErr | SDHC 4.20 2.2.5 bits 7 / 6, 1.13.4.4, 1.17.3 | 4.00 | card | with Response Error Check Enable = 1 an error bit in the R1 (31, 30, 29, 26, 25, 23, 21, 20, 19) or R5 (COM_CRC_ERROR, ERROR, FUNCTION_NUMBER, OUT_OF_RANGE) of the response sets Response Error (Error Interrupt Status bit 11) and stops ADMA3 |
| SDX-H43 | InhibitHold | SDHC 4.20 1.17.1, 2.2.9 Command Inhibit (CMD), 2.2.17 bit 1 (added in 4.10) | 4.10 | card | Command Inhibit (CMD) stays 1 while a response error status is set or a command was not issued by an error, until Software Reset For CMD Line |
| SDX-H44 | SubCmd | SDHC 4.20 2.2.6 bit 2, 1.17.2, 2.2.9 bit 28 (added in 4.10) | 4.10 | card | Sub Command Status in Present State reads the Sub Command Flag of the last write to the Command register |
