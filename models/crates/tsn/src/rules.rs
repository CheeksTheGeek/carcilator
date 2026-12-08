// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Named, cited rules of the TSN checkers. Section numbers are those of IEEE Std 802.1Q-2022 unless a standard is named (802.1AS-2025, 802.3-2022, the amendments
//! 802.1Qcw-2023 and 802.1Qdx-2024); "defined here" marks a limit or reading that is this library's choice (docs/ref/tsn/README.md). `docs/ref/tsn/rules.md` is generated from
//! these enums and gated by `tests/catalogue.rs`; `crate::history` records for every rule which revision introduced or changed it.

use crate::mutation::enabled;
use periph::Violation;
use periph::rule_enum;
use periph::rules::HasId;

pub use crate::rules2::*;

/// A violation log: `report` drops the rule when the mutation hook switched it off.
#[derive(Clone, Debug)]
pub struct Log<R> {
    pub v: Vec<Violation<R>>,
}

impl<R> Default for Log<R> {
    fn default() -> Self {
        Log { v: Vec::new() }
    }
}

impl<R: HasId> Log<R> {
    pub fn report(&mut self, rule: R, t: u64, msg: String) {
        if enabled(rule.rid()) {
            self.v.push(Violation { rule, t, msg });
        }
    }
    /// The distinct rules reported, sorted by catalogue id.
    pub fn ids(&self) -> Vec<&'static str> {
        let mut x: Vec<&'static str> = self.v.iter().map(|v| v.rule.rid()).collect();
        x.sort_unstable();
        x.dedup();
        x
    }
    pub fn is_empty(&self) -> bool {
        self.v.is_empty()
    }
}

rule_enum! {
    /// A scheduled traffic rule (IDs `TSN-G`): the transmission gates and the gate control list (8.6.8.4, 8.6.9) as seen at a transmitting Port.
    pub enum GclRule {
        GateClosed => ("TSN-G1", "8.6.8.4 (Closed: queued frames are not selected for transmission), 8.6.8 a)", "a frame is not started from a queue whose transmission gate is closed"),
        GuardBand => ("TSN-G2", "8.6.8.4, 12.4.2.2", "a frame is not started unless the frame plus the media-dependent overhead (12.4.2.2: 20 octets for 802.3, defined as preamble, SFD and a 12 octet minimal gap) fits before the next gate-close event of its queue"),
        MaxSdu => ("TSN-G3", "8.6.8.4 (queueMaxSDU), 6.5.2 b8), 12.29 (queue-max-sdu, 0 = the maximum of the MAC)", "a frame whose mac_service_data_unit exceeds queueMaxSDU of its traffic class is discarded, not transmitted"),
        GateState => ("TSN-G4", "8.6.9.1, 8.6.9.2, 8.6.9.4.21 OperGateStates, Figure 8-19, Figure 8-20", "the OperGateStates reported by the Port equal, at every observation, the gate states the Cycle Timer and List Execute state machines produce from the configured list: base time, cycle time, operation order and TimeIntervals to the picosecond"),
        OverrunCount => ("TSN-G5", "8.6.8.4 (TransmissionOverrun), 12.29.1.1.2", "the TransmissionOverrun counter of a traffic class counts exactly the frames of that queue still being transmitted when its gate-close event occurs"),
        CfgCycle => ("TSN-G6", "8.6.9.4.3, 8.6.9.4.19 (rational number of seconds), Qcw-2023 YANG admin-cycle-time (denominator 1..4294967295), defined here: not shorter than one tick", "AdminCycleTime is a positive rational number of seconds, at least one tick"),
        CfgList => ("TSN-G7", "8.6.9.4.6, 12.29.1.5 SupportedListMax, Qcw-2023 YANG supported-list-max", "AdminControlListLength does not exceed the SupportedListMax of the Port"),
        CfgInterval => ("TSN-G8", "8.6.9.2.1, 12.29.1.2.3 timeIntervalValue, Qcw-2023 YANG gate-control-entry/time-interval-value must be <= supported-interval-max", "a TimeInterval does not exceed the supported-interval-max of the Port"),
        CfgTick => ("TSN-G9", "8.6.9.4.16 (Tick), 12.29.1.4 TickGranularity, defined here: a TimeInterval is a whole number of ticks", "a TimeInterval is an integer multiple of the tick granularity of the Port's cycle timer clock"),
        ConfigChangeError => ("TSN-G10", "8.6.9.3.1 c), 12.29.1 ConfigChangeError", "the ConfigChangeError counter increments exactly once for each re-configuration requested while the schedule is running with AdminBaseTime in the past"),
    }
}

rule_enum! {
    /// A transmission selection rule (IDs `TSN-S`), 8.6.8 and 8.6.6.
    pub enum SelRule {
        Priority => ("TSN-S1", "8.6.8 b)", "a frame is selected from a queue only when no queue of a numerically higher traffic class has a frame available for transmission"),
        WorkConserving => ("TSN-S2", "8.6.8 a) (selected if and only if the algorithm of the queue says a frame is available), defined here: the selection latency is a checker parameter; 802.3-2022 46.3.1.4: a frame starts on lane 0 of the transmit interface, the grid of the Port (`PortCfg::start_align`)", "an idle Port starts a frame whenever a queue has one available: it does not leave the line idle for longer than the selection latency while a frame is available (an instant between two grid points is available at the next one)"),
        Order => ("TSN-S3", "8.6.6 a), 8.6.8.1", "the frames of one traffic class (one queue) are transmitted in the order they were queued, each exactly once, with the queued length"),
        ClassMap => ("TSN-S4", "8.6.6, Table 8-5, 34.5 Table 34-1 / Table 34-2", "a frame is transmitted from the queue of the traffic class its priority maps to in the Traffic Class Table of the Port"),
    }
}

rule_enum! {
    /// A credit-based shaper rule (IDs `TSN-C`), 8.6.8.2, 34, Qdx-2024.
    pub enum CbsRule {
        Credit => ("TSN-C1", "8.6.8.2 a), b), h)", "a frame is started from a credit-based shaper queue only while transmitAllowed is TRUE, i.e. the credit is zero or positive"),
        IdleSlopeMax => ("TSN-C2", "8.6.8.2 d), Qdx-2024 YANG admin-idle-slope", "idleSlope never exceeds portTransmitRate"),
        SendSlope => ("TSN-C3", "8.6.8.2 g)", "sendSlope equals idleSlope - portTransmitRate"),
        ClassOrder => ("TSN-C4", "8.6.8.2 NOTE 5, 34.5 b), c)", "every traffic class that uses the credit-based shaper is numerically higher than every class that uses strict priority, and at least one class uses strict priority"),
        Reservable => ("TSN-C5", "34.3.1, 34.3.2 (deltaBandwidth, lockClassBandwidth)", "the sum of operIdleSlope over a traffic class and every higher class does not exceed the reservable bandwidth: the sum of deltaBandwidth percentages of portTransmitRate"),
        GatedSlope => ("TSN-C6", "8.6.8.2 d) (idleSlope = operIdleSlope x OperCycleTime / GateOpenTime when scheduled traffic is enabled)", "with a gate control list the credit of a queue accumulates only while its gate is open, at idleSlope scaled by OperCycleTime / GateOpenTime"),
        CreditBound => ("TSN-C7", "Annex L L.1 Equation (L-2), (L-3)", "credit stays between loCredit = maxFrameSize x sendSlope / portTransmitRate and hiCredit = maxInterferenceSize x idleSlope / portTransmitRate when the configured maxima hold"),
    }
}

rule_enum! {
    /// A pin-level rule shared by every TSN monitor (ID `TSN-U`).
    pub enum PinRule {
        Unknown => ("TSN-U1", "defined here (four-state pins: IEEE 1800 4.2)", "an active interface carries only 0 and 1: an X or Z value on a monitored pin after the interface became active"),
    }
}
