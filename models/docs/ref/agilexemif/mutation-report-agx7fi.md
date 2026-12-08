<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# Mutation report: Agilex 7 F/I-Series Avalon-MM front end and monitor (lane agx7fi)

Targets: `crates/agilex-emif/src/avl_chk.rs` (the port monitor: every `self.v(AvlRule::..)` emission site, plus token / guard mutants over lines 70-319) and
`crates/agilex-emif/src/avl_front.rs` (the front end: token / guard mutants over lines 100-234, `cycle`, `hold_head`, `ord_swap`, `idle`).
Driver: `tools/mutate/mutate.py --pkg agilex-emif ... --invert-regions --workers 8 --timeout 300 --cap-as 8589934592 --stage1 'avl_=fi_rules,fi_faults,fi_clean,fi_front' --stage1-only --no-baseline`.
Only the `fi_*` test binaries can see these two files (the AXI path never calls them), so stage 1 is the whole relevant suite. Before the first round `cargo test -p agilex-emif`
in DEBUG passed (93 tests; the mutation driver builds in debug: an overflow or debug_assert that passes in release would have falsely killed every mutant). No mutant ended in a timeout
or a memory-cap kill (no `cap-timeout` row), so every KILLED row is a test failure. Raw rows: `mutation-agx7fi-results/round{1,2,3}.tsv`.

| round | mutants | killed | compile failure | survived |
|---|---|---|---|---|
| 1 (tests as of commit 947f3ecab) | 289 | 217 | 8 | 64 |
| 2 (the 64 survivors, after `fi_rules.rs` bookkeeping tests and `fi_front.rs`) | 64 | 56 | 0 | 8 |
| 3 (the 8 survivors, after the two `ord_swap` drip tests) | 8 | 2 | 0 | 6 |
| total | 289 | 275 | 8 | 6 (all equivalent, below) |

The 8 compile failures are `&&->||` swaps whose operands are not `bool` (lines 136, 212, 213, 237, 253, 259, 260, 296): the mutant does not build, so it is not counted.

## What the first round found (the tests added, by area)

* Monitor bookkeeping: counters (`reads`, `writes`, `beats_checked`, `allowed`), the 2000-violation cap (1999 / 2000 / 2001 boundary), `shadow()`, the allowed-rule path (an allowed ambiguous
  report must not be re-attributed later, which would have rewritten an unrelated recorded violation), the beat number in the report text (`fi_rules.rs`).
* Attribution corners of the data check (the part a pin-level fault run cannot see): a clean read clears the value a masked lane would have held (`a_clean_read_clears_...`), BE-1 explaining exactly 2 lanes is firm and
  1 lane is not, ORD-1 needs the WHOLE word of the other burst to match (lane 0 included) and counts its difference over lanes known on both sides only (2 lanes firm, 1 lane not).
* Front end (`fi_front.rs`, on a recording backend): the byteenable is the backend strobe and 0 pushes nothing, a read operation carries no strobe or data, DataFlip flips bit 0 of lane 0,
  ExtraValid is one pulse 3 clocks after the port goes idle and only after a read (and not inside a long burst), the OrdSwap hold is exactly 600 clocks and restarts for the next burst, the pair swap needs both bursts whole
  (drip test), the hold counts from the clock the first burst is whole, ready drops after 49 accepted beats against a blocked backend, `idle()` is false for each of ops / pend / rq / mid-burst.

## Survivors with a written equivalence argument (6)

| line | mutant | argument |
|---|---|---|
| avl_chk.rs:251 | `skip(1)` -> `skip(0)` | with `skip(0)` the current burst is also a candidate for the "swapped with a neighbour" hypothesis. Its candidate word is the expected word `e`; the hypothesis needs `whole(x)`, i.e. `x.data == received` on all lanes with `x.known == ALL`. This code runs only when a known lane of `e` differs from the received word, so `x == e` cannot equal the received word. The candidate never fits. |
| avl_chk.rs:272 | `d > 0` -> `d >= 0` | the BE-1 hypothesis is only built when the beat has a mismatching lane. `fits` means the hypothesis value equals the received value on every known lane; at the mismatching lane the received value differs from the shadow, so the hypothesis value differs from the shadow there, so `d >= 1` whenever `fits` holds. `d > 0` is implied by `fits`. |
| avl_front.rs:131 | `self.reads += 1` -> `+= 2` | `reads` is only compared with `> 0` (the ExtraValid fault does not inject before the first read). 1 and 2 are both `> 0`. |
| avl_front.rs:113 col 147 | `hold: 0` -> `1` | `ord_swap` runs in every call of an OrdSwap front end and sets `hold = 0` in every call without a completed burst in the queue (the `else` branch), which includes the first call; the initial value is never read. (`fi_front::ord_swap_holds_a_lone_burst...` pins the value after idle clocks.) |
| avl_front.rs:113 col 171 | `idle_run: 0` -> `1` | `idle_run` is compared with `== 3` only together with `reads > 0`. A read call is not idle (its command is queued or its data valid) and sets `idle_run = 0` first, so the initial value is overwritten before any read; before the first read the pulse cannot fire whatever the value is. |
| avl_front.rs:204 | `if self.nohold > 0` -> `> 1` | `nohold` is set to 2 together with a swap of two complete bursts, and the release loop of the SAME call releases both of them (both are complete, `nohold` counts down once per burst end), so every call starts with `nohold == 0`. The early return is never taken; `> 0` and `> 1` are both dead. (The `nohold = 2` -> `3` mutant, which changes how many bursts are released unheld, IS killed by `ord_swap_swaps_two_bursts_then_two_more_...`.) |
