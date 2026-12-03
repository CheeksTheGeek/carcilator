// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Rule enums of backplane auto-negotiation (Clause 73) and 10GBASE-KR link training (Clause 72), re-exported from `rules`. Section numbers are those of IEEE Std 802.3-2022
//! (with Cor 1-2024) unless a standard is named.

use periph::rule_enum;

rule_enum! {
    /// An auto-negotiation rule (IDs `ETH-A`), Clause 73: DME pages (A1 .. A8), link codewords (A9 .. A11, A15), resolution (A12, A13) and the arbitration state diagram (A14).
    pub enum AnRule {
        Structure => ("ETH-A1", "73.5.2 Figure 73-3", "a DME page is 106 transition positions: a Manchester violation delimiter (transitions at positions 1 and 5 of the first eight), then 49 clock transitions at the odd positions and 49 data positions (a transition is a one) of which the first 48 carry the page, pages follow each other without a gap"),
        Delimiter => ("ETH-A2", "73.5.3 Table 73-2 (T6)", "the Manchester violation delimiter (the distance between its transitions and from the last one to the first clock transition) is 12.6 to 13.0 ns"),
        ClockSpacing => ("ETH-A3", "73.5.3 Table 73-2 (T2)", "the separation between consecutive clock transitions is 6.2 to 6.6 ns"),
        DataSpacing => ("ETH-A4", "73.5.3 Table 73-2 (T3)", "the time from a clock transition to the data transition of a one is 3.0 to 3.4 ns"),
        Transitions => ("ETH-A5", "73.5.3 Table 73-2 (T4)", "a DME page has 51 to 100 transitions"),
        PageWidth => ("ETH-A6", "73.5.3 Table 73-2 (T5)", "the time from the start of one DME page to the start of the next is 338.8 to 339.6 ns"),
        BitPeriod => ("ETH-A7", "73.5.3 (T1)", "the transition position period is 3.2 ns +- 0.01 %, measured over the clock transitions of a page"),
        Randomizer => ("ETH-A8", "73.5.2 Figure 73-2", "the 49th bit of each page is the output of a pseudo-random generator (x^7 + x^3 + 1 or x^7 + x^6 + 1) that advances once per page"),
        BasePage => ("ETH-A9", "73.6 Figure 73-6, 73.6.1, 73.6.4, Annex 28A", "a base page has a defined selector field (00001 for IEEE 802.3), the reserved capability bit C2 and the reserved technology bits A16 .. A22 are zero"),
        Nonce => ("ETH-A10", "73.6.2, 73.6.3", "the echoed nonce is zero while Ack is zero and the partner's transmitted nonce while Ack is one; a new transmitted nonce is generated for each entry to Ability Detect (when the exchange restarts)"),
        Acknowledge => ("ETH-A11", "73.6.8, 73.10.3 (remaining_ack_cnt)", "Ack is set only after at least three consecutive consistent pages were received (ignoring Ack), and the acknowledging codeword is sent at least six times after COMPLETE ACKNOWLEDGE"),
        Priority => ("ETH-A12", "73.7.6 Table 73-5", "the technology the link comes up with is the highest priority technology advertised by both ends (Table 73-5), reserved bits ignored"),
        Fec => ("ETH-A13", "73.6.5.1, 73.6.5.2", "FEC is enabled as 73.6.5 resolves F0 .. F3: for 25G PHYs RS-FEC when either end requests it (not for KR-S / CR-S), else BASE-R when either requests it; for 10 Gb/s per lane PHYs only when both advertise F0 and one requests F1"),
        Arbitration => ("ETH-A14", "73.10.4 Figure 73-11, Table 73-7", "the arbitration state diagram: ABILITY DETECT, ACKNOWLEDGE DETECT, COMPLETE ACKNOWLEDGE, NEXT PAGE WAIT, AN GOOD CHECK with break_link_timer 60 .. 75 ms, autoneg_wait_timer 25 .. 50 ms and link_fail_inhibit_timer"),
        NextPage => ("ETH-A15", "73.7.7.1 Figures 73-7 and 73-8, 28.2.3.4", "next pages: the toggle bit of the first next page is the inverse of D11 of the base page and toggles with every new page, a device without further information sends Null message pages (M = 1, MP = 1, NP = 0) while the partner continues"),
    }
}

rule_enum! {
    /// A 10GBASE-KR link training rule (IDs `ETH-R`), Clause 72.6.10.
    pub enum TrainRule {
        FrameMarker => ("ETH-R1", "72.6.10.2.1 Figure 72-2", "every 548-octet training frame starts with the 32-bit marker 0xFFFF0000 (ones first)"),
        DmeCoding => ("ETH-R2", "72.6.10.2.2", "the control channel is differential Manchester code of 8 UI per cell: a transition at each cell boundary, a mid-cell transition for a one"),
        UpdateField => ("ETH-R3", "72.6.10.2.3 Table 72-4, 72.6.10.2.3.1 .. .3", "the coefficient update field: reserved cells 15:14 and 11:6 are zero, 11 is not a coefficient update, preset is not sent with initialize or increment / decrement and initialize not with increment / decrement"),
        StatusField => ("ETH-R4", "72.6.10.2.4 Table 72-5", "the status report field: reserved cells 14:6 are zero"),
        Pattern => ("ETH-R5", "72.6.10.2.6 Figure 72-3, Equation 72-1", "the training pattern is 4094 bits of PRBS11 (1 + x^9 + x^11) followed by two zeros, 512 octets"),
        Handshake => ("ETH-R6", "72.6.10.2.3.3, 72.6.10.2.5 Figure 72-6", "an increment / decrement / preset / initialize request continues until the partner's status shows updated, maximum or minimum, then the request returns to hold, and the status reverts to not_updated once the request is hold (response time of 2 frames: defined here)"),
        RequestSequence => ("ETH-R7", "72.6.10.2.3.1, 72.6.10.2.3.2, 72.6.10.2.3.3", "a new preset, initialize, increment or decrement request is sent only after the incoming status of the coefficient reverted to not_updated (preset and initialize only when all of them are not_updated)"),
        FrameLock => ("ETH-R8", "72.6.10.4.1 Figure 72-4", "frame_lock follows the frame lock diagram: set after 2 consecutive good markers, cleared after 5 consecutive bad ones, a bad marker while not locked slips"),
        Training => ("ETH-R9", "72.6.10.4.2 Figure 72-5, 72.6.10.3.2", "the training state diagram: TRAINING_FAILURE after max_wait_timer (500 ms +- 1 %) without reaching SEND_DATA, wait_timer of 100 .. 300 frames in LINK_READY"),
    }
}
