// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The PIPE 7.1 mode-rule catalogue (`P71-*`). "PIPE n" is Intel's PHY Interface for PCI Express, SATA, USB, DisplayPort and USB4 Architectures, Revision 7.1 (ref. 643108);
//! cites are `section` / `Table` as printed in that document. "defined here" marks a limit the specification leaves to the PHY datasheet (`Cfg` parameters).
//! `side()` says who must obey a rule, `since()` which revision of the specification introduced or last changed what the rule judges (from the revision history of
//! Rev 7.1; Rev 7.1 is the only revision on disk, see `docs/ref/pipe/versions.md`).

use periph::rule_enum;

/// Who must obey the rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Mac,
    Phy,
}

rule_enum! {
    /// A PIPE 7.1 mode rule.
    pub enum Rule {
        CfgModeStatic => ("P71-CFG-01", "PIPE Table 6-5 sheet 1 (PHY mode, DP_mode_Tx_Rx, SerDesArch)", "PHY mode[3:0], DP_mode_Tx_Rx and SerDesArch change only while Reset# is asserted"),
        CfgSerdesRequired => ("P71-CFG-02", "PIPE Table 2-1; Table 6-5 sheet 1 (SerDesArch)", "USB4 and DisplayPort set SerDesArch to 1 (original PIPE is not allowed); so does a PCIe 6.0 or later capable MAC"),
        CfgRate => ("P71-CFG-03", "PIPE Table 6-5 sheets 9, 10 (Rate[3:0])", "Rate[3:0] carries a defined encoding of the PHY mode (reserved values are not driven; DisplayPort 15 is the rate-override encoding)"),
        CfgWidth => ("P71-CFG-04", "PIPE Table 6-5 sheet 11 (Width[2:0]); Table 6-16 (RxWidth[2:0])", "Width and RxWidth carry a defined encoding for the architecture and mode (original PIPE 0..2 = 8/16/32 bit; SerDes 0..4 = 10/20/40/80/160 bit with 80 and 160 PCIe only, 3 = 56 bit USB4 only)"),
        CfgPclkRate => ("P71-CFG-05", "PIPE Table 6-5 sheets 12, 13 (PCLK Rate[4:0])", "PCLK Rate[4:0] carries a defined encoding of the PHY mode (the signal is not used in USB4 mode)"),
        CfgBandwidth => ("P71-CFG-06", "PIPE section 3 (text before Table 3-1); Tables 3-1..3-7", "the combination of Rate, Width and PCLK Rate carries the serial bandwidth (original PIPE: an integer 1-in-N strobe exists; SerDes: the word carries at least the payload rate)"),
        CfgPclkOutput => ("P71-CFG-07", "PIPE section 2 note; section 8.1.1", "PCLK as PHY output is not used for PCIe 5.0 and above, USB4 or DisplayPort (they use PCLK as PHY input)"),
        RstIdle => ("P71-RST-01", "PIPE section 8.2", "while Reset# is asserted the MAC drives TxElecIdle asserted and TxDetectRx/Loopback deasserted (PCIe: PowerDown P1; USB: PowerDown P2)"),
        RstOperate => ("P71-RST-02", "PIPE section 8.2", "the MAC performs no operational sequence (PowerDown change, TxDetectRx, TxElecIdle deassertion, Rate change) before the PhyStatus of the Reset# deassertion"),
        RstPclkStable => ("P71-RST-03", "PIPE section 8.2; Table 6-8 (PhyStatus)", "the PHY ends the Reset# handshake with PhyStatus only while PCLK is running"),
        RstRestoreMac => ("P71-RST-04", "PIPE section 8.3.6.2 (Restore#)", "after Restore# deasserts the MAC changes no PCLK-synchronous PIPE input until PCLK has toggled for 32 cycles"),
        RstRestorePhy => ("P71-RST-05", "PIPE section 8.3.6.2 (Restore#)", "after Restore# deasserts the PHY changes no PCLK-synchronous PIPE output until PCLK has toggled for 32 cycles"),
        PwrEncoding => ("P71-PWR-01", "PIPE Table 6-5 sheets 3..6 (PowerDown[3:0]); Table 8-1; Table 8-2", "PowerDown carries a state the PHY implements (PCIe and USB 0..3, USB4 0..5, DisplayPort 0..4, SATA POWER_STATE_0..4; PHY-specific states up to the PHY's count)"),
        PwrMove => ("P71-PWR-02", "PIPE section 8.3.1 (PCIe); section 8.3.2 (USB)", "PowerDown moves only between the states PIPE allows (PCIe: P0 with P0s, P1 or P2; USB: P0 to P1, P2, P3, P1 to P0 or P2, P2 to P0 or P3, P3 to P0 or P2)"),
        PwrWait => ("P71-PWR-03", "PIPE sections 8.3.2, 8.3.3, 8.3.4 (the MAC must not begin any operational sequence or further power state transition until PhyStatus)", "the MAC changes PowerDown, starts a receiver detect or changes TxElecIdle only after the PhyStatus of the previous power request"),
        PwrIdle => ("P71-PWR-04", "PIPE Table 8-5 (PCIe); Table 8-6 (USB, USB4, DisplayPort)", "TxElecIdle stays asserted where PIPE requires idle: PCIe P0s and P1, USB P2 and P3, USB4 and DisplayPort every state other than P0 (a deasserted TxElecIdle there is illegal / not allowed)"),
        PwrNoDetectUsb4 => ("P71-PWR-05", "PIPE Table 8-6 sheet 2 (USB4 and DisplayPort rows)", "in USB4 and DisplayPort mode TxDetectRx is not used for receiver detection in P2 and P3 (not allowed)"),
        PwrNoOffToOff => ("P71-PWR-06", "PIPE section 8.3.4 (SATA)", "SATA: no direct PowerDown transition between two states that do not provide PCLK"),
        PwrStatusPulse => ("P71-PWR-07", "PIPE sections 8.3.2, 8.3.4; Table 6-8 (PhyStatus)", "the PHY completes a power change between states with PCLK with a single PCLK cycle of PhyStatus within its completion bound, and asserts PhyStatus only as the completion of a request"),
        DetResult => ("P71-DET-01", "PIPE section 8.7; Table 6-8 (RxStatus 011b)", "a receiver detect is answered by one PhyStatus pulse with RxStatus 011b when a receiver termination is present and 000b when not"),
        DetHandshake => ("P71-DET-02", "PIPE section 8.7", "the MAC holds TxDetectRx until the PhyStatus of the detect, and drops it before the next detect, power change or rate change; it starts a detect only in a state that allows it (PCIe P1 or P2, USB P2 or P3) and never while another request is open"),
        PwrPclkOff => ("P71-PWR-08", "PIPE section 8.3.2 (P3); section 8.3.4 (SATA)", "entering a state without PCLK: PhyStatus asserts while PCLK still runs and PCLK stays on for at least one cycle after it"),
        PwrBudget => ("P71-PWR-09", "PIPE Table 8-1 (USB4 total latency); Table 8-2 (DisplayPort total latency)", "the PHY enters a USB4 / DisplayPort power state and returns to P0 within the state's total latency (entry PhyStatus delay plus exit PhyStatus delay)"),
        PwrSataExit => ("P71-PWR-10", "PIPE Table 6-5 sheet 5 (SATA power states); section 8.3.4", "SATA: the PHY deasserts PhyStatus for a return to POWER_STATE_0 within the exit latency of the state's class (10 ms, 10 us, 10 us, 300 us)"),
        RateState => ("P71-RATE-01", "PIPE section 8.4.1 (PCIe), 8.4.2 (USB), 8.4.3 (SATA); USB4 / DisplayPort: defined here as USB", "Rate, Width or PCLK Rate change only in a permitted power state with TxElecIdle asserted (PCIe P0 or P1, RxStandby also in P0; USB and USB4 P0 or P2 with RxStandby; SATA POWER_STATE_0 with RxStandby, or a state with PCLK)"),
        RateTwoOfThree => ("P71-RATE-02", "PIPE section 8.4.2 (USB mode)", "USB: the MAC changes at least two of Rate, Width and PCLK Rate at once, never only one"),
        RateWait => ("P71-RATE-03", "PIPE sections 8.4.1, 8.4.2, 8.4.3", "after a Rate, Width or PCLK Rate change the MAC does not deassert TxElecIdle or RxStandby, change PowerDown, or change the rate again before the PhyStatus of the change"),
        RateBeforePower => ("P71-RATE-04", "PIPE sections 8.4.1, 8.4.3", "when a rate change and a power change are both due, the MAC changes the rate first (at the same edge only where the PHY supports the combination)"),
        RatePhyHandshake => ("P71-RATE-05", "PIPE section 8.4.1; Tables 6-7, 6-8 (PclkChangeOk, PclkChangeAck); Table 8-3", "PCLK as PHY input, PHY side: PclkChangeOk asserts only after a Rate / PCLK Rate / Width request, PhyStatus is one cycle after PclkChangeAck, PclkChangeOk deasserts with that PhyStatus, and a PCLK Rate change always uses the handshake"),
        RateMacHandshake => ("P71-RATE-06", "PIPE section 8.4.1; Table 6-7 (PclkChangeAck)", "PCLK as PHY input, MAC side: PclkChangeAck asserts only while PclkChangeOk is high and deasserts once PclkChangeOk is sampled low"),
        RateComplete => ("P71-RATE-07", "PIPE sections 8.4.1..8.4.3; Table 6-8 (PhyStatus)", "the PHY answers a Rate / Width / PCLK Rate change with exactly one PhyStatus pulse within its completion bound"),
        LfpsLead => ("P71-LFPS-01", "PIPE section 8.10 (Figure 8-22: t2 - t1)", "USB4 / DisplayPort, MAC-transmitted LFPS: TxDetectRx is asserted with TxElecIdle between MinTimeBeforeLFPS and MaxTimeBeforeLFPS before TxElecIdle deasserts"),
        LfpsTail => ("P71-LFPS-02", "PIPE section 8.10 (Figure 8-22: t4 - t3)", "USB4 / DisplayPort, MAC-transmitted LFPS: TxElecIdle stays asserted for at least MinTimeEIAfterLFPS after LFPS before high-speed data resumes"),
        LfpsSwitch => ("P71-LFPS-03", "PIPE Table 7-23 (MacTransmitLFPS)", "the MAC changes MacTransmitLFPS only while no LFPS is being transmitted and transmits no LFPS for 10 us after the change"),
        LfpsReflect => ("P71-LFPS-04", "PIPE section 8.13; Table 6-5 sheet 7 (RxEIDetectDisable); Table 6-8 (RxElecIdle)", "USB4: RxElecIdle deasserts while LFPS is detected within the PHY's reflect latency; RxEIDetectDisable forces RxElecIdle high"),
        OobControl => ("P71-OOB-01", "PIPE Table 8-7 (SATA control signal decode)", "SATA: outside POWER_STATE_0 TxDetectRx/Loopback is a don't-care and the PHY is idle; the MAC does not request OOB (TxDetectRx with TxElecIdle) in any other state"),
        OobIdleMatch => ("P71-OOB-02", "PIPE Table 6-8 (RxElecIdle, SATA mode: -16/+0 ns)", "SATA: the time RxElecIdle is asserted matches the actual idle time on the line within -16 / +0 ns"),
        OobTxLength => ("P71-OOB-03", "PIPE section 8.25 (note under Table 8-7)", "SATA: the OOB signalling on the analog Tx pair lasts as long as it was indicated on the PIPE interface (TxDetectRx with TxElecIdle)"),
        OobLoopbackBypass => ("P71-OOB-04", "PIPE Table 6-5 sheet 2 (TxDetectRx/Loopback, SATA mode)", "SATA: loopback is requested only while EncodeDecodeBypass is 1"),
        SdsLoopback => ("P71-SDS-01", "PIPE Table 6-5 sheet 2 (TxDetectRx/Loopback note); section 4.2", "SerDes architecture: the MAC does not request PHY loopback (TxDetectRx/Loopback with TxElecIdle deasserted in P0); loopback is a MAC function"),
        SdsRxStatus => ("P71-SDS-02", "PIPE Table 6-8 sheet 2 (RxStatus note)", "SerDes architecture: the only RxStatus value the PHY drives is 011b (receiver detected), and only with the PhyStatus of a receiver detect"),
        SdsRxClk => ("P71-SDS-03", "PIPE Table 6-15 (RxCLK); Table 6-8 (RxValid)", "SerDes architecture: when RxValid deasserts the PHY keeps RxCLK running for at least eight clocks"),
        SdsElecIdleSeq => ("P71-SDS-04", "PIPE section 8.23; Figure 8-37", "SerDes PCIe: TxElecIdle[3:0] enters electrical idle from the MSB down (1000b, 1100b, 1110b, 1111b) and leaves it on all bits at once; in P1 and P2 all bits carry the same value"),
        SdsElecIdleBits => ("P71-SDS-05", "PIPE Table 6-5 sheet 2 (TxElecIdle[3:0])", "SerDes architecture: TxElecIdle bits beyond those the interface width uses (one per two symbols up to 32 GT/s, one per four at 64 and 128 GT/s; bit 0 only outside PCIe) stay 0"),
        DpmRequest => ("P71-DPM-01", "PIPE Table 6-5 sheet 8 (DeepPMReq#)", "the MAC asserts DeepPMReq# only outside P0 and holds it deasserted-permitting (low) value 0 during reset"),
        DpmAck => ("P71-DPM-02", "PIPE section 8.3.6.1; Table 6-8 sheet 3 (DeepPMAck#)", "the PHY asserts DeepPMAck# only after DeepPMReq# asserts, within its bound, and deasserts it only after DeepPMReq# deasserts"),
        DpmPower => ("P71-DPM-03", "PIPE section 8.3.6.1", "the MAC changes PowerDown only when DeepPMAck# shows the PHY out of deep power management"),
        ClkRateStable => ("P71-MCLK-01", "PIPE section 8.1.2; Table 6-17", "MacCLKPHYMode, MacCLKRate, MacCLKSSCEnable and MacCLKReq are valid at MacCLKReset# deassertion (MacCLKReq 0) and MacCLKPHYMode does not change after it"),
        ClkRateChange => ("P71-MCLK-02", "PIPE section 8.1.2; Table 6-17 (MacCLKRate)", "MacCLKRate changes only while MacCLKReq and MacCLKAck are both deasserted"),
        ClkHandshake => ("P71-MCLK-03", "PIPE section 8.1.2; Table 6-18 (MacCLKAck)", "MacCLKAck is 0 at MacCLKReset# deassertion, asserts only after MacCLKReq asserts, and deasserts after MacCLKReq deasserts"),
        ClkRunning => ("P71-MCLK-04", "PIPE section 8.1.2", "once MacCLK runs it stays at one frequency until MacCLKReq deasserts"),
        NelbHandshake => ("P71-NELB-01", "PIPE section 8.34.2", "NELB entry / exit: after writing the NELB Control register the MAC does no receiver detect, and leaves the power state with Tx and Rx off, only after the PHY's NELB Status write"),
        NelbPosition => ("P71-NELB-02", "PIPE section 8.34.2; Table 7-24", "the NELB loopback position is not changed while NELB is on (exit and re-enter)"),
        NelbForbidden => ("P71-NELB-03", "PIPE section 8.34.1", "in NELB the MAC does not use RxEIDetectDisable, TxCommonmodeDisable or AsyncPowerChangeAck, nor TxDetectRx/Loopback as follower loopback"),
        NelbDetect => ("P71-NELB-04", "PIPE section 8.34.1 (Tx Detect Receiver, PowerPresent)", "in NELB a receiver detect returns RxStatus 011b exactly when RxTermination is asserted, and PowerPresent is high"),
        NelbStatus => ("P71-NELB-05", "PIPE section 8.34.2; Table 7-56", "the PHY writes the NELB Status register only in answer to a NELB Control write (State 1 after enable, 0 after disable), within the PHY's response time"),
        PairEnable => ("P71-PAIR-01", "PIPE Table 7-22 (TxLaneEnable); section 8.35", "the MAC changes TxLaneEnable only while TxElecIdle is asserted"),
        PairOrder => ("P71-PAIR-02", "PIPE section 8.35 (Figures 8-47, 8-48)", "switching a pair's direction: the MAC enables the new direction only after the PHY reported the old direction's Ready bit cleared"),
        PairReady => ("P71-PAIR-03", "PIPE Table 7-42, Table 7-53 (RxLaneReady, TxLaneReady)", "the PHY reports a lane's Ready bit equal to its Enable bit after each Enable write, within the PHY's response time, and not otherwise"),
        DvBlock => ("P71-DV-01", "PIPE section 8.28 (USB 10 GT/s, 128b/132b)", "USB original PIPE at 10 GT/s: TxDataValid deasserts for one clock exactly every N blocks (N = 2, 4, 8 for 8, 16, 32 bit), the first right after the Nth block following reset or electrical idle exit"),
        DvBlockRx => ("P71-DV-02", "PIPE section 8.28 (USB 10 GT/s, 128b/132b)", "USB original PIPE at 10 GT/s: RxDataValid deasserts for one clock exactly every N blocks, the first right after the Nth block following reset or electrical idle exit"),
        ClkMax => ("P71-CLK-01", "PIPE section 8.4.4 (PCLK frequency must not exceed the PHY's defined maximum during a change)", "PCLK never exceeds the PHY's maximum frequency"),
        ClkStop => ("P71-CLK-02", "PIPE section 8.4.4", "when PCLK stops during a rate change it stays stopped no longer than the PHY's bound (defined here)"),
        SyncOut => ("P71-CLK-03", "PIPE section 8.26", "PHY outputs are valid within 25% of the cycle after the PCLK edge"),
        SyncIn => ("P71-CLK-04", "PIPE section 8.26", "the PHY needs input setup of no more than 25% of the cycle and hold of 0 ns: the MAC's inputs are stable from 75% of the cycle after the edge"),
        MbFraming => ("P71-MB-01", "PIPE section 6.1.4; Table 6-10", "message bus: command encodings 6..15 are reserved; no write follows a write_committed before its write_ack"),
    }
}

impl Rule {
    /// Who must obey the rule.
    pub fn side(self) -> Side {
        use Rule::*;
        match self {
            RstRestorePhy | RstPclkStable | PwrStatusPulse | DetResult | PwrPclkOff | PwrBudget | PwrSataExit | RatePhyHandshake | RateComplete | LfpsReflect | OobIdleMatch | OobTxLength | SdsRxStatus | SdsRxClk | DpmAck
            | ClkHandshake | ClkRunning | NelbDetect | NelbStatus | PairReady | DvBlockRx | ClkMax | ClkStop | SyncOut => Side::Phy,
            _ => Side::Mac,
        }
    }

    /// The revision of the specification that introduced (or last changed) what the rule judges, from the revision history table of Rev 7.1 (Rev 7.1 is the only revision on
    /// disk). The printed table centres each revision label in its cell, so where two neighbouring revisions could own a bullet the text says "6.1 or 6.1.1"; a limit the
    /// table does not mention says "not attributable".
    pub fn since(self) -> &'static str {
        use Rule::*;
        match self {
            CfgModeStatic => "6.1 or 6.1.1 (PHY mode, DP_mode_Tx_Rx, SerDesArch only during Reset# assertion, asynchronous); SerDesArch itself 5.0",
            CfgSerdesRequired => "5.0 (SerDes architecture, Converged I/O, DisplayPort; Table 2-1)",
            SdsLoopback => "5.0 (SerDes architecture); 6.1 or 6.1.1 (loopback usage of TxDetectRx/Loopback not applicable to SerDes)",
            SdsRxStatus => "5.0 (SerDes architecture)",
            CfgRate => "4.0 (PCIe, SATA rates), 4.2 (USB 10 GT/s), 5.0 (DisplayPort), 5.1 (eDP rates), 5.2 (10, 13.5, 20 Gbps), 6.0 (DisplayPort rate override), 6.0 / 7.0 (PCIe 64, 128 GT/s)",
            CfgWidth => "5.0 (SerDes widths 10..160 bit, 64-bit PCIe SerDes), 6.2 (USB4 56 bit), 7.0 (160-bit PCIe width)",
            CfgPclkRate | CfgBandwidth => "5.2.1 (Table 3-1 is only a sample list), 6.2.1 / 7.0 (Table 3-1 entries added or removed), 7.1 (2 GHz entries)",
            CfgPclkOutput => "4.1 (PCLK as PHY input added), 5.0 (not supported for PCIe 5.0 and beyond; DisplayPort input only), 6.1 (USB4)",
            RstIdle | RstOperate | RstPclkStable => "6.1 or 6.1.1 (Reset# may assert at any time, PHY holds its lowest power state); reset values not attributable",
            RstRestoreMac | RstRestorePhy | DpmRequest | DpmAck | DpmPower => "6.0 (deep power management, DeepPMReq# / DeepPMAck# / Restore#)",
            PwrEncoding | PwrIdle | PwrNoDetectUsb4 | PwrBudget => "6.1 (USB4 power states and mappings), 6.2 (DisplayPort section 8.3.5, Table 8-6 corrections)",
            PwrMove => "5.1 (L1 substates, PowerDown clarifications), 6.1 or 6.1.1 (P3 to P2 and P2 to P3 for USB); the P0 / P0s / P1 / P2 moves are not attributable",
            PwrWait | PwrStatusPulse | PwrPclkOff | PwrNoOffToOff | PwrSataExit | DetResult | DetHandshake => "4.0 (SATA added), 5.0 (receiver detect in P2 for PCIe: 5.1); the PhyStatus handshake itself is not attributable",
            RateState | RateTwoOfThree | RateWait | RateBeforePower | RateComplete => "4.0 (SATA), 4.2 (USB), 5.1 (PclkChangeOk / Ack for all rate changes); the PCIe flow is not attributable",
            RatePhyHandshake | RateMacHandshake => "4.1 (PCLK as PHY input), 5.1 (handshake required for all rate changes)",
            LfpsLead | LfpsTail | LfpsSwitch => "6.1 or 6.1.1 (MAC-transmitted LFPS for USB4 / DisplayPort, MinTimeBeforeLFPS, MaxTimeBeforeLFPS, MinTimeEIAfterLFPS)",
            LfpsReflect => "6.2 (USB4 LFPS detection, section 8.13); 5.1 (RxEIDetectDisable can disable the LFPS circuit)",
            OobControl | OobIdleMatch | OobTxLength | OobLoopbackBypass => "4.0 (SATA added)",
            SdsRxClk => "6.1 or 6.1.1 (constraints on RxCLK when RxValid is deasserted, MaxRxClkFrequency)",
            SdsElecIdleSeq | SdsElecIdleBits => "5.0 (SerDes TxElecIdle[3:0] per symbol pair), 6.0 (PCIe 6.0: SerDes required); the 64 GT/s one-bit-per-four-symbols text is not attributable",
            ClkRateStable | ClkRateChange | ClkHandshake | ClkRunning => "6.2 (optional MacCLK lane)",
            NelbHandshake | NelbPosition | NelbForbidden | NelbDetect | NelbStatus => "6.1 or 6.1.1 (near-end loopback, DNELB)",
            PairEnable | PairOrder | PairReady => "6.2 (TxLaneEnable, RxLaneEnable, RxLaneReady, TxLaneReady), 6.2.1 (section 8.35)",
            DvBlock | DvBlockRx => "4.2 (USB 10 GT/s), 5.1 (TxDataValid usage for USB block encoding)",
            ClkMax | ClkStop | SyncOut | SyncIn => "not attributable (the revision table does not mention it)",
            MbFraming => "4.4 (message bus), 5.1 (posted-to-posted write restrictions)",
        }
    }
}
