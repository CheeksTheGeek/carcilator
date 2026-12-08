# Mutation report: crates/pipe71 (rule-level, tools/mutate/mutate.py)

Command (final tree, commit b9de0380 and later): `tools/mutate/mutate.py --pkg pipe71 --files crates/pipe71/src/checker.rs crates/pipe71/src/tables.rs crates/pipe71/src/mbus.rs
--region crates/pipe71/src/tables.rs:24-172:tables --region crates/pipe71/src/mbus.rs:20-108:mbus --workers 4 --cap-as 8589934592 --timeout 600` (every mutant builds and runs the whole
`cargo test -p pipe71` in a private copy under a memory cap; tables.rs and mbus.rs have no emit call, so their function bodies are token-mutated by region).

| file | mutants | killed | survived | unexplained |
|---|---|---|---|---|
| checker.rs | 636 | 631 | 5 | 0 |
| tables.rs | 152 | 150 | 2 | 0 |
| mbus.rs | 61 | 61 | 0 | 0 |
| total | 849 | 842 | 7 | 0 |

No mutant timed out and none was counted as killed by a timeout.

## How the count got to zero (three rounds)

| round | tree | mutants | survivors | what closed them |
|---|---|---|---|---|
| 1 | first complete checker | checker.rs 649, tables.rs + mbus.rs 213 | 81 + 52 | `tests/numbers.rs` (boundaries of every rate / payload / width threshold and the message-bus byte layout), `tests/survivors.rs` (20 tests: MacCLK, message-bus framing, SATA low-power rate change, LFPS in the right mode and state, USB4 receive LFPS per PowerDown state, TxElecIdle per-bit rules in P0s / P1, NELB handshake operations, ps-exact ready / status bounds), checker simplifications (redundant clauses removed, so they stop being mutation targets: `status_run`, `PclkChangeOk` second check, `m2p != 0`), MacCLKAck needs a running clock (rule extended) |
| 2 | after round 1 | 7 + 4 | 7 + 4 | `tests/survivors2.rs` (half handshake, SATA state 1 exit bound), strobe rounding tests |
| 3 | after the cascades found by the Carcilator fault runs (`cascade*.rs`) | 849 | 7 | none left that can be killed |

## The 7 survivors are equivalent mutants

1. `checker.rs` `if e.pclk_hz != 0` -> `!= 1`. The two comparisons inside that `if` multiply by `hz`; at `hz == 0` both products are 0 and neither can fire, so the guard only documents that
   a stopped PCLK has no cycle to judge. `hz == 1` is not a PCLK.
2. `checker.rs` `1_000_000_000_000` -> `+ 1` in the `SyncOut` comparison. The left side is `out_change_ps * 4 * hz`, a multiple of 4; `10^12` is a multiple of 4 and `10^12 + 1` is not, so no
   input can equal `10^12 + 1` and `> 10^12` and `> 10^12 + 1` accept the same inputs.
3. `checker.rs` the same in the `SyncIn` comparison (`3 * 10^12`, left side `in_change_ps * 4 * hz`): same argument.
4. `checker.rs` `m.tx_elec_idle & !used & 0xf` -> `& 14`. `used` always contains bit 0 (at least one TxElecIdle bit is used), so `!used` has bit 0 clear and `& 0xf` equals `& 14`.
5. `checker.rs` `(1..=n).any(...)` -> `(0..=n)`. For `k = 0` the pattern `top_k(0)` is 0, which `v == 0` already accepts.
6. `tables.rs` `n >= 1` -> `n >= 0` in `strobe_n`. The function returns `None` for a capacity below 1.000 before this line, so `n = (m + 500) / 1000 >= 1` there.
7. `tables.rs` `25_600_000_000` -> `25_600_000_001` (USB4 PAM3 symbol rate). The accepted pclk set differs only if some integer pclk gives a baud (28 x pclk) at distance exactly 25_600_001 above
   or 25_600_000 below the target: 25_625_600_001 and 25_574_400_000 are not multiples of 28, so no pclk sits on either edge (the edges that are reachable, 25_625_600_000 and 25_574_400_028,
   are pinned by `numbers.rs`).

The rounding mutants of `strobe_n` (`500` -> `499` / `501`, divisor `1000` -> `999` / `1001`) were survivors of round 1 and are killed (`strobe_rounds_to_the_nearest_integer_up_to_large_n`): they
differ from N = 15 up, where the 3.5% tolerance exceeds half a unit, and from N = 600 for the divisor.

## What the mutation run does not see

Mutation exercises the checker against `cargo test -p pipe71`. The end-to-end runs (`tools/pipe/run_p71.sh`, `docs/design/pipe71.md`) are not part of it: they found four checker
defects mutation had not (a PHY's answer to an illegal MAC request counted as a second violation; the reset power state taken from the pins instead of the specification; a reserved
encoding opening a request; an illegal detect judged by its answer), each now a test in `tests/cascade*.rs`.
