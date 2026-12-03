<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# ddr5mod mutation report

`tools/ddr5mod/mutate.sh`: every numeric limit key of `mutation-keys.txt` (50 keys read through `mutation::lim` / `limu`: the 32 of round 1 and the 18 of the sideband bus) is offset by +1 and by
-1 with the cargo feature `mutation` (`DDR5MOD_MUTATE=<key>:<delta>`); the whole test suite of `crates/ddr5mod` runs against each mutant under
`prlimit --as=8589934592 -- timeout 900`. A mutant counts only when its key was read (the "applied" marker file); it is KILLED when at least one
test executable fails.

Result of the final run (round 2, on the final tree): **100 mutants, 100 killed, 0 survived, 0 unreached.** No survivor is left unexplained (there is none).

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

New in round 2 (the 18 sideband keys): `tlow_od_ps`, `tlow_pp_ps`, `thigh_od_ps`, `thigh_pp_ps`, `tsu_sta_od_ps`, `tsu_sta_pp_ps`, `thd_sta_od_ps`, `thd_sta_pp_ps`,
`tsu_sto_od_ps`, `tsu_sto_pp_ps`, `tbuf_ps`, `tsu_dat_od_ps`, `tsu_dat_pp_ps`, `tdout_max_ps`, `thddat_max_ps`, `tdout_min_ps` (the pin monitor, JESD403-1C
Table 37) and `taval_ps`, `ttimeout_max_ps` (each read by the target engine and the monitor). Every one is held as a literal in `tests/i3c_limits.rs`: a waveform at
the limit stays clean and one picosecond inside it shows exactly its rule, for both the open-drain and the push-pull value; `taval_ps` and `ttimeout_max_ps`
have separate engine-level (`Tgt::eval` at exact picoseconds) and monitor-level tests, so a mutant of the shared key is killed twice. The shared
CKD key `ckd_tstab` is read by `Ckd` and by the independent `CkdMon`; `tests/ckd_scen.rs` and `tests/ckd_rules.rs` kill it.

Not covered by the mutation run, and why: the SPD byte rules, command encodings and reserved-bit rules are bit-pattern rules without a numeric
limit (no key); each has a negative image / script and a clean twin (`tests/spd_rules.rs`, `tests/rcd_rules.rs`, `tests/db_rules.rs`). The
Carcilator RTL testbenches (`rtl/ddr5mod_ref`) contain no limits of their own.
Round 2 code without a mutation key, with the reason (none is a numeric limit of the specification):

* `mrdimm::check_period` and `ranges`: the frequency ranges are table values of the standard (rank mode 2400 ~ 3248 MHz, ...); `tests/mrdimm.rs` tests every range edge
  and one picosecond / one megahertz outside it (`period_form_is_exact_on_every_range_edge`), `scenarios_clean_and_violating` the Carcilator scenarios.
* `mrdimm::lfsr_next`, `crc8_d64`, `lfsr8_next`, `cs_mode`, `rank_mode_qcs`, `mdb_bcom_decode`: bit-pattern and table rules; each is compared with the numbers
  printed in the standard (`tests/mrdimm_digital.rs`: the 33 rows of Table 17, the term sets of the CRC equation, every row of Tables 7 / 8 / 17).
* Pin monitor constants that are not limits of the text: the contention threshold (an overlap shorter than 1 ns is a delta-cycle artefact of the simulator, not contention;
  "defined here"), the engine's output delays (5 ns normal, 20 ns for the `late_out` defect, 150 ns for the `ack_pp` defect) and the read T-bit conventions.
* The PMIC / TS5111 scenario judges: the probe margins (2 ns around a model value or a limit, 100 / 200 us around the sequence steps) are scenario design values; the
  limits themselves (`pmic_*`, `ts_tsense`, ...) are the keys of round 1.
* `CkdMon` expectations (reset -> LOW, disabled -> LOW, PLL not stable -> unknown, else the mapped input): bit-pattern rules; `ckd_scen` shows each defect is caught by exactly its rule.
