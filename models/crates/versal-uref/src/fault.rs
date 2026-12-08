// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Fault knobs of the user refresh port: every fault breaks exactly one rule and the monitor must report exactly that rule (and nothing else). PL faults are
//! applied by the handshake master ([`crate::bench`] / the SV bench), PS faults by the register script, DDRMC faults by [`crate::model::Model`].
//! `+UR_FAULT=<n>` of the Carcilator foreign module is the 1-based index in [`Fault::ALL`].

use crate::rules::Rule;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    None,
    /// PL: raises `ref_rank_en` (channel 0, rank 0) before the port is available.
    ReqEarly,
    /// PL: drops `ref_rank_en` (channel 0, rank 0, second request) three cycles after raising it, before the ack.
    DropEarly,
    /// PL: raises `ref_rank_en` (channel 0, rank 1) again one cycle after dropping it, while the ack is still high.
    ReqReassert,
    /// PL: stops requesting (channel 0, rank 2) after three requests.
    Starve,
    /// PS: switches `ref_mode` with refresh still enabled.
    ModeOn,
    /// PS: keeps refresh disabled for 9 * tREFI + 20 cycles.
    LongChangeover,
    /// DDRMC: ack 17 cycles late (t_ACK_DLY exceeded).
    AckLate,
    /// DDRMC: ack held 17 cycles after `ref_rank_en` fell.
    AckHeld,
    /// DDRMC: ack on a rank nobody requested.
    AckSpurious,
    /// DDRMC: the pending counter is incremented by two.
    DoubleCount,
    /// DDRMC: the first counted request is dropped (counter decremented, no REF).
    RefLost,
    /// DDRMC: refreshes are executed although `ref_en` is 0.
    RefDisabled,
    /// DDRMC: `ref_usr_port_available` is asserted before `ref_usr_port_cal_done`.
    AvailEarly,
}

impl Fault {
    pub const ALL: &'static [Fault] = &[
        Fault::ReqEarly,
        Fault::DropEarly,
        Fault::ReqReassert,
        Fault::Starve,
        Fault::ModeOn,
        Fault::LongChangeover,
        Fault::AckLate,
        Fault::AckHeld,
        Fault::AckSpurious,
        Fault::DoubleCount,
        Fault::RefLost,
        Fault::RefDisabled,
        Fault::AvailEarly,
    ];

    /// The one rule this fault breaks.
    pub fn rule(self) -> Option<Rule> {
        Some(match self {
            Fault::None => return None,
            Fault::ReqEarly => Rule::ReqEarly,
            Fault::DropEarly => Rule::DropEarly,
            Fault::ReqReassert => Rule::ReqReassert,
            Fault::Starve => Rule::Interval,
            Fault::ModeOn => Rule::ModeWrite,
            Fault::LongChangeover => Rule::Changeover,
            Fault::AckLate => Rule::AckLate,
            Fault::AckHeld => Rule::AckHeld,
            Fault::AckSpurious => Rule::AckSpurious,
            Fault::DoubleCount => Rule::RefNoCount,
            Fault::RefLost => Rule::RefMissing,
            Fault::RefDisabled => Rule::RefDisabled,
            Fault::AvailEarly => Rule::AvailEarly,
        })
    }

    /// 1-based index of `+UR_FAULT=<n>`.
    pub fn from_index(n: usize) -> Fault {
        if n == 0 { Fault::None } else { Fault::ALL[n - 1] }
    }
}
