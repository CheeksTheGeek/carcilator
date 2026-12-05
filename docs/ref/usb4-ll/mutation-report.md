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

`mutate.py` mutates the sites around `flag(Rule::..)`, which a Port has none of. `mutate_port.py` mutates every line of `port/train.rs`, `port/asym.rs`, `port/rxc.rs`, `port/rec.rs` and `port/clx4.rs`
(comparison to its boundary twin, `&&` / `||`, `N * US` / `NS` / `MS` by +-1, the condition of an `if` negated: **382 mutants**), builds each in a private copy and runs the test binaries that exercise the
file (stage 1: `boundary_port` first), and, when none fails, every test binary that instantiates a Port (stage 2). Every test binary runs under `prlimit --as=8589934592 -- timeout`; a binary killed by the
cap or the timeout counts as failing, i.e. the mutant is killed.

| file | mutants | killed | explained (equivalent) | unexplained |
|---|---|---|---|---|
| `port/train.rs`, `asym.rs`, `rxc.rs`, `rec.rs`, `clx4.rs` | 382 | 381 | 1 | **0** |

`mutation-results/usb4ll-port-final.tsv` has one row per mutant (killed with the first killing test, or equivalent with the reason). The run took several passes (`usb4ll-port-partial.tsv` is the state of the
first one): the first pass left 58 survivors and 3 timeouts, the later ones killed all of them but one with tests in `crates/usb4-ll/tests/boundary_port.rs`. Those tests put a Port in a state set from
outside through `test_*` hooks at the end of the source files (`#[doc(hidden)]` wrappers and setters that no model code calls). What the tests pin, by kind:

- **timers at the instant**: every `now >= at` of the Port's own timers is tested with the deadline one picosecond ahead and exactly now (tTrainingAbort1 / 2, tTrainingError, the De-skew Buffer,
  the CL0s exit LFPS tEnterLFPS1, the Link Recovery response, transmitters off, tRecoveryAbort, the delayed recovery of an error, the Gen 4 exit watchdog tTrainingError / tTrainingAbort2). Comparisons on the
  line grid that looked equivalent in the first pass (`>=` against `>` of a limit that is no multiple of 1094 ps) are therefore killed, not argued away.
- **conditions that gate a flow**: the Link Recovery starts only at Gen 4 in the Lanes phase from CL0 with none running; an ELT_Recovery is ignored by a Gen 3 Port and in Phase 4; the asymmetric
  responder prepares for the UNBOND only with all lanes up and no flow running, the initiator completes only in `ITrain` with the TS4 of the new lane seen; CLx flows are possible only at Gen 4 in the
  Lanes phase without a recovery or asymmetric flow; the Gen 4 exit watchdog does not run without an exit or in TX Compliance mode; the Gen 2 / 3 Training timers do not run at Gen 4 or in TX Compliance mode.
- **the Port's defined response times**: 10 us / 100 us warm-up of a CL1 / CL2 exit by LFPS, the 10 us ELT_Recovery response and 20 us transmitter-off, the 130 ns + 20 ns receiver enable, tPreData 100 ns
  (300 ns of the defect), and the magnitudes of the injected faults (100 ns, 20 us, 300 us, 20 ns) are each pinned to the documented value.
- **SET_RX_COMPLIANCE**: the LFPS bypass at Gen 4 in Lane Initialization only (not at Gen 3, not before the speed is known, not under the defect), every input of the Receiver State (both lanes past
  TS1, the LFPS handshake state 3, the transmitter on, a Transmitter State of 010b or 011b) and the note that ends the mode only when it was on.

The one equivalent mutant:

1. `clx4.rs:264`, `st == 4 && before == 3` to `st != 4 && before == 3` in `x0s_on_phase`: it loads PRTS7 into the lanes of the exit at a phase that does not start TS2. Every lane of the exit
   got a fresh generator (PRTS7 seed) at the start of its TS1 (`LaneTx4::new`, `clx4.rs:333`) and the TS1 is generated from PRBS11 only, so the PRTS7 state is still the seed at every phase before
   TS2: the extra load reloads the seed (the load at TS2 start, the original, is a reload of the seed as well). No input gives a different output.

## Round 3: the Re-timer exit observers and the lines of the Re-timer work that changed (`tools/mutate/mutate.py`)

The mutants of `rt_exit_chk.rs`, `rt_one.rs`, `lane_rt.rs`, `checker/lp4.rs` and `checker.rs` (only the lines the Re-timer work added or changed: **200 mutants**) were run with the same
runner. 141 died in the first stage (`boundary_rtexit`, `neg_rtlane`, `boundary_lp4`, `clx4_lp`), eight more in the second (the Re-timer and low power test binaries), six (all of `checker.rs:1151` /
`:1152`) in a third with every checker test binary, and the rest of the survivors were either killed by new tests in `boundary_rtexit.rs` and `boundary_lp4.rs` or explained.

| file | mutants | killed | explained (equivalent) | unexplained |
|---|---|---|---|---|
| `rt_exit_chk.rs`, `rt_one.rs`, `lane_rt.rs`, `checker/lp4.rs`, `checker.rs` | 200 | 167 | 33 | **0** |

`mutation-results/usb4ll-checker-round3.tsv` has one row per mutant. New tests: the observers' inputs that no script reached (an answer without any LFPS at the receiver, a transmitter that sends
Training Sequences without LFPS, a TS3 standing in for a TS2 with 4h in the Clock Switch conditions, both Ports' counts of TS2 with 4h for both clock switches, a late LFPS on the new receiver that
is not a late forward, a burst that ends in the middle of a cycle counts as a cycle, the stop count flagged when the LFPS ends and not when forwarding resumes, the 16th-cycle stop boundary to the
cycle) and U4L-H8 through a Re-timer (timed from the LFPS that arrived at the responder, not from the one the partner drove).

The 33 equivalent mutants, by reason (each row of the table has its constants):

1. **17 comparisons against a limit plus the tolerance** (`>` / `<` against `>=` / `<=`): `lane_rt.rs:473` (tRtTxOff 50 / 150 ns), `rt_exit_chk.rs:197, 217, 225, 260, 272, 361` and
   `rt_one.rs:480, 504, 516, 530, 540`. The instants the checker compares are multiples of the 1094 ps line grid (the tolerance is one unit) and none of the limits is (mod 1094 = 770, 122, 670, 214, 840,
   586, 418, 168, 138, 754, 252, 918, 390, 856, 664, 136, 602), so the two comparisons never differ.
2. **4 checks of tSwitchNoSSC** (`rt_exit_chk.rs:276, 277`, `rt_one.rs:543, 544`: the comparison and the flag): the forwarding resumes at most tTS3Detect + tPreClkSw = 2 us + 3 us (plus two
   tolerances) after the conditions, so the 10 us check can only fire on a stream that already violated the tTS3Detect or tPreClkSw check of the same rule U4L-X9.
3. **8 values that only reach checks of the same rule or never matter**: `rt_exit_chk.rs:352` (the TS3 term of the TS2-or-TS3 condition, implied by the `ts3` of the same conjunction), `:210`
   (`unwrap_or(0)`: None only without any LFPS, which the first test of the function flags), `:224` twice (the clamp of the 16th cycle: reached only with fewer than 16 cycles, where the count test flags
   the same rule); `rt_one.rs:480, 482, 501, 503` (an `earliest != 1` / `rx_first != 1` that differs from `!= 0` only for values the observer cannot have: a CL0s exit has `earliest` 0 and the
   observer starts on a first LFPS that arrived).
4. **4 values behind a guard** (`checker/lp4.rs:353, 354` three times; `lane_rt.rs:454`): `trig` of a phase >= 4 is read only behind `p < 4`, and the lane block needs `o_unbond`, which is set only when
   the Re-timer has three lanes.

## Round 4: the Port files `clx.rs`, `clx4.rs`, `rec.rs` and `port.rs`, and the checker rules U4L-L10 .. L12 / M1 / M2 (`tools/usb4-ll/mutate_port.py`, `tools/mutate/mutate.py`)

| run | mutants | killed | explained (equivalent) | not compiled | unexplained |
|---|---|---|---|---|---|
| 4a: `port/clx4.rs` and the other Port files, new lines (`usb4ll-port-round4a.tsv`) | 250 | 246 (the 4 survivors, `clx4.rs:95`, killed by the Gen 4 Transport Layer hold-off tests of `boundary_port.rs`) | 0 | 0 | **0** |
| 4b: `port/clx.rs`, `clx4.rs`, `rec.rs` (`usb4ll-port-round4b.tsv`) | 227 | 144 | 0 (81 survivors, all rerun in 4c) | 2 (`clx.rs:303#logic0`, `:333#logic0`: `||` cannot join an `if let` chain) | **0** |
| 4c: the 81 survivors of 4b (`usb4ll-port-round4c.tsv`) | 81 | 73 | 8 | 0 | **0** |
| `port.rs` (`usb4ll-port-portrs-final.tsv`) | 711 | 706 | 5 | 0 | **0** |
| checker rules U4L-L10 .. L12, M1, M2 (`checker.rs` lines 885 .. 899, 1503 .. 1513, 1658 .. 1709; `usb4ll-checker-new-rules.tsv`) | 83 | 83 | 0 | 0 | **0** |

No mutant showed a bug of the model: every survivor was a decision of a timer or a count that no test put at its limit, or a defect magnitude no rule pins. The model files changed only by `#[doc(hidden)]`
`test_*` wrappers and accessors (end of `port.rs`, `port/clx.rs`, `port/clx4.rs`, `checker.rs`); no model behaviour changed.

### What the new tests pin

* `tests/boundary_clx23.rs` (27 tests): the Gen 2 / Gen 3 low power machine of `port/clx.rs` driven at chosen instants through the hooks, because the 6600 ps line unit never lands on 500 ns, 1500 ns, 300 ns,
  2 us ... (the entry delay and its retry / absolute / Transport Layer hold-offs, the TXOFF_LATE hold of 300 ns, the SLOW_OFF 2 us / SLOW_ACK 20 us / REQ_DATA defects, the answered-exchange mark and
  the 700 ns quiet time, tEnterLFPS1 / 4 after the transmitter went off, the two-cycle LFPS detection and its earliest instant, the 10 us / 100 us warm-up, the 16 / 8 cycle bursts, tPreData, the
  receiver enable, the CL0s exit counts 2 TS2 / 3 SLOS / 16 TS2 / tTxSLOS (ECN "Adding Minimum SLOS time on CLx Exit"), the Gen 4 exit LFPS at tEnterLFPS1).
* `tests/boundary_core.rs`, `tests/boundary_core2.rs` (4 + 46 tests): Table 4-30 for every pair of Link Configurations (an independent reference, 2048 x 2048 x 8 inputs), the register
  bits of Table 4-20, the time scale, the AT / RT Transaction handling and tATTimeout, Phase 3 / Phase 4 instants and conditions, the TxFFE polls, the Gen 2 / Gen 3 Training transitions of
  Tables 4-32 .. 4-34 at every count, the resumed bonding, the TSNOS Time Stamp Point (also inside an RS-FEC block), the Gen 4 Training transitions for every combination of what both lanes received, the TS4
  counter and SSC timing, the De-skew Buffer, the Gen 4 LFPS handshake, the first Gen 4 CL0, tBonding, the receive-enable instants.
* `tests/boundary_train23.rs`: a Gen 2 lane sends exactly 16 TS2, a Gen 3 lane 8, before CL0 (also from Lane Bonding).
* `tests/boundary_tsn3.rs`, `tests/boundary_cross.rs` (checker, synthetic streams): U4L-M1 at the tolerance and at 4 units + tolerance; U4L-L10 for the CL_NACK of a PM primary (2 us beyond the partner's request,
  2 units before its end) and the 16 CL0s_ACK of a PM primary.
* `tests/golden_port.rs`: one hash per scenario of everything a Port puts on the wire, its notes with their instants and its counters, for the six Link types (Gen 2, Gen 3, Gen 3 RS-FEC, Gen 2 and Gen 3 two-lane,
  Gen 4 with CLx / TSNOS / asymmetric transition / Link Recovery), every defect of `port::fault` on three Link types, and eight perturbations of the line. It holds the exact counts and instants of Port
  flows that no clause fixes (the specification says "at least 16 TS2", the Port sends 16) at the value of the reference Port (defined here); `GOLDEN_UPDATE=1` rewrites `tests/golden_port.txt` after a reviewed change.

### How the run went

`mutate_port.py` first ran every covering test binary of a mutant (about 25 minutes of CPU for a mutant of a line that every Port test runs). It now takes `--cov cov.json` (`tools/usb4-ll/cov_map.py`: one
instrumented run per test, line coverage per test): a mutant of a line runs only the tests that execute the line, the cheapest first, and stops at the first failing one (a test that does not execute the line cannot see the mutant); a
line no test executes is reported `UNCOVERED`. `--shard K/N`, `--max-sec`, `--min-sec`, `--only-bin`, `--exclude`, `--defects` split a run. The `port.rs` run went in passes (fast tests, clean golden traces, defect and perturbation traces, the heavier tests, then the new `boundary_core*` tests for what was left). The test that killed each mutant first: `golden_port` 180, `boundary_core2` 143, `boundary_core` 13, the first pass (`boundary_port`, `init`, `neg_*`, ...) about 160, `clx23` 64, `boundary_clx23` 63, `neg_train` 36, `neg_rxc` 31, the rest 15 other binaries; `2237#cmp0` and `2237#cmp1` only by the heavy `neg_asym` suite (`a4_the_new_transmitter_starts_before_tactivatenewtx`; an argument that `2237#cmp1` was equivalent was wrong, the run found it). The rows of the passes are in
`usb4ll-port-portrs-passes.tar.gz`; `usb4ll-port-portrs-final.tsv` has one row per mutant. `tools/mutate/mutate.py` had an undefined name (`capk`) in the branch of a failing run under `--cap-as`, which killed a worker thread; the dead
branch is removed.

### The equivalent mutants of round 4

`port/clx.rs` (8, `usb4ll-port-round4c.tsv`, status SURVIVED after every test that covers the line):

1. `123#cmp0` (`t_cl0 < enter` to `<=`): at equality the assignment writes the value it already has.
2. `417#logic0` (`mine == 2 && kind == 1` to `||`): the branch is reached only with `mine != kind` and both in {1, 2}, where the two are the same predicate.
3. `466#cmp0`, `#cmp1`, `#logic0`, `#logic1`, `#inv` (the `else if` that notes "a burst ended"): the body is empty and the condition has no side effect.
4. `524#cmp0` (`l == 0 || true`): a tautology for either comparison.

`port.rs` (5): `983#inv`, `983#logic0` (the `if` of the UFP handshake has a comment as body); `1563#cmp0` (inside `if e0 != e1`); `1666#cmp0` (the production loop ends after at most 12 iterations with RS-FEC and a refill that queues
nothing is a no-op, so the guard of 26 or 27 is never what ends it); `2315#cmp0` (`(x0s == 0 && false)`).
