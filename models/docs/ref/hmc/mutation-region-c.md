<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# HMC region-mode survivors, lane C: pkt.rs, phy.rs, chk.rs

Scope of lane hmcsurvC: the 199 survivors of `pkt.rs` (68), `phy.rs` (60) and `chk.rs` (71) in `tools/hmc/mutation-survivors.tsv`. New tests: `crates/hmc/tests/mut_region_c.rs` (stage 1 for the three files in `tools/hmc/mutate.sh`).
Re-run: `ONLY="chk pkt phy" OUT_DIR=<scratch> tools/hmc/mutate.sh region` (copy `tools/hmc/mutation-explained.tsv` into `OUT_DIR` first: the driver reads the explained list from `OUT_DIR`). The final confirmation is the full suite (no `--stage1-only`): every argued row is SURVIVED, not SURVIVED1.

## Result

Full run (`ONLY="chk pkt phy"`, full suite, 8 workers): 1103 mutants, 1030 killed, 17 compile-fail, 56 survived = all argued below (rows in `mutation-explained.tsv`), 0 timeouts, `unexplained: 0`. The 199 rows of the three files are removed from `mutation-survivors.tsv` (118 rows of cube, addr, atomic, mem, crc remain).

## Tests added (mut_region_c.rs)

* pkt.rs: every header and tail field of both revisions at its figure bits (HMC 2.1 Figures 14 .. 18, Tables 12 .. 15; revision 1.1 layout of README section 2): all-ones write from zero, zero write into all-ones, read of exactly the field bits, other word untouched; LNG / DLN by revision; `Packet::new` lengths (NULL 0, RD_RS 1, MD_RD_RS 2, WR256 17 FLITs, zeroed data and tail); wire bytes and FLITs; CRC field excluded from the CRC (all four bytes, no more), byte below it covered, NULL FLIT CRC 0, Good / Poisoned / Bad; RTC codes (Table 16); IRTRY flag bits.
* phy.rs: an independent per-lane scrambler (`Gen`, from `phy::seed` and `Lfsr`) drives `LineChk` with hand-built TS1 streams: lane field table (Table 7 note 1), sequence from any start, wrap mod 16, hold 1 / 2 / 0 (floored to 1), wrong field / upper byte on lane 0, lane reversal needs 0xC on lane 0 AND 0x3 on lane 15, run length (the 101st digit, lane isolated), `Tx` quirks (PH2 lanes 0 and 1, PH4 lane 5 field 0x9, sequence skip after the 5th character, PH5 toggles from the second training, defective generator only on training beats and not on a data FLIT before TS1), 32-bit register mask, idle beat returns 0, PRBS beat ignores data.
* chk.rs: `ChkCfg::new` defaults; TS1 hold per direction through `beat_line`; known-zero beats (PRBS alone finds a defective generator; TS1 never; first packet within 31 NULLs after TS1 is zero data, the 32nd is not); TS1 on an active link; the cube's TS1 deadline measured from the host's FIRST TS1 and judged at the TS1 beat; deadline de-duplication per (rule, condition) and one-pass examination of all pending deadlines (exact violation times); IRTRY streams of 6 in both revisions, a stream ended by a kind change after one packet; replay start after the RRP (RRP 1 retires one packet, RRP 0 none), retry buffer of 510 one-FLIT packets, `stats.replayed`; first TRET only at the first training; reset returns both directions to power-on; LxTXPS rise needs PRBS (not idle, not TS1); MODE request stays outstanding until its own response; non-functional response matching; request / response / atomic / reads_checked / packet statistics against the independent packet log; error abort starts no second retry.

## Equivalent mutants (rows in tools/hmc/mutation-explained.tsv, ids copied from the driver)

* C1 pkt.rs 35, 40: the `n == 64` branch of `put` / `get` is never taken (widths <= 34).
* C2 pkt.rs 83: revision 1.1 `set_lng` 5-bit write; the DLN write overwrites bit 11.
* C3 pkt.rs 118, 121: CUB width 4 reaches bit 64 of a u64, which does not exist.
* C4 pkt.rs 140, 143: CRC width 33, same reason.
* C5 pkt.rs 248: `with_capacity` hint.
* C6 pkt.rs 311: `rtc_code_for` loop start: code 0 gives the initial value.
* C7 pkt.rs 50 (hdr initial): `set_cmd` overwrites bit 0. (The data initial value of the same line is killed: data FLITs start at zero.)
* K1 chk.rs 174, 336, 355: phases 0 and 1 are indistinguishable.
* K2 chk.rs 289: any k other than 0, 1, 2 takes the NULL arm.
* K3 chk.rs 337: `nulls` is reset when phase 4 is entered and read only in phase 4.
* K4 chk.rs 340 (== and guard): which direction clears which training instants is irrelevant when both directions retrain together; only a one-sided idle differs, outside the link model (domain-equivalent, not an identity).
* K5 chk.rs 357: `txps_prbs` is an empty function.
* K6 chk.rs 364: `nulls < u32::MAX` versus `<=` differs only at 2^32 NULL FLITs.
* K7 chk.rs 405: a digit in a message text.
* K8 chk.rs 580: the kind code value of ClearErrorAbort.
* K9 chk.rs 588: `irtry_len > 0` versus `>= 0`: `end_irtry` returns at once for an empty stream.
* K10 chk.rs 695: the guarded block is empty.
* K11 chk.rs 723: `expects_response` only matters together with `exp.cmd != ERROR`; a golden execution of a posted request is None (asserted by `chk_invariants_behind_the_equivalence_arguments`, which also asserts that no revision 2 request has a code below 0x40 and that no command is newer than revision 2: this is why chk.rs 496 `since <= 1 / 2` needs no row, it is killed or never differs).
* P1 phy.rs 71: seed constants and `| 1` ("defined here": nonzero, inside the register, different per lane, all asserted).
* P2 phy.rs 174: `Tx::new` initial `nbeats`, `last_k`, `ts_chars` (overwritten before the first read). The observable `trainings` initial value is killed.
* P3 phy.rs 214: `[0u8; LANES]` initial value, overwritten.
* P4 phy.rs 235, 350, 369: `last_k` reset to 1 instead of 0 (only compared with 2).
* P5 phy.rs 257: `k == 1` disjunct is redundant (plain is 0 for PRBS beats).
* P6 phy.rs 327, 328, 330: `LineChk::new` initial `ts_chars`, `ts_first_seq`, `last_k`; the observable counters `trainings`, `ts1_chars` are killed.
* P7 phy.rs 385: `run_len > 0` versus `>= 0`.
* P8 phy.rs 405: loop start; the dropped bit is shifted out at once.
* P9 phy.rs 409: `seen` is only tested with `< n`.
