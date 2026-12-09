// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The DL rule catalogue (`OC-DL-*`). Source cited as "DL 2.0 <section>" (OpenCAPI Data Link Layer Architecture Specification version 2.0, 9 July 2020, which covers DL 3.0,
//! 3.1 and 4.0) or "defined here" for numbers and choices the text leaves open. `docs/ref/opencapi/rules.md` is generated from this enum by `tests/catalogue.rs`.
//! The TL rules (`OC-TL-*`) live in `tlrules.rs`.

use periph::rule_enum;

rule_enum! {
    /// An OpenCAPI data link layer rule.
    pub enum Rule {
        // ---- framing and CRC ----
        Crc => ("OC-DL-1", "DL 2.0 4.1, Figure 4-1, 9", "the 36-bit CRC of a control flit covers that flit and all data flits since the last control flit, the CRC of a DL-to-DL flit covers only that flit; a transmitted flit carries the value that makes the register of Figure 4-1 end at zero"),
        RunLen => ("OC-DL-2", "DL 2.0 4.10, 5.1, 5.2, 5.3", "the data run length of a flit is 0 .. 8 (control flit), x'A' (replay) or x'F' (idle); x'9' and x'B' .. x'E' are reserved and never sent"),
        Frame => ("OC-DL-3", "DL 2.0 3, 4.10", "a control flit with data run length n is followed by exactly n data flits without a gap or a DL-to-DL flit in between (a replay flit without NACK may interrupt, see OC-DL-10), then by a control flit or a DL-to-DL flit"),
        Stall => ("OC-DL-4", "DL 2.0 4.6, 5.1, 5.1.6, 5.1.11", "after a flit with data stalled set the next flit is a DL-to-DL flit; an idle flit that ends a stall has data stalled clear and a stalled data run length equal to the data flits still owed (1 .. 8), while the stall continues it has stalled data run length 0"),
        ShortFlit => ("OC-DL-5", "DL 2.0 4.7, 4.7.1, 5.1.7", "short flit next is set only when short idles are enabled and is followed by a 16-byte idle flit, a flit after short flit next clear has the normal 64-byte length"),
        ShortPrefix => ("OC-DL-6", "DL 2.0 4.7.1, 5.2", "with short idles enabled every replay sequence except the initial one after (re)training is preceded by three short idle flits with short flit next set and one with it clear"),
        // ---- replay ----
        ReplayMin => ("OC-DL-7", "DL 2.0 2.3, 5.2, 9", "a replay sequence (with or without NACK) consists of at least nine consecutive replay flits"),
        ReplayLast => ("OC-DL-8", "DL 2.0 5.2.12, 5.2.15", "the starting sequence number of the penultimate and the last replay flit of a sequence are the same"),
        ReplayStartSeq => ("OC-DL-9", "DL 2.0 5.2.12, 5.2.15, 9", "the starting sequence number of a replay flit without NACK is the position of the transmitter's acknowledge pointer, with NACK it is the sequence number of the next TL flit the transmitter sends"),
        PrevRunLen => ("OC-DL-10", "DL 2.0 5.2.10, 6.2", "the previous command run length of a replay flit is 0 .. 8 and equals the number of data flits that follow the replay sequence before the next control flit"),
        AckOver => ("OC-DL-11", "DL 2.0 4.2", "the ACK counts a side transmits never add up to more TL flits than the receiver has accepted in whole frames with good CRC, and flits received while replay is pending are not acknowledged"),
        AckLate => ("OC-DL-12", "DL 2.0 4.2, defined here (window)", "a TL flit accepted in a whole frame is acknowledged (ACK count or replay acknowledge sequence number) within the ACK window (32 flit times, defined here)"),
        AckSeq => ("OC-DL-13", "DL 2.0 5.2.13, 5.2.17", "the acknowledge sequence number of a replay flit is the receiver's sequence count: the last sequence number received (DL 3.0 / 4.0, 16 bit) or the next one required (DL 3.1, 12 bit)"),
        ReplayData => ("OC-DL-14", "DL 2.0 9, 9.2", "after a replay sequence without NACK the transmitter resends the TL flits of its replay buffer from the acknowledge pointer, in order and with their original TL content"),
        NackStart => ("OC-DL-15", "DL 2.0 5.2.5, 6.1, 9, defined here (window)", "a side whose receiver found a CRC error starts a replay sequence with NACK within the NACK window (14 flit times, defined here) of the end of the flit that exposed the error"),
        NackSpurious => ("OC-DL-16", "DL 2.0 5.2.5, 6.1", "NACK is set only in the replay flits that report a CRC error found by the receiver of the same side"),
        ReplayAnswer => ("OC-DL-17", "DL 2.0 6.2, 9, defined here (window)", "a side that received a replay flit with NACK and good CRC sends a replay sequence without NACK within the replay window (32 flit times, defined here)"),
        FwdProgress => ("OC-DL-18", "DL 2.0 9, defined here (timeout)", "a side whose TL flits stay unacknowledged, or whose receiver stays in replay pending, for longer than the forward progress time (programmable) retrains the link"),
        BufFull => ("OC-DL-19", "DL 2.0 4.6, 9.1, 9.2", "the number of TL flits sent and not yet acknowledged never exceeds the depth of the replay buffer"),
        // ---- training ----
        TrOrder => ("OC-DL-20", "DL 2.0 2.1, 2.3, Figure 2-2", "the transmitter steps through zeros, A, B, sync, TS1, TS2, TS3, replay flits; the only backward moves are to TS1 (retraining) and to zeros / A (reset)"),
        PatB => ("OC-DL-21", "DL 2.0 2.1, Table 2-1", "pattern B is x'FFFF0000' inserted after every 30 .. 48 repeats of x'FF00'"),
        PatTime => ("OC-DL-22", "DL 2.0 2.1, Figure 2-2 (programmable 1 us .. 16 ms)", "a lane moves from A to B (and from B to sync) only after it received A (B) for the programmable time of 1 us .. 16 ms, or after it received the next pattern"),
        Sync => ("OC-DL-23", "DL 2.0 2.1, Figure 2-2", "the sync pattern is sent once and is followed by the first training set"),
        TsFormat => ("OC-DL-24", "DL 2.0 2.3, Table 2-2", "TS1, TS2, TS3 and deskew blocks have the byte patterns of Table 2-2 (x'4B' in byte 0, x'4A' / x'45' / x'41' / x'1E' fill)"),
        Deskew => ("OC-DL-25", "DL 2.0 2.4, Table 2-2", "a deskew marker is sent as every 32nd block of the training sets and no other block is a deskew marker"),
        DeskewFields => ("OC-DL-26", "DL 2.0 2.4, Tables 2-5, 2-6, 8-1", "the deskew marker carries a defined version number (0 .. 6, 8 .. 10), at least one capable lane width, a lane number below 8, and x4 OL capability only in DL 3.1"),
        Ts1Exit => ("OC-DL-27", "DL 2.0 2.3, 2.4, Figure 2-2", "TS2 is sent only after eight deskew markers with identical configuration have been received"),
        Ts2Exit => ("OC-DL-28", "DL 2.0 2.3, Figure 2-2", "TS3 is sent only after eight TS2 or eight TS3 blocks have been received"),
        Ts3Exit => ("OC-DL-29", "DL 2.0 2.3, Figure 2-2", "the first replay flit follows TS3 only after eight TS3 blocks or a 64/66 data block have been received"),
        GoodLane => ("OC-DL-30", "DL 2.0 2.3, Tables 2-3, 2-4", "bits 5 and 4 of the good-lane byte of TS2 / TS3 (x8 capable, x4 OL capable) are mutually exclusive and one is set; x4 OL is DL 3.1 / 4.0 only"),
        Version => ("OC-DL-31", "DL 2.0 8, Table 8-2", "TS2 is not sent when the version numbers exchanged in the deskew markers form a pair Table 8-2 does not support (the link does not train)"),
        // ---- power management and recalibration (DL 3.1) ----
        PmCode => ("OC-DL-32", "DL 2.0 5.1.10, Table 5-3", "the power management message of an idle / replay flit is one of the codes 0000 .. 1001 (1010 .. 1111 reserved) and is 0000 unless power management is enabled"),
        PmSeq => ("OC-DL-33", "DL 2.0 7, 7.1, 7.2, Figure 7-1", "the power management message changes only along the legal width transitions (full to half to quarter and back, each through its switch / wake / ready messages)"),
        Recal => ("OC-DL-34", "DL 2.0 4.3, 7.3, Table 4-3", "Recal Info is sent only by DL 3.1; a device sends 00 unless it echoes the 10 / 11 the host is sending"),
        PmDead => ("OC-DL-41", "DL 2.0 7.2 Note 1, 5.1.10", "after a switch message (1000 / 1001) a transmitter sends dead cycles for the time one flit takes at x4 width (5120 ps) before the running width message; a good idle or replay flit inside that time ends the dead cycles early"),
        PmInit => ("OC-DL-42", "DL 2.0 7, 7.1, 7.2", "power management is always initiated by the host: a device sends a switch or wake message (1000, 1001, 0100, 0101) only to answer the one the host sends"),
        PmEcho => ("OC-DL-43", "DL 2.0 7.1, 7.2, defined here (window)", "the device answers a switch or wake message of the host with the same message within the echo window (64 flit times, defined here)"),
        RecalSeq => ("OC-DL-44", "DL 2.0 7.3", "the host starts every recalibration with Recal Info 10 or 11, alternating with the previous one, and leaves it (back to 00 / 01) only after the device has sent 00 again"),
        RecalLane => ("OC-DL-45", "DL 2.0 7.3", "while it is not recalibrating the host sends Recal Info 01 when the next lane to recalibrate is lane 0 (every 8th recalibration on x8, every 4th on x4 OL) and 00 otherwise"),
        PmRecalExcl => ("OC-DL-46", "DL 2.0 7, 7.3", "a width change (switch or wake message) is not started while a recalibration is in progress and a recalibration is not started while a width change is in progress"),
    }
}
