// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The UTMI / UTMI+ interface rules (checked at the pins between link and PHY).

use periph::rule_enum;

rule_enum! {
    /// A UTMI / UTMI+ interface rule. Source: UTMI specification 1.05 (`utmi.pdf`, Intel 2001); the UTMI+ additions are cited from the
    /// SMSC / Microchip USB3500 datasheet (DS00002103A), a secondary source: the UTMI+ and ULPI specifications themselves could not be
    /// downloaded.
    pub enum UtmiRule {
        TxHold => ("UTMI-U1", "UTMI 1.05 4.4 Table 4 (TXReady)", "while TXValid is high and TXReady is low the DataIn bus (and TXValidH) is held"),
        TxUnknown => ("UTMI-U2", "defined here (four-state boundary, PLAN.md D4)", "TXValid, TXValidH, DataIn (while TXValid) and the control inputs (XcvrSelect, TermSelect, OpMode, SuspendM) are never X or Z once Reset has been released"),
        TxWhileRx => ("UTMI-U3", "UTMI 1.05 4.4.1, 6.4", "TXValid is not asserted while RXActive is high"),
        OpModeBusy => ("UTMI-U4", "UTMI 1.05 4.1.5; USB3500 6.2", "OpMode is changed only while TXValid and RXActive are both low (the exception: OpMode 10 during a transmission to flag a transmit error)"),
        XcvrTermInvalid => ("UTMI-U5", "UTMI 1.05 4.1.4.2 (Invalid column); USB3500 Table 5-1", "XcvrSelect and TermSelect form a defined combination: HS (00,0), FS (01,1), LS (10,1), chirp (00,1 with OpMode 10); a transceiver of FS or LS with HS termination is invalid"),
        TxWhileSuspend => ("UTMI-U6", "UTMI 1.05 4.1 Table 1 (SuspendM)", "TXValid is not asserted while SuspendM is low"),
        RxActiveGap => ("UTMI-U7", "UTMI 1.05 4.4 Table 5 (RXActive)", "RXActive is negated for at least 1 CLK (high-speed) or 4 CLKs (full-speed) between consecutive received packets"),
        RxErrorValid => ("UTMI-U8", "UTMI 1.05 4.4 Table 5 (RXError)", "RXValid is negated on the CLK after RXError is asserted"),
        ValidHWithoutValid => ("UTMI-U9", "UTMI 1.05 4.4 Tables 4, 5, 7 (TXValidH, RXValidH)", "in 16-bit mode TXValidH is high only while TXValid is high, and RXValidH only while RXValid is high"),
        BusWidthChange => ("UTMI-U10", "UTMI 1.05 4.4 Table 7 (DataBus16_8)", "the 8/16-bit selection changes only while Reset is asserted"),
        RxValidOutsidePacket => ("UTMI-U11", "UTMI 1.05 4.4 Table 5 (RXValid, RXActive)", "RXValid is high only while RXActive is high"),
    }
}
