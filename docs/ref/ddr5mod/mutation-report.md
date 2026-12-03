<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# ddr5mod mutation report

`tools/ddr5mod/mutate.sh`: every numeric limit key of `mutation-keys.txt` (32 keys read through `mutation::lim` / `limu`) is offset by +1 and by
-1 with the cargo feature `mutation` (`DDR5MOD_MUTATE=<key>:<delta>`); the whole test suite of `crates/ddr5mod` runs against each mutant under
`prlimit --as=8589934592 -- timeout 900`. A mutant counts only when its key was read (the "applied" marker file); it is KILLED when at least one
test executable fails.

Result of the final run: **64 mutants, 64 killed, 0 survived, 0 unreached.** No survivor is left unexplained (there is none).

Survivors found by the first run and what closed them (kept as the record of why the extra tests exist):

| Key | Why it survived | Closed by |
|-----|-----------------|-----------|
| `tdcslhsk2_ps` (missing from the list) | the key was passed through a variable, the scanner did not see it | the call carries the literal key now |
| `ckd_pmin` ±1 | only the 1000 MHz edge of the clock range was probed; also the limit was 217 ps although 4600 MHz is 217.39 ps (217 ps is 4608 MHz) | limit 218 ps; `clock_period_limits_are_ps_exact` probes 217 / 218 ps and 1000 / 1001 ps |
| `hub_twc` ±1 | no test sat on the end of the write recovery time | `hub_write_recovery_window_is_ps_exact` (1 ps before / at the end) |
| `tpdex_ps` ±1, `tpdex_nck` | at 416 / 312 ps the 16 nCK term never dominated and the ceil of 10 ns did not move for +-1 ps | `pdex_rule_where_each_term_dominates`: 500 ps (20 nCK exactly), 303 ps (33.003 -> 34 nCK), 1000 ps (the nCK term) |
| `tstab02_ps` ±1 | the script sat on the clock grid, tSTAB02 never fell within 1 ps of an edge | 500 ps in SDR mode puts a rising edge exactly on the end of tSTAB02; the negative twin moves that edge 1 ps early |
| `alert_clear_nck`, `pmic_tov_half` | model choices, not spec limits | no key: plain constants documented as "defined here" |

Expectations never take their value from the mutated accessor: `tests/limits_kat.rs` holds the per-band control-word spacing (Table 190 of
each generation), tPDM, the ALERT_n width per data rate and the other constants as literals; the scenario scripts compute their at-limit
values from the spec formulas (`max(24 nCK, 15 ns)`, `max(16 nCK, 10 ns)`, 25 us, 25 us / 5 ms ...), not from the checker.

Not covered by the mutation run, and why: the SPD byte rules, command encodings and reserved-bit rules are bit-pattern rules without a numeric
limit (no key); each has a negative image / script and a clean twin (`tests/spd_rules.rs`, `tests/rcd_rules.rs`, `tests/db_rules.rs`). The
Carcilator RTL testbenches (`rtl/ddr5mod_ref`) contain no limits of their own.
