<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# USB4 Logical Layer checker (crates/usb4-ll `checker.rs`, `retimer.rs`): mutation report

Method as in `docs/ref/usb3/mutation-report.md` (`tools/mutate/mutate.py`: every `self.flag(Rule::X, ..)` statement removed, the enclosing guard inverted, literals +-1, comparisons moved to their
boundary twin, `&&` / `||` swapped; one release build and the crate's `cargo test` per mutant, a fault run counting only through its own rule ID, never through a timeout). Mutants run in source
order of the two files. Only the checker and the Re-timer checker are mutated: the Port, the codecs and the register model are the reference the checker is run against, and are judged by the known
answers and the Carcilator runs instead.

## Result

| file | mutants | not compiled | killed | explained (equivalent) | unexplained | not run |
|---|---|---|---|---|---|---|
| `crates/usb4-ll/src/checker.rs`, `retimer.rs` | 816 | 0 | 780 | 36 | **0** | 0 |

`docs/ref/usb4-ll/mutation-results/usb4ll-final.tsv`: one row per mutant, `KILLED` or `EQUIVALENT` with the reason.

## How the run went

* Round 1 (the tests that existed after the rule catalogue: codec known answers, clean links, one negative per rule, Port fault runs): 816 mutants, 473 killed, 343 alive.
* The alive mutants were limits and field decodings that a Port run never places exactly (a Port is correct, so a fault run puts a count at 15 or 16 once). They were closed by **boundary tests on
  synthetic streams** that cost microseconds a case (no Port): `boundary_sb.rs` (every STX / LSE / ELSE value, Broadcast RT parameters bit by bit, command lengths, tATTimeout / tCmdResponse at the
  limit, the exact limit of a framing error), `boundary_g23.rs`, `boundary_order.rs`, `boundary_clx.rs` (Gen 2 / Gen 3 Training counts, every previous state against TS1 / TS2, TS fields, de-skew
  counts, START_RS_FEC, CLx counts and times to the unit, with and without RS-FEC), `boundary_g4.rs`, `boundary_g4b.rs`, `boundary_extra.rs` (Gen 4 headers trit by trit and field by field with their
  messages, bodies, Counter and SSC timing, LFPS period / duty / handshake / pre-data, blocks, CL_OFF, Link Recovery limits), `boundary_init.rs` (I1 .. I5, E1, E2), `boundary_rt.rs` (every Index of
  the Re-timer checker).
* After these 780 mutants are killed. The remaining 36 are equivalent mutants, explained below and per mutant in the TSV.

## The 36 equivalent mutants

1. **Equality of two grid instants (16)**: `>` against `>=` (or `<` against `<=`) where the compared constant is no multiple of the line grid (1094 ps at Gen 4, 6600 ps at Gen 2 / Gen 3), so the two
   sides can never be equal: lines 320, 339, 366 (tscale 1, 5, 20, 100, 1000), 699, 1059 (two), 1090 (two), 1252, 1254, 1259, 1261, 1384, 1393, 1400, 1459. The units: 230 us = 210238.6 grid units,
   150 us = 137111.5, tTxOff + 1 unit = 138.1, tPeriod 20 ns / 80 ns = 18.28 / 73.1, tPreData 80 / 120 ns = 73.1 / 109.7, tSSCActivated 2 / 5 us = 1828.2 / 4570.4, tActivateSSC 10 us = 9140.8,
   1 ms = 914076.4, tCLxRetry 1.5 us = 227.27, 2 / 14 us = 303.03 / 2121.2, tCLxResponse 800 ns = 121.2, tTxOff + 1 unit = 16.15 units of 6600 ps. (With the measurement tolerance `tol` of 2 grid
   units the sums stay non-integer.)
2. **A sentinel that is never the compared value (5)**: `last_end != 0`, `req != 0`, `ack != 0`, `sscv == 0`, and the RS-FEC allowance of 0 ps against 1 ps (no limit is within 1 ps of a grid multiple).
3. **A second emission of a violation the receive state machine already reports (1)**: line 603, more than 66 Data Symbols (the receiver discards the Transaction and reports U4L-S6).
4. **Clauses implied by another clause of the same expression (6)**: 837 (`slos1_full >= 1`, `slos2_full >= 1`, implied by `slos_n == len - 1`), 888 (`prev_mode != 2` beside `prev_mode == 1`), 966
   (`c.len() < 4` for chunks of whole 4-byte units), 1243 (two clauses of the Counter step that repeat the first one).
5. **Rounding and sampling inside the legal unit interval (3)**: 400 (two mutants of the pulse-length rounding: a pulse where the roundings differ is outside both ranges), 454 (a bit edge cannot
   fall within one grid step of the sampling instant for a UI of 970 .. 1030 ns).
6. **Unreachable by construction (4)**: 1166 (three mutants of the diagnosis of an invalid TS header: the values they change are valid headers that never reach it, and both messages name the same
   rule and fields), 1169 (the "unparsed header" branch of that diagnosis).
7. **No skew on the line model (1)**: 1271, the lane whose block completes last is lane 0 under zero skew (README 11); with skewed lanes the mutant would panic, which is why the code is `0..n`.

## What the mutation run found

No limit of the checker was wrong. It exposed redundant and dead code (an AT STX test written twice, a Broadcast bit test that cannot be reached, debug hooks), which was removed, and it
pinned the reserved bit 5 of the AT STX (Table 4-7 reserves it; the checker does not judge it, `s7_at_stx_every_value`).

## Not mutated

The Port (`port.rs`, `port/*.rs`), the codecs (`rs.rs`, `scr23.rs`, `enc23.rs`, `gen4.rs`, `sb.rs`, `sbp.rs`, `lane.rs`, `comp.rs`) and the Re-timer model (`retimer.rs` is mutated only in its checker half): they
are the reference the checker is run against. The codecs are held by the known answers of the specification (`rs`, `scr23`, `gen4`, `enc23`, `sb`, `neg_comp` tests); the Port by the clean-link tests and
the Carcilator runs.

## Round 2: the checker code of the Gen 4 CL0s / asymmetric / RX Compliance / Link Recovery / Re-timer lane work

Files: `crates/usb4-ll/src/checker/ext.rs`, `checker/lp4.rs`, `checker/asym.rs`, `checker/rxc.rs`, `lane_rt.rs` (the Re-timer observer). Same operators as above (`tools/mutate/mutate.py`), 336 mutants. Each mutant is built in a private copy of the tree
and tested in two stages (`--stage1`): the test binaries that exercise the file, then, only for a mutant that survives them, the whole `cargo test --release -p usb4-ll`. Every test binary ran under
`prlimit --as=8589934592 -- timeout 1200` (`MUT_RUNNER`; a binary killed by the cap or by the timeout is a failing test: the mutant is killed). `usb4ll-new-checker-pass*.tsv` hold the passes: pass 1 (the new fast tests only),
pass 2 (the survivors against every new binary), pass 3 (after the boundary tests written for the survivors), pass 4 (the last survivors against the whole suite), pass 5 (the two mutants whose line moved).

| file | mutants | killed | explained (equivalent) | unexplained |
|---|---|---|---|---|
| `checker/ext.rs`, `checker/lp4.rs`, `checker/asym.rs`, `checker/rxc.rs`, `lane_rt.rs` | 336 | 327 | 9 | **0** |

Pass 1 killed 285; 51 survived the fast tests. The survivors were closed by boundary tests on the event interface of the checker (no Port): `boundary_rec2.rs` (the restart cause of U4L-D2 at the limit and beyond, with and without the other Port's ELT_Recovery, a time of
0 meaning "no anomaly yet", the tick path of U4L-R4), `boundary_asym.rs` (the order UNBOND, CL_OFF, LT_SwitchRx2Tx, LT_SwitchAck for the wrong direction, the wrong stage and no transition at all, with times inside tSwitchAck so only the order can be wrong),
`boundary_lp4.rs` (the responding direction of a CL0s exit for both initiators and both Host / Device assignments, a missing Phase 01t after tWarmUpCL0s, a missing Phase 10t, a block at the very instant of its event, CL0s_EXIT Ordered Sets in a
CL1 exit or from the initiator, only the first LFPS of the responder timed), `boundary_g4b.rs` (the switching lane of an asymmetric transition: U4L-H2 on it, U4L-A2 and not U4L-H1 for a short run, the Index series of a Link with one and two Re-timers),
`boundary_train.rs` (a Disconnect outside Training, a restart in the first 20 us of the run), `neg_rxc.rs` (the LFPS at the instant of the operation), `neg_rtlane.rs` (a discarded unit after twice tLatency).

The 9 equivalent mutants (each survived the whole suite):

1. `ext.rs` byte assembly `fold(0u8, ..)` to `fold(1u8, ..)` (1): the start value is shifted out of the `u8` by the eight `<< 1` of a byte.
2. `lp4.rs:83` and `lp4.rs:102`, `>` to `>=` of the tTxOff limit `last + 1094 ps + 150 ns + tol` (2): the compared instants are multiples of the 1094 ps line grid at the checker's input, the limit (151094 ps) is not one: the two operators agree on every
   instant the checker can see.
3. `lp4.rs:90`, `rt > 0` to `rt >= 0` (1): with no Re-timer the only run that passes the count test is one run of 126 with Index 0t, which satisfies the Index test too.
4. `rxc.rs:40`, `v >> 4` to `v >> 3` (1): a Receiver State with bit 3 set is above 2 and rejected by the second test of the same condition.
5. `lane_rt.rs:218`, `:227`, `:250` twice (4): the latency, the discard and the tRtTxOff limits plus the tolerance of one grid unit (31094, 61094, 48906 and 151094 ps) are no multiples of 1094 ps, so `<` / `<=` and `>` / `>=` agree on every sample.

## Round 2: the Port timer and state code (`tools/usb4-ll/mutate_port.py`)

`mutate.py` mutates the sites around `flag(Rule::..)`, which a Port has none of. `mutate_port.py` mutates every line of `port/train.rs`, `port/asym.rs`, `port/rxc.rs`, `port/rec.rs` and `port/clx4.rs` that holds a comparison, a boolean connective or a time literal
(comparison to its boundary twin, `&&` / `||`, `N * US` / `NS` / `MS` by +-1, the condition of an `if` negated: 382 mutants), builds each in a private copy and runs the test binaries that exercise the file, then the whole suite for a survivor, under the same
`prlimit --as=8589934592 -- timeout` runner.

**This run is not finished.** `usb4ll-port-partial.tsv` is the state when the work ended: 182 of 382 mutants run (121 killed, 58 survived, 3 timed out, 0 did not compile). The survivors by file: {'port/train.rs': 10, 'port/asym.rs': 17, 'port/rxc.rs': 22, 'port/rec.rs': 12}.
They are **not explained**: this is the part of "mutation 0 unexplained" that is not met. Known classes among them: the `>` / `>=` of timer comparisons on the line grid (equivalent, like the checker's), the Transmitter Skew and De-skew buffer
literals of the faults `TX_SKEW` / `DESKEW_SMALL` (33 ns and 20 ns: every value between the limit and the injected skew is caught by the same rule), and the start conditions of `asym.rs` (`asym_possible`, `all_up`) and the metadata checks of `rxc.rs`, for which
`neg_rxc.rs::the_metadata_is_validated_against_the_link_in_force` was written after the run began (the run did not see it).
