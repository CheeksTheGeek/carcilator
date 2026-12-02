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
