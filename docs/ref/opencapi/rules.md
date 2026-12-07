<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# OpenCAPI rule catalogue

Generated from the `opencapi::rules::Rule` enum by `crates/opencapi/tests/catalogue.rs` (`OPENCAPI_WRITE_CATALOGUE=1`); the test fails if this file and the enum disagree.
`Since` is the first category with the rule (`DL 3.0`, `DL 3.1`); `Source` is `DL 2.0 <section>` or `defined here`. Every row has negative, at-limit and picosecond-exact tests (`crates/opencapi/tests/rules_flit.rs`, `rules_train.rs`) and a fault knob caught by exactly that rule (`tests/faults.rs`).

## Data link layer (OC-DL)

| ID | Name | Since | Source | Rule |
|----|------|-------|--------|------|
| OC-DL-1 | Crc | DL 3.0 | DL 2.0 4.1, Figure 4-1, 9 | the 36-bit CRC of a control flit covers that flit and all data flits since the last control flit, the CRC of a DL-to-DL flit covers only that flit; a transmitted flit carries the value that makes the register of Figure 4-1 end at zero |
| OC-DL-2 | RunLen | DL 3.0 | DL 2.0 4.10, 5.1, 5.2, 5.3 | the data run length of a flit is 0 .. 8 (control flit), x'A' (replay) or x'F' (idle); x'9' and x'B' .. x'E' are reserved and never sent |
| OC-DL-3 | Frame | DL 3.0 | DL 2.0 3, 4.10 | a control flit with data run length n is followed by exactly n data flits without a gap or a DL-to-DL flit in between (a replay flit without NACK may interrupt, see OC-DL-10), then by a control flit or a DL-to-DL flit |
| OC-DL-4 | Stall | DL 3.0 | DL 2.0 4.6, 5.1, 5.1.6, 5.1.11 | after a flit with data stalled set the next flit is a DL-to-DL flit; an idle flit that ends a stall has data stalled clear and a stalled data run length equal to the data flits still owed (1 .. 8), while the stall continues it has stalled data run length 0 |
| OC-DL-5 | ShortFlit | DL 3.1 | DL 2.0 4.7, 4.7.1, 5.1.7 | short flit next is set only when short idles are enabled and is followed by a 16-byte idle flit, a flit after short flit next clear has the normal 64-byte length |
| OC-DL-6 | ShortPrefix | DL 3.1 | DL 2.0 4.7.1, 5.2 | with short idles enabled every replay sequence except the initial one after (re)training is preceded by three short idle flits with short flit next set and one with it clear |
| OC-DL-7 | ReplayMin | DL 3.0 | DL 2.0 2.3, 5.2, 9 | a replay sequence (with or without NACK) consists of at least nine consecutive replay flits |
| OC-DL-8 | ReplayLast | DL 3.0 | DL 2.0 5.2.12, 5.2.15 | the starting sequence number of the penultimate and the last replay flit of a sequence are the same |
| OC-DL-9 | ReplayStartSeq | DL 3.0 | DL 2.0 5.2.12, 5.2.15, 9 | the starting sequence number of a replay flit without NACK is the position of the transmitter's acknowledge pointer, with NACK it is the sequence number of the next TL flit the transmitter sends |
| OC-DL-10 | PrevRunLen | DL 3.0 | DL 2.0 5.2.10, 6.2 | the previous command run length of a replay flit is 0 .. 8 and equals the number of data flits that follow the replay sequence before the next control flit |
| OC-DL-11 | AckOver | DL 3.0 | DL 2.0 4.2 | the ACK counts a side transmits never add up to more TL flits than the receiver has accepted in whole frames with good CRC, and flits received while replay is pending are not acknowledged |
| OC-DL-12 | AckLate | DL 3.0 | DL 2.0 4.2, defined here (window) | a TL flit accepted in a whole frame is acknowledged (ACK count or replay acknowledge sequence number) within the ACK window (32 flit times, defined here) |
| OC-DL-13 | AckSeq | DL 3.0 | DL 2.0 5.2.13, 5.2.17 | the acknowledge sequence number of a replay flit is the receiver's sequence count: the last sequence number received (DL 3.0 / 4.0, 16 bit) or the next one required (DL 3.1, 12 bit) |
| OC-DL-14 | ReplayData | DL 3.0 | DL 2.0 9, 9.2 | after a replay sequence without NACK the transmitter resends the TL flits of its replay buffer from the acknowledge pointer, in order and with their original TL content |
| OC-DL-15 | NackStart | DL 3.0 | DL 2.0 5.2.5, 6.1, 9, defined here (window) | a side whose receiver found a CRC error starts a replay sequence with NACK within the NACK window (14 flit times, defined here) of the end of the flit that exposed the error |
| OC-DL-16 | NackSpurious | DL 3.0 | DL 2.0 5.2.5, 6.1 | NACK is set only in the replay flits that report a CRC error found by the receiver of the same side |
| OC-DL-17 | ReplayAnswer | DL 3.0 | DL 2.0 6.2, 9, defined here (window) | a side that received a replay flit with NACK and good CRC sends a replay sequence without NACK within the replay window (32 flit times, defined here) |
| OC-DL-18 | FwdProgress | DL 3.0 | DL 2.0 9, defined here (timeout) | a side whose TL flits stay unacknowledged, or whose receiver stays in replay pending, for longer than the forward progress time (programmable) retrains the link |
| OC-DL-19 | BufFull | DL 3.0 | DL 2.0 4.6, 9.1, 9.2 | the number of TL flits sent and not yet acknowledged never exceeds the depth of the replay buffer |
| OC-DL-20 | TrOrder | DL 3.0 | DL 2.0 2.1, 2.3, Figure 2-2 | the transmitter steps through zeros, A, B, sync, TS1, TS2, TS3, replay flits; the only backward moves are to TS1 (retraining) and to zeros / A (reset) |
| OC-DL-21 | PatB | DL 3.0 | DL 2.0 2.1, Table 2-1 | pattern B is x'FFFF0000' inserted after every 30 .. 48 repeats of x'FF00' |
| OC-DL-22 | PatTime | DL 3.0 | DL 2.0 2.1, Figure 2-2 (programmable 1 us .. 16 ms) | a lane moves from A to B (and from B to sync) only after it received A (B) for the programmable time of 1 us .. 16 ms, or after it received the next pattern |
| OC-DL-23 | Sync | DL 3.0 | DL 2.0 2.1, Figure 2-2 | the sync pattern is sent once and is followed by the first training set |
| OC-DL-24 | TsFormat | DL 3.0 | DL 2.0 2.3, Table 2-2 | TS1, TS2, TS3 and deskew blocks have the byte patterns of Table 2-2 (x'4B' in byte 0, x'4A' / x'45' / x'41' / x'1E' fill) |
| OC-DL-25 | Deskew | DL 3.0 | DL 2.0 2.4, Table 2-2 | a deskew marker is sent as every 32nd block of the training sets and no other block is a deskew marker |
| OC-DL-26 | DeskewFields | DL 3.0 | DL 2.0 2.4, Tables 2-5, 2-6, 8-1 | the deskew marker carries a defined version number (0 .. 6, 8 .. 10), at least one capable lane width, a lane number below 8, and x4 OL capability only in DL 3.1 |
| OC-DL-27 | Ts1Exit | DL 3.0 | DL 2.0 2.3, 2.4, Figure 2-2 | TS2 is sent only after eight deskew markers with identical configuration have been received |
| OC-DL-28 | Ts2Exit | DL 3.0 | DL 2.0 2.3, Figure 2-2 | TS3 is sent only after eight TS2 or eight TS3 blocks have been received |
| OC-DL-29 | Ts3Exit | DL 3.0 | DL 2.0 2.3, Figure 2-2 | the first replay flit follows TS3 only after eight TS3 blocks or a 64/66 data block have been received |
| OC-DL-30 | GoodLane | DL 3.0 | DL 2.0 2.3, Tables 2-3, 2-4 | bits 5 and 4 of the good-lane byte of TS2 / TS3 (x8 capable, x4 OL capable) are mutually exclusive and one is set; x4 OL is DL 3.1 / 4.0 only |
| OC-DL-31 | Version | DL 3.0 | DL 2.0 8, Table 8-2 | TS2 is not sent when the version numbers exchanged in the deskew markers form a pair Table 8-2 does not support (the link does not train) |
| OC-DL-32 | PmCode | DL 3.1 | DL 2.0 5.1.10, Table 5-3 | the power management message of an idle / replay flit is one of the codes 0000 .. 1001 (1010 .. 1111 reserved) and is 0000 unless power management is enabled |
| OC-DL-33 | PmSeq | DL 3.1 | DL 2.0 7, 7.1, 7.2, Figure 7-1 | the power management message changes only along the legal width transitions (full to half to quarter and back, each through its switch / wake / ready messages) |
| OC-DL-34 | Recal | DL 3.1 | DL 2.0 4.3, 7.3, Table 4-3 | Recal Info is sent only by DL 3.1; a device sends 00 unless it echoes the 10 / 11 the host is sending |
