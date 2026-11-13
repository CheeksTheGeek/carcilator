# v9-gatebud: wire folding under a code-size budget

Base 46720d3a. CPUs 4-7,20-23, cycles on CPU 5. EH1 dhry `+iterations=1500`.

## 1. The cliff (found)
Hiperf, four-state default, `CARC_GATE_SINGLE=0` (cap 0) against the shipped cap 1 (same binary, generation-time switch):

| | cap 1 | cap 0 |
|---|---:|---:|
| static units after the gate pass (flattened plan) | 19 093 | 33 453 |
| clusters (mincut) | 1 319 | 2 743 |
| `dc` functions inlined (`always`) / outlined | 998 / 321 | 2 392 / 351 |
| `dc_x` (slow path) source | 1.66 MB | 3.70 MB |
| text | 19.7 MB | 24.9 MB |
| instructions | 61.36 G | 61.80 G |
| cycles | 26.2 G | 36.0 G |
| `ex_ret_brn_misp` | 66 M | 206 M |
| `ex_ret_brn_ind_misp` (indirect) | 14 M | 189 M |

The extra branch misses are all indirect: `stat.rs::dispatch_seq_dw` uses the bit-test dirty-walk words (a direct call behind each
bit test, groups of 8) only up to `DW_SEQ_MAX = 2048` clusters; above it each dirty word dispatches through a table of function
pointers indexed by the first set bit (data dependent: mispredicted). Cap 1 has 1 319 clusters (bit tests), cap 0 has 2 743 (table).
Not the crate split, not the huge-text remap (both remap fine: 20.9 / 23.1 MB), not inlining of `dc` (more are inlined at cap 0).

Cap 0 with the dispatch threshold raised (`CARC_GATE_SINGLE=0 CARC_DW_SEQ_MAX=6000`, 7 interleaved runs): hiperf 58.24 G instructions,
cycles 25.86 G against 25.81 G for cap 1, branch misses 36 M: the cliff is the dispatch threshold, nothing else. Asic cap 0: 49.75 G, 1 030
clusters (cap 1: 8xx), never near 2 048.

## 2. Rule (default on)
1. `DW_SEQ_MAX` 2048 -> 3072 (`stat.rs`; OpenTitan's 4 436 clusters, the case that set the limit, stays on the table).
2. Big mode, four-state: cap 0 under a unit budget. `gate.rs` probes the pass at cap 1 on a clone (units left = comb units - removed procs - dead
   units), the budget of kept one-operation one-site wires is `unit_limit() - units_at_cap1`, `unit_limit() = dw_seq_max * cluster_steps * 3/4`
   (27 648 at 12 steps). `carc_opt::gate` (`keep_cap`, `keep_budget`) keeps such a wire while the budget lasts, folds it after. Hiperf:
   32 236 units, 14 999 at cap 1, budget 12 649, 2 362 clusters (cap 0 unbudgeted: 2 743). Asic: budget 19 158 >= the 3 819 wires: pure cap 0.
   Off: `CARC_NO_GATE_BUDGET=1` (v9-eh1c rules), `CARC_GATE_UNIT_LIMIT=<n>`.
3. Reducer `big_mode_wire_folding_keeps_wires_only_under_the_unit_budget` (xspec, `CARC_XB_CHECK=1`): native == interpreter at the default, with limit 0 and
   with the budget off; default keeps more units than limit 0; limit 0 equals the budget-off (cap 1) unit count. Unit test `the_keep_budget_is_the_room_under_the_unit_limit`.

## 3. Per-change table (instructions G; cycles min of 11 interleaved, CPU 5; stdout md5 identical to the cap-1 build)
| design | cap-1 instr | new instr | change | cap-1 cycles | new cycles | Verilator instr / cycles | new / Ver (instr, cyc) |
|---|---:|---:|---:|---:|---:|---|---|
| EH1 asic | 52.574 | 49.751 | -5.4 % | 19.73 (med 20.07) | 19.66 (med 19.77) | 39.069 / 11.42 | 1.273, 1.722 |
| EH1 hiperf | 61.360 | 57.450 | -6.4 % | 25.52 (med 25.82) | 24.54 (med 24.90) | 41.767 / 15.20 | 1.375, 1.614 |
| EH1 hiperf two-state | 27.182 | 27.182 | 0 | 8.8 | 8.80 | | |
| E902 cmark | 30.416 | 30.416 | 0 | 11.5 | 11.52 | | |
| EL2 dhry | 9.055 | 9.055 | 0 | 3.55 | 3.58 | | |
Asic gains the full cap-0 instructions (49.75) but its cycles are flat (branch misses 65 -> 83 M); hiperf gains 3.8 % cycles.

## 4. Gates
fmt, clippy -D warnings clean after the last edit; `carc-opt` tests pass; `CARC_XB_CHECK=1 cargo test -p carc-codegen-native --no-fail-fast`: 175 pass, 2 fail (the two known base failures);
`lazyread::assertion_selects_of_a_wide_native_field_read_the_words` failed once under load, passes alone (known flake).
