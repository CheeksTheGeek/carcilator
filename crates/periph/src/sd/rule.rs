// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The SD bus protocol checker rules. `SD-*` rules apply to the SD bus mode, `SDP-*` rules to the SPI mode. The source of every
//! rule is a section of the SanDisk Secure Digital Card Product Manual rev. 1.9 ("SD-PM") or "defined here"
//! (`docs/ref/sd/README.md` gives the reasoning). `docs/ref/sd/rules.md` is generated from this table.

crate::rule_enum! {
    /// One checker rule.
    pub enum Rule {
        // ---------------------------------------------------------------- SD bus mode: command framing (host)
        CmdTxBit => ("SD-C1", "SD-PM 4.1 Figure 4-4", "the transmitter bit of a host command is 1"),
        CmdEndBit => ("SD-C2", "SD-PM 4.1 Figure 4-4, 4.8.2", "the end bit of a host command is 1"),
        CmdCrc7 => ("SD-C3", "SD-PM 4.6 (CRC7), 4.8.2", "the CRC7 of a host command matches its 40 content bits"),
        Ncc => ("SD-C4", "SD-PM Table 4-17 NCC (8), Figure 4-15", "a command that has no response is followed by the next command after at least NCC = 8 clocks"),
        Nrc => ("SD-C5", "SD-PM Table 4-17 NRC (8), Figure 4-14", "the next command starts at least NRC = 8 clocks after the end bit of a response"),
        PowerUpClocks => ("SD-C6", "SD-PM 4.3.1", "at least 74 clock cycles precede the first command after power-up"),
        // ---------------------------------------------------------------- SD bus mode: responses (card)
        RespTxBit => ("SD-R1", "SD-PM 4.10, Tables 4-12 to 4-15", "the transmission bit of a card response is 0"),
        RespEndBit => ("SD-R2", "SD-PM 4.10", "the end bit of a card response is 1"),
        RespCrc7 => ("SD-R3", "SD-PM 4.10, 4.6", "the CRC7 of an R1 or R6 response matches its content; an R2 response carries a valid CRC7 in the CID or CSD (bits 7:1)"),
        RespIndex => ("SD-R4", "SD-PM 4.10 (Tables 4-12 to 4-15)", "an R1 or R6 response carries the index of the command it answers; an R2 or R3 response carries the reserved index field 111111"),
        R3Fixed => ("SD-R5", "SD-PM 4.10 Table 4-14", "the CRC field of an R3 response is 1111111 (no CRC is computed)"),
        Ncr => ("SD-R6", "SD-PM Table 4-17 NCR (2 to 64), NID (5), 4.11.1", "a response starts NCR = 2 to 64 clocks after the end bit of its command; the response of CMD2 and ACMD41 exactly NID = 5 clocks after"),
        RespToNoRespCmd => ("SD-R7", "SD-PM Table 4-3 (CMD0, CMD4, CMD15 have no response)", "the card does not answer a command of response type none"),
        MissingResponse => ("SD-R8", "SD-PM 4.8.4, 4.11.1", "a command that is legal in the card's state and addressed to it is answered within NCR max = 64 clocks"),
        RespToIllegal => ("SD-R9", "SD-PM 4.7.1, Table 4-11", "a command that is not legal in the card's state (a - entry of Table 4-11), or not defined, gets no response"),
        RespToBadCrc => ("SD-R10", "SD-PM 4.7.1", "a command whose CRC7 failed gets no response"),
        // ---------------------------------------------------------------- SD bus mode: status and state
        StateField => ("SD-S1", "SD-PM Table 3-28 CURRENT_STATE, Table 4-11", "the CURRENT_STATE field of an R1 response is the state the card was in when the command arrived, as given by the transition table"),
        AppCmdBit => ("SD-S2", "SD-PM 4.4.5, Table 3-28 APP_CMD", "the APP_CMD status bit is set in the response to CMD55 and to the application command that follows it and clear otherwise"),
        CrcErrorBit => ("SD-S3", "SD-PM 4.7.1, Table 3-28 COM_CRC_ERROR", "the response after a command that failed its CRC7 has COM_CRC_ERROR set"),
        IllegalBit => ("SD-S4", "SD-PM 4.7.1, Table 3-28 ILLEGAL_COMMAND", "the response after an illegal command has ILLEGAL_COMMAND set"),
        RcaNonZero => ("SD-S5", "SD-PM 4.4 (CMD7 note: RCA 0 is reserved for deselection)", "the RCA published in an R6 response is not 0000h"),
        OcrConstant => ("SD-S6", "SD-PM 3.5.1 (the least significant bits of the OCR are constant), 4.3.2", "the voltage window bits of every R3 response are the same, and once the busy bit reads ready it stays ready until CMD0"),
        // ---------------------------------------------------------------- SD bus mode: data
        DatStart => ("SD-D1", "SD-PM 4.4.2, Figure 4-6", "a data block starts with a start bit 0 on every active DAT line in the same clock"),
        DatEnd => ("SD-D2", "SD-PM 4.4.2, Figure 4-6", "a data block ends with an end bit 1 on every active DAT line after exactly the block length plus 16 CRC bits"),
        DatCrc16 => ("SD-D3", "SD-PM 4.6 (CRC16), 4.4.2", "the CRC16 of a data block matches the data of its DAT line (checked per line in 4-bit mode)"),
        Nac => ("SD-D4", "SD-PM Table 4-17 NAC (2 min), Figure 4-16", "read data starts at least NAC = 2 clocks after the end bit of the read command"),
        ReadTimeout => ("SD-D5", "SD-PM 4.7.2", "read data starts within 100 ms of the read command"),
        Nwr => ("SD-D6", "SD-PM Table 4-17 NWR (2 min), 4.11.3", "write data starts at least NWR = 2 clocks after the end bit of the response to the write command"),
        CrcStatusPos => ("SD-D7", "SD-PM 4.11.3 (the CRC response is always two clocks after the end of data), Figure 4-19", "the CRC status token starts on DAT0 two clocks after the end bit of the data block"),
        CrcStatusValue => ("SD-D8", "SD-PM 4.11.3", "the CRC status is 010 for a block received with a good CRC16 and 101 for a bad one, followed by an end bit 1"),
        WriteWhileBusy => ("SD-D9", "SD-PM 4.11.3 (busy signalling), 4.4.3", "the host does not start a data block while the card holds DAT0 low"),
        BusyTimeout => ("SD-D10", "SD-PM 4.7.2", "a write, erase or protect programming busy period ends within 250 ms"),
        StopRead => ("SD-D11", "SD-PM 4.11.2 (data transmission stops two clocks after the end bit of the stop command)", "after the end bit of CMD12 the card sends no data bit 0 on DAT from the third clock on"),
        HostDatIdle => ("SD-D12", "SD-PM 4.1 (the host sends data only after a write command)", "the host does not drive a start bit on DAT0 when no write data transfer is expected"),
        // ---------------------------------------------------------------- SD bus mode: clock, timing, bus
        Tisu => ("SD-T1", "SD-PM Table 3-7 tISU (5 ns)", "a host-driven CMD or DAT line is stable at least tISU before the rising clock edge"),
        Tih => ("SD-T2", "SD-PM Table 3-7 tIH (5 ns)", "a host-driven CMD or DAT line does not change within tIH after the rising clock edge"),
        Todly => ("SD-T3", "SD-PM Table 3-7 tODLY (14 ns max in data transfer mode)", "a card-driven CMD or DAT line changes within tODLY max after the rising clock edge"),
        Twl => ("SD-T4", "SD-PM Table 3-7 tWL (10 ns)", "the clock stays LOW at least tWL"),
        Twh => ("SD-T5", "SD-PM Table 3-7 tWH (10 ns)", "the clock stays HIGH at least tWH"),
        FreqOd => ("SD-T6", "SD-PM Table 3-7 fOD (400 kHz), 4.4", "the clock period is at least 2.5 us until the host has read the CSD of the card (card identification)"),
        FreqPp => ("SD-T7", "SD-PM Table 3-7 fPP (25 MHz)", "the clock period is at least 40 ns"),
        Clk8 => ("SD-T8", "SD-PM 4.5", "the clock runs for 8 cycles after the end bit of a response, the last data block or the CRC status token"),
        Contention => ("SD-X1", "SD-PM 3.2 (CMD and DAT are driven by one side at a time), 4.11", "the host and the card do not drive the same line in the same clock"),
        DatLanes => ("SD-X2", "SD-PM 4.4.1 (the default bus width is 1 bit; ACMD6 selects 4 bits), Figure 4-6", "DAT1 to DAT3 carry no data (the lines stay released) while the bus width is 1 bit"),
        // ---------------------------------------------------------------- SPI mode
        SpiCmdStart => ("SDP-C1", "SD-PM 5.2.1", "byte 1 of an SPI command has bits 7:6 = 01 (start bit 0, host bit 1)"),
        SpiCmdEnd => ("SDP-C2", "SD-PM 5.2.1", "the end bit (bit 0) of the CRC byte of an SPI command is 1"),
        SpiCmdCrc => ("SDP-C3", "SD-PM 5.1.1, 5.1.2", "the CRC7 of an SPI command is correct for CMD0 (always) and whenever CRC protection is on (CMD59)"),
        SpiRejectsBadCrc => ("SDP-C4", "SD-PM 5.1.9.1", "with CRC protection on, a command with a bad CRC is rejected: its R1 has the communication CRC error bit set"),
        SpiEntry => ("SDP-C5", "SD-PM 5.1.1", "CMD0 sent with chip select low switches the card to SPI mode and is answered with the R1 response 01h"),
        SpiIdleCommands => ("SDP-C6", "SD-PM 5.1.7", "while the card is in the idle state only CMD0, CMD1, ACMD41 (with CMD55), CMD58 and CMD59 are sent"),
        SpiCmdWhileRead => ("SDP-C7", "SD-PM 5.1.9.1", "no command other than CMD12 is sent while a read operation is in progress"),
        SpiCmdWhileBusy => ("SDP-C8", "SD-PM 5.1.9.1, 5.1.4", "no command is sent while the card holds DO low (busy)"),
        SpiR1Msb => ("SDP-R1", "SD-PM 5.2.3.1", "the first byte of a response (R1) has bit 7 = 0"),
        SpiNcr => ("SDP-R2", "SD-PM Table 5-5 NCR (0 to 8 bytes)", "the R1 response starts within NCR = 8 bytes of the end of the command"),
        SpiIdleBit => ("SDP-R3", "SD-PM 5.1.7, 5.2.3.1 (in-idle-state)", "the in-idle-state bit of R1 is 1 after CMD0 and, once it has read 0 during initialisation, stays 0 until the next CMD0"),
        SpiIllegalFlag => ("SDP-R4", "SD-PM 5.1.9.1, Table 5-2", "a command that is not supported in SPI mode is answered with the illegal command bit of R1 set"),
        SpiOcrReady => ("SDP-R5", "SD-PM 3.5.1, 5.2.3.4", "the OCR returned by CMD58 has its power-up status bit 31 set exactly when the card is not in the idle state"),
        SpiToken => ("SDP-D1", "SD-PM 5.2.4, 5.2.5", "a read data block starts with the start block token FEh or is replaced by a data error token 000xxxxx with at least one error bit"),
        SpiReadCrc => ("SDP-D2", "SD-PM 5.1.2, 4.6", "with CRC protection on, the CRC16 that follows a read data block is correct"),
        SpiReadTimeout => ("SDP-D3", "SD-PM 5.1.9.2, Table 5-5 NAC", "the data token of a read starts within 100 ms of the read command"),
        SpiNwr => ("SDP-D4", "SD-PM Table 5-5 NWR (1 byte min), 5.4.3", "a write data token follows the R1 of the write command after at least NWR = 1 byte"),
        SpiWriteToken => ("SDP-D5", "SD-PM 5.2.4", "a write data block starts with FEh after CMD24 and with FCh in a multiple block write; FDh stops a multiple block write"),
        SpiDataResp => ("SDP-D6", "SD-PM 5.2.3.5", "the data response token directly after a write block has the format xxx0sss1 with sss = 010, 101 or 110"),
        SpiDataRespValue => ("SDP-D7", "SD-PM 5.2.3.5", "with CRC protection on, the data response is 010 for a block with a good CRC16 and 101 for a bad one"),
        SpiBusyTimeout => ("SDP-D8", "SD-PM 5.1.9.2", "a write, erase or protect busy period (DO low) ends within 250 ms"),
        SpiNbr => ("SDP-D9", "SD-PM Table 5-5 NBR (0 to 1 byte), Figure 5-18", "after the stop tran token the busy tokens start within NBR = 1 byte"),
        SpiCsAligned => ("SDP-D10", "SD-PM 5.1 (every token is byte aligned to chip select)", "chip select rises and falls on a byte boundary"),
    }
}

impl Rule {
    /// SPI mode rule (`SDP-*`)?
    pub fn is_spi(self) -> bool {
        self.id().starts_with("SDP-")
    }
}
