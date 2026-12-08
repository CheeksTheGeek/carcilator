// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The rule catalogue of the user refresh port. History: the guide on disk is PG313 v1.1 (November 11, 2026); no earlier revision is available, so every rule is
//! dated v1.1. "defined here" marks a limit or behaviour the guide does not give. Owner = who must obey the rule: PL (the user logic), PS (software), DDRMC.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    Pl,
    Ps,
    Ddrmc,
}

pub struct Info {
    pub id: &'static str,
    pub owner: Owner,
    pub clause: &'static str,
    pub limit: &'static str,
    pub text: &'static str,
}

macro_rules! rules {
    ($($v:ident, $id:literal, $o:ident, $clause:literal, $limit:literal, $text:literal;)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum Rule { $($v),* }
        impl Rule {
            pub const ALL: &'static [Rule] = &[$(Rule::$v),*];
            pub fn info(self) -> Info { match self { $(Rule::$v => Info { id: $id, owner: Owner::$o, clause: $clause, limit: $limit, text: $text }),* } }
        }
    };
}

rules! {
    ReqEarly, "UR-1", Pl, "handshake step 1 / step 2 (\"PL waits for ref_usr_port_available / cal_done to assert\", \"ref_rank_en can be asserted ... after\")", "ref_rank_en rises no earlier than ref_usr_port_available and ref_usr_port_cal_done (same instant allowed)", "a request is raised only once the port is available and calibration is done";
    DropEarly, "UR-2", Pl, "handshake steps 3-4 (\"needs to stay asserted until it detects a high on the corresponding ref_ack\")", "ref_rank_en falls no earlier than its ref_ack rises (same instant allowed; t_EN_HOLD min 0, Table 15)", "ref_rank_en is held until its ack has risen";
    ReqReassert, "UR-3", Pl, "handshake steps 5-6 (\"deassert ref_rank_en, wait for ref_ack to deassert, and then assert ref_rank_en again\")", "ref_rank_en rises no earlier than its ref_ack falls (same instant allowed; t_EN_HOLD min 0, Table 15)", "the next request starts only after the ack of the previous one has fallen";
    Interval, "UR-4", Pl, "Note 2 (\"The maximum interval to schedule a refresh is 7*tREFI ... the maximum number of postponed refreshes for a target is 6\")", "7 * tREFI between the starts of two requests to one (channel, rank) (exactly 7 * tREFI allowed)", "a rank is requested at least every 7 tREFI once its first request is made";
    ModeWrite, "UR-5", Ps, "User Refresh text (\"the software must disable refresh, enable user refresh mode, and reenable refresh\")", "ref_mode written only while ref_en_0 and ref_en_1 are 0 (defined here: both the value before and the value after the write)", "the mode is switched with refresh disabled, never on the fly";
    Changeover, "UR-6", Ps, "User Refresh Note (\"complete this changeover within ... 9*tREFI\")", "9 * tREFI of refresh disabled (exactly 9 * tREFI allowed)", "refresh may be disabled for at most the postponement limit";
    AckLate, "UR-7", Ddrmc, "Figure 23 / Table 15 (t_ACK_DLY, rank_en rise to ack rise)", "16 mc_clk cycles (ack at exactly +16 cycles allowed)", "the ack rises within t_ACK_DLY of the request";
    AckHeld, "UR-8", Ddrmc, "Figure 23 / Table 15 (t_ACK_DLY, rank_en fall to ack fall)", "16 mc_clk cycles (ack falls at exactly +16 cycles allowed)", "the ack falls within t_ACK_DLY of the request falling";
    AckSpurious, "UR-9", Ddrmc, "Figure 23, handshake steps 2-5 (ack is the answer to rank_en)", "none", "ack rises only while rank_en is high and falls only after rank_en has fallen (defined here: the figure shows only that order)";
    RefNoCount, "UR-10", Ddrmc, "Note 1 (\"it issues refreshes when it receives a request\"); \"Completing this handshake signifies that the DDRMC has incremented the associated pending refresh counter by one\"", "REFs to a rank never exceed its completed handshakes", "one refresh command per completed handshake, none without one";
    RefMissing, "UR-11", Ddrmc, "handshake text (\"It then schedules the refresh as soon as the controller can halt system traffic and DRAM timing is safe\")", "tREFI / 4 from the ack to the REF (defined here; time with refresh disabled does not count)", "every counted request is serviced by a REF";
    RefDisabled, "UR-12", Ddrmc, "Note 7 (\"When ref_usr_port_available/cal_done are deasserted, the DDRMC does not execute any user-requested refreshes\"); reg_config1.ref_en", "no REF while the port is unavailable or ref_en of the channel is 0 (defined here for ref_en)", "no user refresh is executed while the port is unavailable or refresh is disabled";
    AvailEarly, "UR-13", Ddrmc, "handshake step 1 (\"ref_usr_port_available / cal_done\")", "ref_usr_port_available never high while ref_usr_port_cal_done is low", "the port is not announced available before calibration is done";
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ids_are_unique_and_numbered() {
        let v: Vec<_> = Rule::ALL.iter().map(|r| r.info().id).collect();
        for (i, id) in v.iter().enumerate() {
            assert_eq!(*id, format!("UR-{}", i + 1));
        }
    }
}
