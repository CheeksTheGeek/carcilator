<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# USB 3 checkers (crates/usb3 `checker.rs`, crates/usb3-pipe `checker.rs`): mutation report

Method as in `docs/ref/usb2/mutation-report.md` (`tools/mutate/mutate.py`: every `self.flag(Rule::X, ..)` / `self.flag_ps(..)` statement removed, the enclosing
guard inverted, literals +-1, comparisons moved to their boundary twin, `&&` / `||` swapped; one release build and the crate's `cargo test` per mutant, a fault
run counting only through its own rule ID, never through a timeout). Mutants run in source order of `checker.rs`.

## Result

| checker | mutants | not compiled | killed | explained (equivalent) | unexplained | not run |
|---|---|---|---|---|---|---|
| `usb3-pipe/src/checker.rs` (PIPE-in-USB rules `U3-PIPE-*`) | 202 | 0 | 201 | 1 | **0** | 0 |
| `usb3/src/checker.rs` (line / link / protocol checker `U3-*`) | 968 | 0 | 959 | 9 | **0** | 0 |

Both are closed. The first round left the `usb3` checker (2,900 lines of line-level state machines for four line modes: Gen 1, Gen 1x2, Gen 2, Gen 2x2) with 62
unexplained survivors and 256 mutants of the transaction layer not run. The second round ran the 256 (142 killed on the tests of round one plus the new ones, 60 alive:
the stream OUT / IN rules, the descriptor walk, the checker's own timeouts, the response time) and wrote the tests below; every mutant that was alive in either round
was run again against them: 128 of the 140 were killed at once, 12 stayed alive; 3 of those 12 (`dir == 0` of the "ITP missing" check) fell to a run in which only the host is Active, and the other 9 are equivalent (the six of round one and three more, below). The status of every mutant is in
`docs/ref/usb3/mutation-results/usb3-final.tsv` (and `usb3pipe-final.tsv`): `KILLED`, `EQUIVALENT`.

## New tests (`crates/usb3/tests/`, `crates/usb3-pipe/tests/boundary.rs`)

* `usb3-pipe/tests/boundary.rs`: the whole PowerDown transition matrix, TS1 recognition after a block-header error with every one of its conditions defeated one at
  a time, the 64-byte moot window and the 1024-byte recovery window of the header-error rule, header errors ignored at 8b/10b and during a rate change, the
  polarity rule at its 65th inverted symbol (once, not repeatedly).
* `boundary.rs`: first-flagged-tick scans pinned to constants (U-state silence after LPMA: 50 ticks at Gen 1, 75 scaled Gen 1 ticks = 181 at Gen 2), and the SKP
  interval fed from a fresh checker in all four line modes. `boundary_lfps.rs`: Polling.LFPS burst and repeat limits, Warm Reset class / length / detection window
  / end slack. `boundary_neg.rs`: LBPM spacing, burst class and message length, SCD unit format, idle after the end-of-SCD burst, symbol spacing window.
  `boundary_timers.rs`: LFPS exit answer window (2 ms / 10 ms), Polling.LFPS timeout (1.5 x + 20 us), Compliance entry, Loopback exit burst window.
  `boundary_link.rs`: TS link function byte bit by bit, Gen 2 SYNC interval, Polling.Active timeout, U1 residency (3 us) and exit burst, Ping.LFPS windows.
  `boundary_bert.rs`: every BERT format rule at its own place (told apart by message), the BCNT error count saturating at 255, 8b/10b decode errors per kind and
  lane, Configuration Lane. `boundary_pm.rs`: advertisement, power-management handshake, retry, credit overrun and data packet framing, one test per reporting
  place. `boundary_gen2.rs`: Hot Reset TS2 count, TSEQ sync interval, SKP in RxEQ, SDS ordering, DPH framing, LAU, malformed SYNC / SDS.

No checker defect was found: every limit was already right, only unpinned.

### Second round (`crates/usb3/tests/boundary_txn.rs`, `boundary_txn2.rs`, `boundary_txn3.rs`, `boundary_lines.rs`)

The tests place packets at a chosen tick with `W::run` between a queued packet and the next one (the first flagged gap is the pinned constant; each was measured once
against the harness and moves by one tick when the limit it pins moves by one tick) and, for the checker's own timeouts, call `Checker::advance(base + offset)` on a
checker that was fed up to `base` (the scan every 64 ticks belongs to the feed path and does not take part).

* `boundary_txn.rs`: LAU / LXU after LGO_Ux (first flagged gap 2000 ticks), `LXU` in answer to LGO_U3 (and not to U1 / U2, and not for the host's LXU to a device LGO_U3), LPMA
  without LAU (and not when the other side's request is open), advertisement places (first LGOOD = 7, an LCRD before the LGOOD), `AckSeq` with each of its two conditions
  alone, LGOOD / LBAD latency (first flagged 1271 ticks), ITP interval (first flagged 58499 below, 66501 above: 125 us +- 8 us), an ITP from the device, device
  notification types 0..15 and the FUNCTION_WAKE payload (8 bits), TP direction clauses one at a time, device SETUP, endpoint-0 IN data packets, SETUP packet fields each alone,
  host ACK response time (first flagged 1500 ticks after the data packet; a PING or STATUS is not that ACK), StaleAddress for data packets and TPs from the device and
  host after a Hot Reset, Port Capability buffers, isochronous ACK TP rules (PING first, NumP 0, sequence 0, interval still open), stream ID on an endpoint without
  streams, the data packet payload gap.
* `boundary_txn2.rs`: ACK(Prime) / ACK(NoStream) / ACK(Stream) fields with each condition alone, ERDY with NumP 0 / not Idle / invalid ID, the descriptor lengths of the walk
  (bLength 0, 1, 2, exact fit, one past the end).
* `boundary_txn3.rs`: link-alive (7490 ticks after the harness's last activity), Port Capability time (20 ms), PM_LC_TIMER (2400 ticks after the LGO), ITP "none within
  250 us" and "missing for a bus interval", unacknowledged header packet (2 x tDHPResponse; not when LBAD answered), the LFPS exit answer timeout at `advance` (2 ms for U1 / U2, 10 ms
  for U3), device response time (first flagged gap 164: 200 ticks from the request's last symbol), a run where only the host is Active (no ITP rules
  for the device, an unacknowledged host packet is not the device's lateness), stream OUT data packets (DP(Prime) / DP(NoStream) fields alone, Stream ID 0, ACK per data
  packet, ACK with Retry fields alone, sequence after the packet), isochronous OUT interval still open, IN stream ID rules, the rest of the configuration descriptor
  walk (interface of 8 bytes, long descriptors of other types, next-interface boundary of the endpoint count, companion position and length, endpoint size rule
  only for endpoint descriptors of 7 bytes and more).
* `boundary_lines.rs`: the Gen 1x2 and Gen 2x2 silence after LPMA (a symbol put on a tap copy at a chosen tick after the bench's own last symbol: the bench ends at the
  LPMA; first flagged tick 52 at Gen 1x2, 182 at Gen 2x2, both directions), each of the two data-length copies of a Gen 2 data packet header alone wrong (the
  header's own symbols are drained from the transmitter and one scrambled line bit flipped: the scrambler is additive, the bit flips in the descrambled byte), the
  SDS ordered set of a Gen 2 stream that went Active without one (not "running"), a second one is, and a repeated SDS in training.

Observation, resolved: the silence after LPMA at Gen 1x2 was `t > t0 + 50` in 1000 ps ticks (51 ns) while the Gen 1 x1 site used `50` in 2000 ps ticks (101 ns) and
the Gen 2 sites `k(75)` (150 ns), a units slip. By owner decision (2026-11-30) the Gen 1x2 site is now `k(50)` (~100 ns, the Gen 1 x1 allowance); the pin test
`silence_after_lpma_at_gen1x2_and_gen2x2` now pins the first flagged tick at 102.

No checker defect was found: every limit was already right, only unpinned. The `usb3` sources are unchanged (tests and docs only), so the `tools/usb3` run_all /
run_ext gates do not apply.

## Equivalent mutants (10)

| site | mutant | reason |
|---|---|---|
| `usb3-pipe/checker.rs:210` | `disable` of "second detect request before the first completed" | `detect_open` is cleared on every cycle `TxDetectRx` is low, and a rising edge needs the previous cycle low: the guard cannot be true at a rising edge. Dead defensive code. |
| `usb3/checker.rs:1192` | `gap < 10_000_000` -> `9_999_999` | The checker's time base is the 2000 ps Gen 1 tick (825 ps at Gen 2): burst starts are multiples of one tick, and 10 000 000 ps is one: moving a bound by 1 ps cannot change a comparison. |
| `usb3/checker.rs:1193` (4) | `2_000_000` -> `1_999_999`, `2_400_000` -> `2_400_001`, `4_000_000` -> `3_999_999`, `4_800_000` -> `4_800_001` | Same: inclusive bounds on multiples of the tick, moved outward by 1 ps. (The inward moves are killed.) |
| `usb3/checker.rs:1706` | `20_000_000` -> `20_000_001` | Same: `now - a0 > lim` with both sides multiples of the tick. |
| `usb3/checker.rs:2718` | `t0 > r.t1` -> `>=` | At `t0 == r.t1` the next test `t0 - r.t1 > k(200)` is `0 > 200`, false either way. |
| `usb3/checker.rs:2734` | `entry_t != 0` -> `!= 1` | The test sits inside `phase == Active`, and a port that is Active entered at a tick well beyond 1 (training precedes it): the operand is true both ways. |
| `usb3/checker.rs:2744` | `u0_t != 0` -> `!= 1` | Same: `u0_t` is the tick of entering U0, never 0 or 1. |

## USB 3.2 package ECNs, SSIC, OTG 3.0 (the revision work, README 13 and 14)

Same tool (`tools/mutate/mutate.py`, one release build and the targeted test binaries per mutant, in a private copy of the tree). Each mutant ran under `prlimit --as=8589934592 -- timeout 2400` (a `cargo` shim in front of
`PATH`; a cap or timeout kill is a non-zero exit and counts as killed, none happened: every kill is a failing test). Scope: every emission site of the rules the ECN work added or changed in `checker.rs`
(`U3-G7`, `U3-G9`, `U3-X10`, `U3-T7`, `U3-C6`, `U3-C7`, `U3-B8`, `U3-X11`: 145 mutants), all of `ssic.rs` and `otg3.rs` (83), and, as token mutants over their rule code, `ess.rs` (the exit table, `tDisabledCount`, the checker),
`retimer.rs` and the revision logic of `rev.rs` (55). The test binaries run per mutant: `versions`, `negatives*`, `loopback*`, `boundary_gen2` / `_bert` / `_link` / `_txn*`, `boundary_ecn`, `e2e*`, `x2`, `proto2`, `gen2`, `usbcv`, `ecn_audit`, `ssic`, `otg3`.

| file | mutants | not compiled | killed in the first round | survived the first round | killed after the new tests | equivalent |
|---|---|---|---|---|---|---|
| `usb3/src/checker.rs` (the eight ECN rules) | 145 | 0 | 125 | 20 | 20 | 0 |
| `usb3/src/ssic.rs`, `usb3/src/otg3.rs` | 83 | 0 | 68 | 15 | 15 | 0 |
| `usb3/src/ess.rs`, `retimer.rs`, `rev.rs` (regions) | 55 | 2 | 36 | 17 | 16 | 1 |
| total | 283 | 2 | 229 | 52 | 51 | **1 (explained)** |

**Unexplained: 0.** Per-mutant status: `mutation-results/ecn-final.tsv` (`KILLED`, `EQUIVALENT`; the two `CFAIL` do not compile, `rev.rs` loop bound and increment).

The first round's survivors were limits and operands the version tests did not pin; `tests/boundary_ecn.rs` and additions to `ssic.rs` / `otg3.rs` pin them: the T7 allowance (first partner TS2 delay that is flagged: 24; odd TS1
towards a port that sends none are not counted), the R1.0 missing SKP at the 129th TSEQ (not the 128th), the FWStatus capability field by field (bcdDescriptorVersion, the reserved bmAttributes bits, the length, a capability of another type with 11H at
offset 2) and a device that answers a request that is not well formed, the Gen 1x2 SKP group limit (first interval whose group is five SKP ordered sets: 131), `tDisabledCount` and the exit table of eSS.Disabled, the 1 us of the
exit and of the re-timer's slack with the times in their messages, the SCD2 window of the re-timer's timer, the SSIC 50 ms / 60 ms deadlines, the reserved bits of a Target packet, and the OTG 3.0 error bounds (3 s, 200 ms, 200 ms).
The same run found a defect: `EssChecker::ev` ignored the reset events (invalid VBUS, configuration done) while the port was not in eSS.Disabled, where the specification resets `tDisabledCount` anywhere (fixed, 7.5.1.2.2).

The one equivalent mutant: `rev.rs` `fold_all`, `let mut m = 0u32` -> `1`: bit 0 is the `Gen1Passthrough` flag, which both users of the function (`Rev::R1_1`, folded in R1.1, and `Rev::LATEST`, every flag) contain anyway.

Not mutated: the Mac glue (`go_disabled`, `ess_event`, `skp_factor`), the Rust device's FWStatus requests, `SymTx2::odd_dc` and the loopback slave's K28.4 count (each is exercised by a version test that fails without it, not by a rule
emission site), and `tools/usb3/run_all.sh` (its runs are the gate: a fault run counts only through its own rule ID).

## Second revision item: the re-timer model, OTG 3.0 timer scaling (README 7.49 .. 7.54)

Same tool and method (`tools/mutate/mutate.py`, one release build and the targeted test binaries `otg3`, `retimer_line`, `versions`, `boundary_ecn`, `catalogue` per mutant, three workers, every process under `prlimit --as=8589934592`, mutant timeout 2400 s; a kill is a failing test). Scope: the rule code the item changed or added: every emission site of
`otg3.rs` (the checker's times are now divided by a scale factor) and `retimer.rs` (`RetimerChecker` and, as token mutants over lines 90 .. 290, the new model code: `BurstDet`, `Observer`, `ReTimer`). `ssic.rs` and `ess.rs` rule code is unchanged (a packet layout test and an accessor were added). Per-mutant status: `mutation-results/ecn2-final.tsv`.

| file | mutants | not compiled | killed | equivalent | unexplained |
|---|---|---|---|---|---|
| `usb3/src/otg3.rs` | 44 | 0 | 44 | 0 | **0** |
| `usb3/src/retimer.rs` (checker and model region) | 61 | 17 | 35 | 9 | **0** |

The first round left 31 survivors in the model region (the burst length and repeat limits, the 30 / 75 us fault timers, the handshake and burst counts of the observer, the exit comparison, the TSEQ count and the disparity retry of the forwarder); the tests `a_burst_is_polling_lfps_from_0_5_to_1_5_us_and_consecutive_within_15_us`,
`the_observer_logs_the_handshake_at_the_second_burst_and_the_four_bursts_after_the_first` and `the_exit_is_due_to_the_tick_and_the_tseq_ordered_sets_follow` (`tests/retimer_line.rs`) pin them; the disparity retry (a group in the wrong column still gives its symbol, so the retry changed nothing) was dead code and was removed. The nine that remain are equivalent:
`BURST_MIN_PS` 500_000 -> 499_999, `BURST_MAX_PS` 1_500_000 -> 1_500_001 and `REPEAT_MAX_PS` 15_000_000 -> 15_000_001 (inclusive bounds moved outward by 1 ps: every burst start and end is a multiple of the 2000 ps tick, so no comparison changes; the inward moves are killed), the 30_000_000 -> 29_999_999 and 75_000_000 -> 74_999_999 timers (`t >= hs + T - 1 ps` is first true at the same tick as `t >= hs + T`; the +1 ps moves are killed by the exact open instant), `self.consec = 0` -> 1 in the rejected-burst branch (redundant: `prev_start = None` makes the next burst restart the count at 1), and the three array lengths of `Observer` (`[BurstDet; 2]` -> 3: only indices 0 and 1 are used).
