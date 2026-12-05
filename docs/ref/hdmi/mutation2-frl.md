<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# Mutation of the FRL checker (`tools/hdmi2/mutate.sh`)

Driver: `tools/hdmi2/mutate.sh` (targets from `tools/hdmi2/gen_mutation_targets.py`, `crates/hdmi/src/mutation.rs`: every numeric limit through `lim("V21.<name>", v)`, every report through `enabled(rule id)`).
A mutant is killed when any test binary of the `hdmi` crate fails (`cargo test --release -p hdmi --features mutation`, each mutant under `prlimit --as=8589934592` and `timeout 600`).
Run of 2026-12-05 on the FRL tree, cores 17 .. 20: 74 targets (the 12 `V20.*` / `lim` rows and the 2.0 rules in the list belong to the SCDC slice and are reported by it), of which the 62 FRL targets are:

| Target kind | Count | Killed | Survived | Not reached (`na`) |
|-------------|-------|--------|----------|--------------------|
| `V21.*` limits, +1 and -1 each (15 limits) | 30 | 29 | 1 | 0 |
| rules `HDMI21-*` switched off | 32 | 32 | 0 | 0 |

No `na`: every `V21.*` limit and every rule is reached by a test. No mutant was "killed" by a crash or time-out (the runner reports `killed-by` per test name).

## Killers (what kills which limit)

| Limit | Value | Killed by |
|-------|-------|-----------|
| `V21.flt_ps` | tFLT 200 ms | `every_time_limit_is_exact_to_the_picosecond` (Bench with `t_flt_ps` = limit and limit + 1 ps), rule T3 negative |
| `V21.poll_ps` | 2 ms | the same test (`poll_ps` = 2 ms passes, 2 ms + 1 ps fails) |
| `V21.clear_ps` | 10 ms | the same test |
| `V21.respond_ps` | 10 ms | the same test |
| `V21.sink_start_ps` | 200 ms | the same test |
| `V21.rs_valid_ps` | 0 | `rs_valid_is_exact_to_the_ps_at_the_end_of_the_first_super_block` |
| `V21.lock_latency_ps` | one Super Block period | `lock_latency_is_exact_to_the_ps` |
| `V21.ssb_run` | 32 | `ssb_run_32_passes_33_fails` |
| `V21.sb_sum` | 2008 | the clean twin of every packet rule (every clean Super Block sums to 2008) and `SuperBlockSum` negative |
| `V21.gap_len` | 1 | `gap_length_one_passes_two_fails` |
| `V21.min_len` | 2 | `packet_length_limits_2_and_1023_pass_and_0_and_1_fail` |
| `V21.max_len` | 1023 | the same test (-1: a Map Length of 1023 is rejected) |
| `V21.rc_max` | 7 | `repeat_count_8_in_a_row_is_maximal_and_6_followed_by_the_same_character_is_not` |
| `V21.rate_max` | 6 | `rate_and_ffe_levels_limits` |
| `V21.ffe_max` | 3 | `rate_and_ffe_levels_limits` |

Every rule switched off is killed by that rule's negative in `scenario` (the negative expects exactly its own id and the clean twin expects none).

## Equivalent mutant (explained)

* **`V21.max_len` + 1** (the upper limit of a Map Length 1023 -> 1024): the Map Length is a 10 bit field (6.5.1: "10-bit FRL Packet Length field"), so a parsed `len` is at most 1023 and `len > 1024` can never be true; the
  mutant changes no behaviour of any reachable input. The test `the_map_length_field_cannot_exceed_1023` pins the field width. The -1 mutant (1022) is killed.

## Not mutated

Limits that are not hooked are enumerations the rules compare with literals (the Map Type values 1 / 2 / 3, the Table 6-37 bit positions, the LTP codes 1 .. 8 / 0xE / 0xF): they are covered by the exhaustive negatives (`reserved_map_types_all_fail`, `table_6_37_bit_positions`,
`every_link_training_pattern_is_checked_on_every_lane`, `ffe_ceiling_is_ffe_levels_and_steps_are_one`) and not by this run. The end-to-end Carcilator runs are not part of the mutation kill criterion.
