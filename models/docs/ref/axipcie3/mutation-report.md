<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# axipcie3 mutation report

`tools/mutate/mutate.py --pkg axipcie3` on `crates/axipcie3/src/chk.rs` (every `self.flag(Rule::..)` site: disable, condition, literal +-1, comparison, `&&`/`||`) and, as
token regions, on the pure model files `resp.rs`, `regs.rs` (lines 100-185), `xlate.rs`, `master.rs`, `msi.rs`, `order.rs`, `shell.rs`. Each mutant is built and tested with
`cargo test --release -p axipcie3` (8 workers, 8 GiB cap, 900 s timeout; a timeout never counts as a kill). Raw rows: `mutation-results/`.

| run | what | killed | survived | does not compile |
|---|---|---|---|---|
| run1 (`run1.tsv`) | all 117 mutants | 88 | 23 | 6 |
| run2 (`run2-survivors.tsv`) | the 23 survivors, after `tests/mutants.rs` and the new boundary cases | 19 | 4 | |
| run3 (`run3.tsv`) | `chk.rs:367` after the odd-address case | 1 | 0 | |

Final: 108 killed, 3 survivors (all equivalent, below), 6 mutants that do not compile (`&&` -> `||` inside a `let` chain, `chk.rs:268-270`; not counted).

## Survivors closed by a new test

| mutant | test |
|---|---|
| `chk.rs:179,185,191` `&&` -> `||` (a bad burst or strobe offered without the handshake) | `mutants.rs::handshake_needed_for_every_master_check` |
| `chk.rs:187` disable A3-MST-1 on AR | the same test (AR with a FIXED burst) |
| `chk.rs:270-273` the interrupt_out checks (address match, value compare, `mask == 0`) | `interrupt_out_follows_decode_mask_and_global_disable` |
| `chk.rs:307` `min(5)` clamp of msi_vector_width | `msi_vector_count_clamps_at_32` |
| `chk.rs:348` disable A3-RST-1 while `sys_rst_n` is low | `ctl_reset_must_stay_low_while_sys_rst_n_is_low` |
| `chk.rs:365-367` the 4 KB page arithmetic (`len + 1`, `end - 1`, `0xfff`, size clamp) | `boundary_arithmetic_of_the_4k_check` |

## Equivalent survivors

| mutant | argument |
|---|---|
| `chk.rs:336` `1000` -> `999`, `1001` | the sentinel only has to exceed the edge count 3 that the rule compares against; `rst_edge` is incremented from it and never compared with 1000. Any value above 3 produces the same reports. |
| `chk.rs:365` `size.min(7)` -> `min(8)` | `size` is a 3-bit AXI field (at most 7); the clamp only exists for the `u8` the monitor stores, and no interface value reaches it. |
