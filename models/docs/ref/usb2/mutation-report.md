<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# USB 2.0 checker (crates/usb): mutation report

Question: would the `usb` test suite catch a checker whose limit, comparison or guard is off by one? `tools/mutate/mutate.py` generates source mutants of every
place `crates/usb/src/checker.rs` reports a rule (`self.viol(Rule::X, ..)`): the report statement removed (`disable`), the nearest enclosing `if` / match-arm
guard inverted (`invert`), every integer literal of the statement, of the guard chain and of the `let` lines just above it moved by +1 and -1 (`lit`), every
comparison moved to its boundary twin (`cmp`: `<` / `<=`, `>` / `>=`, `==` / `!=`) and `&&` / `||` swapped (`logic`). Each mutant is built in a private copy of the
tree and `cargo test --release -p usb` is run; it is **killed** when a test fails, **survives** when everything passes.

Run: `tools/mutate/mutate.py --workers 4 --pkg usb --cargo-args=--release --files crates/usb/src/checker.rs --out out.tsv`.

## Result

| run | mutants | killed | explained (equivalent) | unexplained |
|---|---|---|---|---|
| first run (`negatives.rs` only plus the previous lane's `boundary.rs`) | 364 | 352 | 12 | 12 |
| after the new tests (this change) | 364 | 355 | 9 | **0** |

The new tests are in `crates/usb/tests/boundary.rs`: the data-rate tolerance is inclusive (`rate_tol_ppm` pinned to the ps through the decoder's own measurement),
the two-additional-transaction maximum is 1024, SOF gaps are rounded to the nearest interval (a gap of 1000.6 intervals is on the grid of 1001 because the allowed
error grows with the number of intervals, not on the grid of 1000), and a configuration set longer than 255 bytes is judged whole (both bytes of `wTotalLength`
count, and the descriptor walk covers the whole set). No checker defect was found: every limit was already right, only unpinned.

## Equivalent mutants (9), with the reason

| site | mutant | why no test can tell it apart |
|---|---|---|
| `checker.rs:497` | `rx.bytes.len() >= 3` -> `> 3` / `>= 4` | The branch computes `len = bytes.len() - 3` and flags `len > limit`. A packet of exactly three bytes is a zero-length data packet (PID + CRC16): `0 > limit` is never true for an unsigned limit, so the branch cannot report for it either way. |
| `checker.rs:889` | `d.len() >= 18 && d.len() != 18` -> `>= 19` / `> 18` | The second conjunct already excludes 18, so the whole condition is `d.len() > 18` however the first literal is written. |
| `checker.rs:898` | `d.len() >= 8` -> `>= 9` / `>= 7` / `> 8` | The match arm guard is `d.len() >= 9`: inside it every one of these is true. |
| `checker.rs:898` | `d[7] & 0x80 == 0` -> `d[7] & 129 == 0` | A set low bit (the only case the mask change adds) is flagged by the second disjunct `d[7] & 0x1F != 0` anyway. |
| `checker.rs:916` | `!ok \|\| i != total` -> `&&` | The walk stops with `ok == false` only at `i < d.len() == total`, and it never overshoots (`i + l > d.len()` breaks first), so `ok` implies `i == total` and the two operands are equal. |

(One row stands for the several mutants of one line.)

## The extension modules (2025 bundle, second pass)

The same driver over `lpm.rs`, `tm.rs`, `hsic.rs`, `bc.rs`, `connect.rs`, `otg.rs` and `eusb2.rs` (every `self.viol(XRule::..)` site), and over the new
sites of `checker.rs` (USB-X11, USB-D6 - D8; the whole file was rerun because the line numbers moved). Raw rows: `mutation-results/ext-run1.tsv`
(first run), `ext-run2.tsv` (after the closing tests), `ext-run3.tsv` (the four files that still had survivors), `ext-rerun.tsv`, `checker-run.tsv`,
`checker-rerun.tsv`.

| run | mutants | killed | survived | not compiled |
|---|---|---|---|---|
| first run, seven files | 773 | 654 | 119 | 0 |
| after tests and the removal of dead code (seven files) | 712 | 676 | 18 | 18 |
| four files again | 535 | 518 | 4 | 17 |
| `checker.rs` (whole file, after the new D6 - D8 tests) | 411 | 390 | 21 (the 9 below plus 12 closed by the next row) | 0 |
| the 21 and the 4 again | 25 | 10 | 15 (all equivalent, below) | 0 |

**Unexplained survivors: 0.** What the first run found:

* *dead or redundant code, removed* (so that no mutant of it exists any more): `BcChecker::finish` had an empty block, `ConnChecker::check_draw_now` a
  branch that did nothing, `lpm.rs` parsed the EXT token address and never used it, `hsic.rs` a second CONNECT arm behind `reconnect_pending()` (always false),
  `otg.rs` a branch of the ADP deadline that `deadlines` always reported first, a redundant `t > c &&` before `t - c > ..` in `bc.rs`, and a redundant first
  disjunct in `tm.rs` (`parsed == Nak || matches!(parsed, Ok(_))`).
* *a sub-check no test reached on its own*: each statement of the CM clock rule (period, duty, TD, setup, hold, data before the first clock, 9 / 11 clocks, the
  acknowledge frame) and of the RAP format rule (truncation, trailer, turnaround, start bit, data, extra clocks) is now asserted by its message
  (`tests/eusb2.rs`: `every_clock_is_judged_not_only_the_first`, `data_setup_and_hold_are_25_ns_each_to_the_ps`, `rap_framing_is_checked_clock_by_clock`, ...);
  the hold, setup, duty (45 / 55 percent with an exact 200 000 ps period) and 8X limits are pinned to the ps; HSIC idle hold (release, STROBE change, DATA
  change), keepers, suspend and remote-wake idle to the ps, STROBE frequency at exactly 239.88 / 240.12 MHz (5997 / 6003 cycles in 25 us) and the 17-edge threshold,
  reset width, AUX edges (`tests/hsic.rs`); BC DCD debounce at 300 ms, IDP_SINK at 10 ms, VDP / VDM exclusivity both ways, the end-of-run checks (`tests/bc.rs`); the
  LPM ENDP field, the SOF grid (`sof_grid`, now a function) and a second device K (`tests/lpm.rs`); the TM answer window and a wrong answer (`tests/tm.rs`); the
  HNP preconditions (`tests/otg.rs`); an instant draw (`tests/connect.rs`); the string, BOS and IAD fields one by one (`tests/negatives.rs`).

### Equivalent mutants (15 rows, 6 sites), with the reason

| site | mutant | why no test can tell it apart |
|---|---|---|
| `hsic.rs` `n >= 17` (the STROBE frequency measures packets of 17 or more edges) | `> 17`, `>= 18` | A packet starts with STROBE low and ends in IDLE with STROBE high, so the number of STROBE edges `n` is always even; 17 is never an `n`. (`>= 16` is killed.) |
| `eusb2.rs` `*e <= f + T_CM_HOLD` (a data edge in the 25 ns after the falling edge) | `< f + T_CM_HOLD` | Inside the block a hold violation is reported only for `*e < f + T_CM_HOLD`, so an edge exactly 25 ns after the falling edge is not reported either way. |
| `checker.rs` `dtype::STRING if d.len() >= 2 && ..` | `>= 3`, `> 2` | A string descriptor of exactly 2 bytes has no code unit: nothing in it can be judged. (`>= 1` is killed: the arm would slice past a 1-byte reply.) |
| `checker.rs` `rx.bytes.len() >= 3`, `d.len() >= 18 && != 18`, `d.len() >= 8` with `d[7] & 0x80`, `!ok \|\| i != total` | as the table above (lines 497, 889, 898, 916) | unchanged code, lines moved (511, 956, 983, 1001) |

Run: `tools/mutate/mutate.py --workers 6 --pkg usb --cargo-args=--release --files crates/usb/src/{lpm,tm,hsic,bc,connect,otg,eusb2}.rs --out out.tsv`.
The mechanical `cargo clippy --fix` (collapsed `if let` chains) was applied between the first and the second run; it does not change behaviour.

## The final tree (2026-12): every module, the new ones included

One run of the driver over the current tree: `lpm.rs`, `tm.rs`, `hsic.rs`, `bc.rs`, `connect.rs`, `otg.rs`, `eusb2.rs`, `checker.rs` (the modules of the
previous passes) and the new `otg_a.rs`, `eusb2_rsm.rs`, `eusb2_l0.rs`, `eusb2_hsw.rs`, `eusb2_v2.rs`. Every mutant is built and tested under
`prlimit --as=8589934592 -- timeout 1500 cargo test --release -p usb` (`mutate.py --cap-as 8589934592 --timeout 1500`; a mutant that hits the cap or the timeout is
KILLED with the reason `cap-timeout`; none did). Raw rows: `mutation-results/final-2026-12.tsv` (the first run with the survivors of its re-run merged in).
The one-byte string reply mutant (`checker.rs`: `dtype::STRING if d.len() >= 2` -> `>= 1`, the arm that would slice past a 1-byte reply) is in the set and is killed.
`mutate.py` learned two things for this run: `--cap-as`, and rule enums whose name has a digit (`L0Rule`, `V2Rule`: 0 mutants were generated for them before).

| run | mutants | killed | not compiled | survived |
|---|---|---|---|---|
| first run, thirteen files | 1288 | 1225 | 19 | 44 |
| the 44 again after the new tests (`tests/otg_a.rs`, `eusb2_l0.rs`, `eusb2_hsw.rs`, `eusb2_v2.rs`) | 44 | 30 | 0 | 14 |
| the merged result | 1288 | 1255 | 19 | **14, all equivalent (below)** |

**Unexplained survivors: 0.** The 30 closed ones were all sub-checks the first tests reached only through another statement of the same rule: the
exact maximum of a timer (`timed out ... (maximum`) and a missing timeout, a stray flag (once, new) and `fold(0, ..)` of the valid flags, `b_conn` without a pull-up,
the deadline judged at the end of the run, the late EOP declaration of a pulse still high, a data bit more than TFST into a pulse and a bit before the fall of an EOP
pulse, the FS EOResume pulse range in LS UI (1.5 and 2.5 LS UI), a device never declared disconnected, the SYNC / data / EOP decode messages of the HS wire decoder (no end of SYNC,
no data, a seventh 1, 12 bits), the declaration owed at the next marked packet, the 4 bit time update latency of d7 (both sides, exact) and a pattern without a table row.
Each test asserts the message of its site, not only the rule ID (several sites of one rule hide each other otherwise).

### Equivalent survivors (14 mutants, 7 sites), unchanged code with moved lines

| site | mutant | why no test can tell it apart |
|---|---|---|
| `hsic.rs:521` `n >= 17` | `> 17`, `>= 18` | the number of STROBE edges of a packet is always even (it starts with STROBE low and ends with it high): 17 is never an `n` |
| `eusb2.rs:772` `*e <= f + T_CM_HOLD` | `< f + T_CM_HOLD` | the block reports a hold violation only for `*e < f + T_CM_HOLD`, an edge exactly 25 ns after the falling edge is no violation either way |
| `checker.rs:511` `rx.bytes.len() >= 3` | `> 3`, `>= 4` | a packet of exactly three bytes is a zero-length data packet (PID + CRC16): `0 > limit` is never true |
| `checker.rs:956` `d.len() >= 18 && d.len() != 18` | `>= 19`, `> 18` | the second conjunct already excludes 18: the condition is `d.len() > 18` however the first literal is written |
| `checker.rs:960` `dtype::STRING if d.len() >= 2` | `>= 3`, `> 2` | a string descriptor of exactly two bytes has no code unit: nothing in it can be judged (`>= 1` is killed) |
| `checker.rs:983` `d.len() >= 8 && (d[7] & 0x80 == 0 \|\| ..)` | `>= 9`, `>= 7`, `> 8`, `& 129` | the match arm guard is `d.len() >= 9`; a set low bit is flagged by the second disjunct `d[7] & 0x1F != 0` anyway |
| `checker.rs:1001` `!ok \|\| i != total` | `&&` | the walk stops with `ok == false` only at `i < d.len() == total` and never overshoots, so `ok` implies `i == total` |

## USB-D6 rewrite (2026-12-02)

The bcdUSB rule was rewritten (BCD, high-speed 0200H, full-/low-speed 1.x values accepted, device_qualifier / other_speed answered only by a 2.0 device, BOS needs 0201H).
`tools/mutate/mutate.py` with `--filter 'checker.rs:(9[4-7][0-9]|10[0-3][0-9]):'` (63 mutants around the rule code): the first run left three survivors in the new arm
(`d.len() >= 4`: `>=` -> `>`, `4` -> `3` / `5`), killed by the three- and four-byte device_qualifier reads in `tests/versions.rs`. `mutate.py` mutates only the statements that
report a rule, not the `check_bcd` predicate that decides them, so that predicate was mutated by hand (30 mutants: every nibble / literal / revision gate / speed test / list entry of
`check_bcd` and the guards of the qualifier arm; script kept out of tree). Survivors of the hand run: `<= 9` -> `<= 8` (no test used the digit 9: killed by bcdUSB 0199H) and
`ty == DEVICE_QUALIFIER &&` removed (killed by an other_speed answer of a 2.0 device); one equivalent: `b < 0x0200` -> `b < 0x01FF`, because the only value between is 01FFH, which
the device-descriptor read already reported as non-BCD (the rule set is identical).

Survivors left by the line filter that are not new code (all equivalent, same reasons as the table above): `checker.rs:1000` `d.len() >= 2` -> `> 2` / `3` (a string descriptor of
2 bytes has no code unit to judge, so the arm reports nothing either way) and `checker.rs:1034` `d.len() >= 8` / `0x80` -> `129` (the arm guard is `d.len() >= 9`; a value with
bit 0 set is reported by the `D4..0 clear` conjunct anyway). Unexplained: 0.
