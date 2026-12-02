<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# USB 3.x rule revisions

Generated from `usb3::rev::HISTORY` by `crates/usb3/tests/catalogue.rs`. A checker holds the link to a `Rev` (`CheckCfg::rev`, `Checker::set_rev`; the Carcilator runs take `+USB3_REV=<name>`): `Rev::BASE` is USB 3.2 Revision 1.0 (2017-09-22, no ECN), `Rev::R1_1` is Revision 1.1 as printed, `Rev::LATEST` (the default) adds the documents R1.1 does not carry; one document at a time can be added with `Rev::with`. The table lists the rules whose text or limit differs between revisions; every other rule is identical in all of them. Each row has a test that runs the same stimulus under the revisions that accept it and the ones that do not (`tests/versions.rs`) and a Carcilator pair where the difference is visible at the PIPE pins (README 13).

| Rule | Revision history |
|---|---|
| U3-G9 | R1.0: in Polling.RxEQ a port shall transmit a SKP OS once every 128 TSEQ ordered sets (6.8.1); Gen2-SKP-OS-in-Polling.RxEQ: no more frequent than once every 128 TSEQ ordered sets; a port may also insert none |
| U3-G7 | R1.0: a partially nullified DPP may fill with idle symbols and may invalidate its CRC-32 (7.2.1.2.2); SSP-Partially-Nullified-DPP-CRC32: it shall invalidate the CRC-32 field |
| U3-X10 | R1.0: no rule: R1.0 and R1.1 say nothing about a Retry request answered by NRDY (8.12.1.2); NRDY-ERDY-Behavior: an NRDY, or the Deferred bit, in answer to an ACK with Retry cancels the retry: the next ACK TP to the endpoint has no Retry bit |
| U3-T7 | R1.0: no rule: a receiver may check symbols 14 and 15 of a TS ordered set and treat one with odd values as invalid (6.4.1.2.2); TSx-Symbols-14-15-No-Check: receivers shall not check symbols 14 and 15: a port that receives TS1 with odd symbols 14 / 15 goes on to TS2 within 16 TS1 after the 8 consecutive ones |
