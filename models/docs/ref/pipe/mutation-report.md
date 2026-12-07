<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# PIPE checker (crates/pcie-pipe, `rules.rs`): mutation report

Method as in `docs/ref/usb2/mutation-report.md` (`tools/mutate/mutate.py`: every `self.check("PIPE-..", cond, ..)` / `self.event(..)` statement removed or its
condition replaced, the enclosing guard inverted, literals +-1, comparisons to the boundary twin, `&&` / `||` swapped; one build and
`cargo test --release -p pcie-pipe` per mutant).

## Result

| run | mutants | not compiled | killed | explained (equivalent) | unexplained |
|---|---|---|---|---|---|
| first run (the PHY / MAC model suites) | 298 | 23 | 229 | | 46 |
| after the new tests | 298 | 23 | 271 | 4 | **0** |

The model-driven suites (a real PHY model behind the checker) reach every rule but pin almost none of its constants: a bound is crossed by a wide margin or not
at all. `crates/pcie-pipe/tests/boundary.rs` drives the checker signal by signal with no PHY behind it and pins, from both sides: the reset-value rule's
re-arming (also when Reset# is released between two bad resets), the PhyStatus-held-after-reset and request bounds (`status_bound`), the whole PowerDown
transition matrix (P0 <-> P0s/P1/P2, free PHY-specific states 4 and 5), the Rate / Width encodings against `max_rate`, the rate-change preconditions in P0 and
P1, a detect request while another request waits, the loopback RxValid rule (more than 64 loopback cycles and 16 RxValid-low cycles, from either side), RxValid in
P2 and the PCLK-less states, the asynchronous power change handshake (4 PCLK after the acknowledge, `status_bound` without one, a stray acknowledge on its third
cycle), the TxDataValid cadence (constantly high where N = 1, N = 2 spacing, not judged from 8.0 GT/s), RxDataValid from the fifth valid word, RxStandbyStatus
within 8 cycles in P0 / P0s only, and the message-bus read-completion / write_ack-bound rules. No checker defect was found.

## Equivalent mutants (4)

| site | mutant | reason |
|---|---|---|
| `rules.rs:381` | `m.power_down > 3` -> `>= 3` and `> 2` | The left operand `m.power_down == pd::P2` (P2 = 3) already covers 3, so all three give the set {3, 4, 5, ..}. |
| `rules.rs:450` | `self.cycle > 4` -> `>= 4` and `> 3` | The last operand `settled()` is `rx_valid_run > 4`: a run of five RxValid cycles needs five cycles, so `cycle >= 5` is implied. (The stricter `> 5` is killed.) |
