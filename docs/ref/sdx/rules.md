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
