// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Rule enum of the PAM4 link training of Clause 136 (50GBASE-CR / KR, 100GBASE-CR2 / KR2, 200GBASE-CR4 / KR4) and its Clause 162 / 163 variant (100GBASE-CR1 / KR1,
//! 200GBASE-CR2 / KR2, 400GBASE-CR4 / KR4; re-exported from `rules`). Section numbers are those of IEEE Std 802.3-2022 (Clause 136) and IEEE Std 802.3ck-2022 (Clauses 162, 163).

use periph::rule_enum;

rule_enum! {
    /// A PAM4 link training rule (IDs `ETH-K`), Clause 136.8.11 with the exceptions of 162.8.11 (Clause 163.8.11 is "identical to that of 162.8.11"). K1 .. K8 judge the training frames of one
    /// direction, K9 .. K13 the control / status handshake of a link, K14 .. K23 the receive-side diagrams and timers of a PMD control function.
    pub enum Train136Rule {
        Marker => ("ETH-K1", "136.8.11.1.1, Figure 136-3", "a training frame starts with the frame marker: a run of 16 PAM4 symbols \"3\" followed by a run of 16 symbols \"0\""),
        Dme => ("ETH-K2", "136.8.11.1.2 a), b), c)", "the control and status fields are differential Manchester coded in cells of 8 UI: a 0 / 3 transition at the start of each cell, a mid-cell transition for a one, none for a zero; only the symbols 0 and 3 are used"),
        ControlField => ("ETH-K3", "136.8.11.2 Table 136-9, 162.8.11 Table 162-9", "the reserved bits of the control field are transmitted as 0 and no reserved code of the initial condition, modulation and precoding, or coefficient select field is sent (162.8.11: c(-3) and presets 4 and 5 added)"),
        StatusField => ("ETH-K4", "136.8.11.3 Table 136-10, 162.8.11 Table 162-10", "the reserved bits of the status field are transmitted as 0 and no reserved code of the modulation and precoding status, coefficient select echo or coefficient status field is sent"),
        Parity => ("ETH-K5", "136.8.11.3.5", "the parity bit (status bit 7) makes the parity of the 32 bits of the control and status fields even"),
        Pattern => ("ETH-K6", "136.8.11.1.3 Figure 136-4, Table 136-8", "the training pattern is the 16 382 PAM4 symbols of the PRBS13 generator of the selected polynomial and seed, in PAM2, PAM4 (Gray coded, 120.5.7.1) or precoded PAM4 (135.5.7.2, precoder state 0 at the start) form"),
        ZeroPad => ("ETH-K7", "136.8.11.1.4", "two \"0\" symbols follow the training pattern"),
        PatternMode => ("ETH-K8", "136.8.11.1.3, 136.8.11.5, 136.8.11.6", "the modulation and precoding mode of the pattern is PAM2 in the first frame (INITIALIZE) and afterwards the mode of the status field of that frame or of the next frame (the pattern changes before local_tp_mode confirms it)"),
        FrameLockBit => ("ETH-K9", "136.8.11.3.3, PC5", "the receiver frame lock bit is 0 until the transmitting node's receiver has local_tf_lock (two valid markers, Figure 136-8)"),
        InitialCondition => ("ETH-K10", "136.8.11.4.1, 136.8.11.4", "the initial condition request process: a preset is requested with coefficient request hold, kept until the status is updated, then individual control with hold is sent and no new request starts until both statuses are not updated"),
        CoefRequest => ("ETH-K11", "136.8.11.4.3, 136.8.11.4", "the coefficient update request process: select and request stay unchanged until the status is not not_updated with the echo of the select, then hold until the status is not_updated before the next request of the coefficient"),
        Response => ("ETH-K12", "136.8.11.4.2, 136.8.11.4.4 Figure 136-9, 162.8.11 b)", "the status field follows the coefficient update state diagram and UPDATE_IC / UPDATE_C: updated, at limit, equalization limit, not supported, the select echo, back to not_updated on hold"),
        HandshakeTime => ("ETH-K13", "136.8.11.6, PC7", "while the transmitted receiver frame lock bit is 1 a new request (a control field that differs from the preceding one) is acknowledged by a transmitted frame within less than 2 ms"),
        FrameLockFsm => ("ETH-K14", "136.8.11.7.5 Figure 136-8", "local_tf_lock follows the training frame lock diagram: set after 2 consecutive valid markers, cleared and SLIP after 5 consecutive invalid ones, an invalid marker while not locked slips (good_markers = 2 read as at least 2: defined here)"),
        PmdState => ("ETH-K15", "136.8.11.7.5 Figure 136-7, 162.8.11 g)", "the PMD control state follows Figure 136-7: INITIALIZE, SEND_TF, TRAIN_LOCAL, TRAIN_REMOTE, LINK_READY, SEND_DATA, TIMEOUT, QUIET, TRAINING_FAILED with the transmit mode of each (one transition per frame: defined here)"),
        MaxWait => ("ETH-K16", "136.8.11.7.3, 162.8.11 e) (12 s; the tolerance of 136.8.11.7.3 applied: defined here)", "max_wait_timer: 3 s +- 2 % from the entry to TRAIN_LOCAL (Clause 162 / 163: 12 s); TIMEOUT is entered from TRAIN_LOCAL and TRAIN_REMOTE when it is done and not before"),
        Holdoff => ("ETH-K17", "136.8.11.7.3, Figure 136-7", "holdoff_timer: 80 ms +- 2 % from the entry to TIMEOUT or QUIET before QUIET / TRAINING_FAILED are entered"),
        WaitTimer => ("ETH-K18", "136.8.11.7.3, Figure 136-7", "wait_timer: between 25 us and 125 us from the entry to LINK_READY before SEND_DATA is entered"),
        LostLock => ("ETH-K19", "136.8.11.7.1 (lost_training_lock), Figure 136-7", "lost_training_lock: with use_quiet_in_training, TRAIN_LOCAL and TRAIN_REMOTE go to QUIET when local_tf_lock has been false continuously for 20 ms and not before"),
        RemoteRuns => ("ETH-K20", "136.8.11.7.1 (remote_rx_ready, remote_tf_lock)", "remote_tf_lock and remote_rx_ready are not set to TRUE until at least three consecutive received training frames have the bit asserted"),
        LockDeadline => ("ETH-K21", "162.8.11 f) (\"expected\", checked as a limit: defined here)", "a Clause 162 / 163 receiver asserts local_tf_lock within 275 ms from the start of a compliant signal with valid training frames"),
        Precoding => ("ETH-K22", "136.8.11.7.5, PC9, PC10, 135.5.7.2", "entering SEND_DATA with local_tp_mode (remote_tp_mode) precoded makes the PMA transmit (receive) precoded data: the precoder enables follow the modulation and precoding of the status and request"),
        Quiet => ("ETH-K23", "136.8.2, 136.8.11.7.2 TRANSMIT(QUIET), 162.8.11 g)", "the transmit mode follows the state: TRANSMIT(TRAINING) from SEND_TF through TIMEOUT, TRANSMIT(QUIET) in QUIET (transmitter off, no training frames), TRANSMIT(DATA) in SEND_DATA"),
    }
}
