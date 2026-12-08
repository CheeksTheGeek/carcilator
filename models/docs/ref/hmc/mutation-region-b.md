<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# HMC region-mode survivors, lane B: link.rs

Scope of lane hmcsurvB: the 83 survivors of `link.rs` in `tools/hmc/mutation-survivors.tsv` (production code, lines 1-483 of `crates/hmc/src/link.rs`).
Re-run: `ONLY=link MUT_EXTRA=--stage1-only OUT_DIR=<scratch> tools/hmc/mutate.sh region` (copy `tools/hmc/mutation-explained.tsv` into `OUT_DIR` first; the driver reads the explained list from `OUT_DIR`).
Stage 1 for link.rs in `tools/hmc/mutate.sh` is now `link_flit,rules_lk,rules_lk2` (`crates/hmc/tests/link_flit.rs`, 29 tests, 0.01 s).

## Harness trap fixed

`Sim::packets` (tests/common) read LNG as 5 bits. HMC 2.1 Table 12 / 14 header: LNG[11:7] (5 bits). The revision 1.1 layout (README section 2, openHMC) is LNG[10:7] and DLN[14:11], so bit 11 is DLN[0] and a 5-bit read misparses every 1.1 packet with an odd DLN (all 1-FLIT reads). `packets()` now masks by revision. No existing test used it with revision 1.1 (the only 1.1 users, clean.rs and rules_pk/rules_phy, never call `packets`); `sim_packets_reads_the_lng_field_of_the_revision` fails with the old mask (33 packets instead of >100 on H2C) and passes now.

## Result

| mutants | killed | equivalent (below) | unexplained |
|---|---|---|---|
| 221 | 213 | 8 | 0 |

## Tests added (link_flit.rs, all cite HMC 2.1 Link Layer, Packet Flow Control, Link Retry)

* Harnesses: single ends driven FLIT by FLIT (the test is the peer: hand-built, sealed IRTRY / PRET / TRET FLITs, corrupted by a bit flip) and `Pair`, two ends back to back with a CRC error injected into the n-th non-NULL FLIT of a direction, and a dead-direction cut.
* Retry buffer full: the transmitter stops one FLIT short of the buffer (510 of 512 FLITs in 2.1, 254 of 256 in 1.1; saved + LNG + 1 < size), for LNG 1 and 5 and for the TRET path; FRP wraps modulo 512 / 256.
* Retry timer: first expiry exactly `retry_timeout - 1` clocks after the first StartRetry stream (timer counts from the abort), then every period; `retry_limit` attempts then `failed` at the next expiry (limits 0, 1, 2, 3, 4; defaults 1536 / 3 checked at 6143 clocks); a cleared abort gives the next abort a full allowance.
* IRTRY counts: the slave acts at exactly `irtry_rx` consecutive StartRetry (or ClearErrorAbort) IRTRY packets (thresholds 1, 2, 3, 4); NULL FLIT, good packet, other flag, CRC error all restart the count; each abort cause (CRC, SEQ, LNG) leaves both counters at 0; RRP extraction from IRTRY packets inside and outside an abort. The transmit count: `irtry_tx` 6 IRTRY packets per stream; Pair test with `irtry_tx` 2 below the peer's `irtry_rx` 3 never recovers (link fails), 3 recovers.
* Replay: contiguous clear stream then the saved packets in order, tag / SEQ / FRP kept, RRP refreshed, CRC recomputed; acknowledgements during the replay; both new-before-replay quirk edges (7 saved fires, 8 saved waits), replay_alter, replay_seq_add (mod 8).
* LNG: 0 and 18..31 abort, 17 is a packet; tokens (exactly enough), open loop mode, RTC caps (64 / 31).

## Equivalent mutants (rows in tools/hmc/mutation-explained.tsv)

* L1 line 150 `asm_len: 0` initial value: assigned when a packet starts, before any read.
* L2 line 154 `clear_cnt: 0` initial value: compared only together with `error_abort`, which is entered only through `abort()` (resets it), and every NULL, packet or StartRetry resets it earlier.
* L3 lines 155, 156, 490, 491 `timer` / `attempts`: advanced and read only while `error_abort`; `abort()` resets both on entry, so the initial values and the values left by a cleared abort are never observed.
* L4 line 206 `n.min(64)` -> 65: `rtc_code_for(65) == rtc_code_for(64) == 7`.
* L5 line 471 guard: both branches execute the same `take_rrp`.

The mutants of `abort()` (`timer = 0`, `attempts = 0`, `start_cnt = 0`, `clear_cnt = 0`, `stat_retries += 1`) are NOT equivalent and are killed (timer / attempts by the exact expiry clocks, the counters by the per-cause tests).
