<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# HMC region-mode survivors, lane A: cmd.rs, timing_gen.rs, host.rs (link.rs open)

Scope of lane hmcsurvA: the 418 survivors of `tools/hmc/mutation-survivors.tsv` in `cmd.rs` (151), `host.rs` (108), `link.rs` (83), `timing_gen.rs` (76).
Re-run with `ONLY="cmd timing_gen host" MUT_EXTRA=--stage1-only tools/hmc/mutate.sh region` (`OUT_DIR` set to a scratch directory so the full-region TSV is not overwritten); the stage-1 test for these files is `crates/hmc/tests/mut_region_a.rs`.

## Result

| file | mutants | killed | compile-fail | equivalent (written below) | unexplained |
|---|---|---|---|---|---|
| cmd.rs + timing_gen.rs | 627 | 622 | 5 | 0 | 0 |
| host.rs | 204 | 159 | 0 | 45 | 0 |
| link.rs | not re-run | | | | 83 open, see `docs/ref/hmc/wip/STATE.md` |

## cmd.rs and timing_gen.rs: killed, none equivalent

All 227 survivors were table literals. `mut_region_a.rs` holds an independent copy of every table:
* `cmd_table_every_field_of_every_command_matches_tables_23_100_101`: all 63 commands, every field (symbol, 7-bit CMD code in binary, class, packet length in FLITs, response, data bytes, posted, atomic, first revision). The symbols, codes and request lengths were also checked mechanically against the text of HMC 2.1 Table 23 (53 of 54 request rows parse; CASZERO16 wraps in the extract and was read by eye).
* `cmd_lookups_by_code_name_and_revision_follow_the_table`, `cmd_named_codes_of_responses_and_flow_commands_are_tables_100_101`.
* `errstat_codes_follow_tables_17_to_22`: every `errstat::` constant against the bit patterns of Tables 17 .. 22.
* `timing_limits_are_the_picosecond_values_of_tables_112_113` (all 28 limits as `value * unit`), ordering, and `unit_interval_is_the_reciprocal_of_each_table_108_bit_rate` (UI = 1e7 / rate-in-0.1-Gb/s fs, rounded).

## host.rs: killed

The host is a seeded stimulus generator, so its tests state what the host promises rather than a random stream: `xorshift64*` known answers (Vigna 2014, defined here), the default configuration, a window never exceeded and reached, at most 3 queued packets, the TAG rule (non-posted tags unique among the outstanding ones, 11-bit wrap at 2048 / 9-bit at 512, checked against a peer that never answers TAG 0, HMC 2.1 "must not be used in another request packet until a response tag with the same tag number is returned"), the rev 1.1 command subset, the address width of each density (32 / 33 bits), MODE accesses well formed (start < 24, start + size <= 32), the atomics / MODE / posted switches, the zero bit-write mask, source link ID, ERROR-response counting, and the initial TRETs announcing the whole input buffer before the first request ("After the TRET packets are transmitted ... the requester can now start sending"). 159 of 204 mutants are killed.

## host.rs: equivalent mutants (45, rows in `tools/hmc/mutation-explained.tsv`)

* H1 (`host.rs:101:48`) seed whitening constant: the seed only names a stream; any other multiplier names another, equally legal stream.
* H2 (`101:73`) `| 1` -> `| 2`: the xorshift state is nonzero for every seed (including seed 0, pinned by `host_seed_zero_still_gives_a_varied_stream`).
* H3 (`106:20`) pool 47 instead of 48 blocks: working-set size of the stimulus, no rule depends on it.
* H4 (`106:73`) `(1<<bits)-1` -> `-2`: differs in bit 0, which the following `& !15` clears.
* H5 (`108:172`, `214:29`, `228:38`) first-request gap 1, gap `> 1`, gap range 3 / 5: idle clocks between requests, pacing only.
* H6 (`125:32`, `125:41`) `0xF0` -> `0xF1`, `!15` -> `!14` on an operand with bits 7:4 only: identical results.
* H7 (`125:72`) block mask `bytes - 1` -> `bytes - 2` (bit 0, already clear) or `bytes` (one address bit above the block flips): still an address inside the cube.
* H8 (`134`, `137`, `138`, `142`, `147`, `154`, `160`, `161`, `163`, `172`) percentage thresholds and coin flips of the traffic mix (+-1 point, `<` -> `<=`, `== 0` -> `== 1`, swapped halves): the mix changes by a point, every command class is still issued.
* H9 (`135:88`) `<= 128` -> `<= 129`: request sizes are multiples of 16.
* H10 (`152:31`) `len >= 16` -> `>= 15`: data lengths are multiples of 16.
* H11 (`182:45`) the TAG of a posted request has no response, so any 11-bit value is legal (the mask mutants are killed by `ptags` checks).
* H12 (`210:82`, `210:79`, `216:115`, `216:139`, `216:136`) the host starts / issues at `tokens >= 0` or `> 1`, or keeps 2 instead of 3 queued packets: the link layer (`LinkEnd::tx`) holds every packet until `tokens >= LNG`, so these only move a request by a clock; the "TRETs first" order (`210` `&&` -> `||`, `invert`, `==` -> `!=`) is killed by `host_sends_its_initial_tokens_before_the_first_request`.

## link.rs: open

83 survivors are not triaged; see `docs/ref/hmc/wip/STATE.md`.
