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
| OC-DL-41 | PmDead | DL 3.1 | DL 2.0 7.2 Note 1, 5.1.10 | after a switch message (1000 / 1001) a transmitter sends dead cycles for the time one flit takes at x4 width (5120 ps) before the running width message; a good idle or replay flit inside that time ends the dead cycles early |
| OC-DL-42 | PmInit | DL 3.1 | DL 2.0 7, 7.1, 7.2 | power management is always initiated by the host: a device sends a switch or wake message (1000, 1001, 0100, 0101) only to answer the one the host sends |
| OC-DL-43 | PmEcho | DL 3.1 | DL 2.0 7.1, 7.2, defined here (window) | the device answers a switch or wake message of the host with the same message within the echo window (64 flit times, defined here) |
| OC-DL-44 | RecalSeq | DL 3.1 | DL 2.0 7.3 | the host starts every recalibration with Recal Info 10 or 11, alternating with the previous one, and leaves it (back to 00 / 01) only after the device has sent 00 again |
| OC-DL-45 | RecalLane | DL 3.1 | DL 2.0 7.3 | while it is not recalibrating the host sends Recal Info 01 when the next lane to recalibrate is lane 0 (every 8th recalibration on x8, every 4th on x4 OL) and 00 otherwise |
| OC-DL-46 | PmRecalExcl | DL 3.1 | DL 2.0 7, 7.3 | a width change (switch or wake message) is not started while a recalibration is in progress and a recalibration is not started while a width change is in progress |
| OC-DL-35 | SyncHdr | DL 3.0 | DL 2.0 10.1 | a 64/66 block starts with a 2-bit sync header: '10' for a control block (training sets, deskew marker), '01' for a data block (with error detection per lane enabled '00' and '11' are also legal, see OC-DL-36); never anything else |
| OC-DL-36 | LaneParity | DL 3.0 | DL 2.0 10.2 | with error detection per lane enabled the sync header of a data block is '01' when the previous 64 bits of the lane (before scrambling) had an even number of ones, otherwise '00' and '11' alternate; the first data header after training is '01' |
| OC-DL-37 | Scrambler | DL 3.0 | DL 2.0 2.3, 10.3, Figure 10-1 | after PHY training every 64/66 payload is scrambled with the PRBS23 stream of Figure 10-1 (headers are not): a lane's stream locks on a TS1 block, runs on without a reset through retraining and the blocks descramble to what the DL sent |
| OC-DL-38 | LaneMux | DL 3.0 | DL 2.0 2.8, 2.9, Tables 2-12, 2-13, 2-14, 2-21 | flit bytes travel on the lanes as the table of the lane width in use says (x8: Table 2-12; half width outside / inside lanes: Tables 2-13 / 2-14), lane l on physical lane 7 - l when the lanes are reversed (Table 2-21) |
| OC-DL-39 | LaneSkew | DL 3.0 | PHY25 Table 4-1, PHY32 Table 4-1, defined here (limits per direction) | the lane to lane skew of a transmitter is at most 10 UI for the host (25G; 12.5 UI at 32G) and 64 UI for an endpoint (the endpoint transmit skew allowance of the host receive budget of 132 UI) |
| OC-DL-40 | RxSkew | DL 3.0 | PHY25 Table 4-1 (TCH_SKEW_Host_RX), PHY32 Table 4-1 | the skew between the lanes at the receiver input, channel included, is at most 132 UI, which is what the receiver's deskew must handle |

## Transaction layer (OC-TL)

`Since` is the first TL revision with the rule (all three revisions of the specification on disk have every rule; what changed is in `history.md`). Tests: `tests/tl_rules.rs` (negative, at-limit, picosecond-exact), `tests/tl_faults.rs` (fault knobs of the host / AFU models), `tests/tl_exchange.rs` (clean exchange, 3 revisions x 20 seeds).

| ID | Name | Since | Source | Rule |
|----|------|-------|--------|------|
| OC-TL-1 | Opcode | TL 3.0 | TL 2.2 .. 2.5, Table 2-1 | the opcode of every packet of a control flit is an operation of the sending stream (host: TL commands and responses, device: TLX commands and responses) that the revision defines, x'00' being the nop |
| OC-TL-2 | Slots | TL 3.0 | TL 5.1.2, 6 | a packet occupies the slots of one location of the control flit's template and its slot count does not exceed the size of that location (a smaller packet may sit in a larger location) |
| OC-TL-3 | Template | TL 3.0 | TL 6, 6.1, 6.2 | the TL template field names a template the revision defines (x'00' .. x'03' in TL 3.0, x'00' .. x'0B' in TL 3.1 and 4.0) that the receiver supports; every receiver supports x'00' |
| OC-TL-4 | Reserved | TL 3.0 | TL 6 | the reserved slots of a template (unused control flit slots) are zero |
| OC-TL-5 | CreditSlot | TL 3.0 | TL 2.4 return_tlx_credits, 2.5 return_tl_credits, 6.1 | a credit return packet sits only in slots 1:0 of a template that has a location of two or more slots there, and the two-slot location of template x'00' holds only a nop or a credit return |
| OC-TL-6 | VcCredit | TL 3.0 | TL 3, 3.1 | a packet is sent only when a credit of its virtual channel is available; every packet except nop and the credit returns uses one, credits come from the return packets of the other side |
| OC-TL-7 | DcpCredit | TL 3.0 | TL 3, 3.2, 5.1.3 | a packet with immediate data needs one data credit of its pool per 64-byte data flit, obtained atomically with the virtual channel credit |
| OC-TL-8 | CreditMax | TL 3.0 | TL 3.1.3, 3.2.3, Tables 3-1, 3-2 | no virtual channel or data credit pool holds more than 64K - 1 credits (16-bit counter) |
| OC-TL-9 | CreditPool | TL 3.0 | TL 3.1.1, 3.1.2, 3.2.1, 3.2.2, return_tlx_credits, return_tl_credits | a credit return returns credits only for the virtual channels and data credit pools its direction has in the revision (TLX VC {0, 3} / {0, 2, 3}, TL VC {0, 1} / {0, 1, 2}, TLX DCP {0, 3} / {0, 2, 3}, TL DCP {0, 1}); the other fields are reserved |
| OC-TL-10 | DataRun | TL 3.0 | TL 5.1.1, 5.1.3 | the data run length of a control flit equals the number of 64-byte data flits its packets bring, in packet order (at most 8) |
| OC-TL-11 | TagMatch | TL 3.0 | TL 2.1, 2.4, 2.5, Table 2-1 (CAPPTag) | a device response carries the CAPPTag of an outstanding host command of the matching kind (read responses for rd_mem / pr_rd_mem / config_read, write responses for write_mem / pr_wr_mem / config_write); none answers a command twice |
| OC-TL-12 | TagReuse | TL 3.0 | TL Table 2-1 (CAPPTag retirement recommendation), defined here | a host does not reuse a CAPPTag while a command with that tag is outstanding (the specification says should) |
| OC-TL-13 | Dlength | TL 3.0 | TL 2.1, Table 2-1 (dLength, dPart) | a response has dLength 01 / 10 / 11 and a dPart that is a multiple of its length inside the command's block; the responses to one command cover it exactly once; partial and configuration commands are answered with dLength 01 and dPart 00 |
| OC-TL-14 | Rate | TL 3.0 | TL 6.3, defined here (measured from the last non-null control flit) | after a control flit the receiver's control-flit rate capability n forbids another non-null control flit for n flit times; the gap holds data flits or null control flits (template x'00' with a nop) |

### Operation table (generated from the specifications by `tools/opencapi/gen_tl_ops.py` into `src/tl_ops.rs`)

| Group | TL 3.0 | TL 3.1 | TL 4.0 |
|-------|--------|--------|--------|
| host commands (TL) | 10 | 13 | 22 |
| host responses (TL) | 9 | 11 | 17 |
| device commands (TLX) | 23 | 23 | 55 |
| device responses (TLX) | 6 | 9 | 14 |

Templates: TL 3.0 x'00' .. x'03'; TL 3.1 and 4.0 x'00' .. x'0B'. Credits: VC / DCP counters are 16 bit (max 64K - 1); return packets carry 4-bit VC and 6-bit DCP fields.
