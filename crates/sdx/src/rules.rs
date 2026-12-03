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
