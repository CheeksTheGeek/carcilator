<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# USB 3 checkers (crates/usb3 `checker.rs`, crates/usb3-pipe `checker.rs`): mutation report

Method as in `docs/ref/usb2/mutation-report.md` (`tools/mutate/mutate.py`: every `self.flag(Rule::X, ..)` / `self.flag_ps(..)` statement removed, the enclosing
guard inverted, literals +-1, comparisons moved to their boundary twin, `&&` / `||` swapped; one release build and the crate's `cargo test` per mutant, a fault
run counting only through its own rule ID, never through a timeout). Mutants run in source order of `checker.rs`.

## Result

| checker | mutants | not compiled | killed | explained (equivalent) | unexplained | not run |
|---|---|---|---|---|---|---|
| `usb3-pipe/src/checker.rs` (PIPE-in-USB rules `U3-PIPE-*`) | 202 | 0 | 201 | 1 | **0** | 0 |
| `usb3/src/checker.rs` (line / link / protocol checker `U3-*`) | 968 | 0 | 644 | 6 | 62 | 256 |

`usb3-pipe` is closed. The `usb3` checker (2,900 lines of line-level state machines for four line modes: Gen 1, Gen 1x2, Gen 2, Gen 2x2) is **not**: the run
reached source line 2,434 of 2,900; of the 712 mutants run 644 were killed after the new tests, 6 are equivalent, 62 were still alive, and the last 256 mutants
(the remaining transaction-layer rules: stream ID, isochronous, notification, ping, ...) were not run. The status of every mutant that was run is in
`docs/ref/usb3/mutation-results/usb3-final.tsv` (and `usb3pipe-final.tsv`).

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

## Equivalent mutants (7)

| site | mutant | reason |
|---|---|---|
| `usb3-pipe/checker.rs:210` | `disable` of "second detect request before the first completed" | `detect_open` is cleared on every cycle `TxDetectRx` is low, and a rising edge needs the previous cycle low: the guard cannot be true at a rising edge. Dead defensive code. |
| `usb3/checker.rs:1192` | `gap < 10_000_000` -> `9_999_999` | The checker's time base is the 2000 ps Gen 1 tick (825 ps at Gen 2): burst starts are multiples of one tick, and 10 000 000 ps is one: moving a bound by 1 ps cannot change a comparison. |
| `usb3/checker.rs:1193` (4) | `2_000_000` -> `1_999_999`, `2_400_000` -> `2_400_001`, `4_000_000` -> `3_999_999`, `4_800_000` -> `4_800_001` | Same: inclusive bounds on multiples of the tick, moved outward by 1 ps. (The inward moves are killed.) |
| `usb3/checker.rs:1706` | `20_000_000` -> `20_000_001` | Same: `now - a0 > lim` with both sides multiples of the tick. |

## Not closed in the processed range (62), by cause

* Gen 1x2 and Gen 2x2 silence after LPMA (`checker.rs:715`, `716`, `1032`, `1033`, 8 mutants): the same rule as the Gen 1 / Gen 2 sites that the new tests pin, but
  those two line modes can only reach a U1 entry through the model benches, which end the run at the LPMA and offer no way to place a symbol relative to it.
* `1671` (`SdsOrder`, `&&` -> `||`), `1914` (`DphReplica`, the second copy of the length), `2008` (`DppFollowsDph` gap): the first needs a stream that carries an SDS in
  Polling.Active with `saw_sds` clear; the second needs two different length copies (the transmit models always send identical copies); the third is a defensive
  check that every stream tried (a SKP between the DPH and DPP at Gen 1 and Gen 2) trips an earlier rule for.
* `2069` .. `2424` (51 mutants): the transaction layer: link-command timing (`PmHandshake` 2165 / 2179, 6), `U3Entry`, `LmpFormat`, `TpDirection`, the ITP
  interval window (`2226`, 8), `FunctionWake`, `ResponseTime`, `StaleAddress`, `SetupPacket`, isochronous and stream rules. They need transaction-level scenarios
  with picosecond placement and were not written.
