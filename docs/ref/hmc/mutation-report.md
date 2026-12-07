<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# HMC mutation report (hmc5, 2026-12-07)

Driver: `tools/hmc/mutate.sh [hooks|emit|region|all]`, at most 8 workers, every test binary under `prlimit --as=8 GiB` and `timeout`, per-worker target dirs `/mnt/bulk/carc-target/hmc5-mut-*` (deleted after the run).
**Status: hooks and emission sites are complete with 0 unexplained; the whole-file `region` driver is NOT triaged: 734 production survivors are listed in `tools/hmc/mutation-survivors.tsv` and are open work.**
Do not read this as "zero unexplained over crates/hmc/src": it is zero for drivers 1 and 2 only.

## 1. Hooks (`hooks`, `tools/hmc/mutation-results.tsv`)
20 numeric limits hooked with `lim` / `limu` in `crates/hmc/src` shifted by +1 and -1 (40 mutants) and the 44 rules of `docs/ref/hmc/rules.md` switched off (`off:<id>`): **84 mutants, 84 killed, 0 survived, 0 not reached**.
The first run killed 82 and left 4 survivors, all closed:
* `seq_modulo:+1 / -1`: the hook sat on a dead line (`let _ = lim_seq`); the SEQ modulus is the 3-bit field width, not a limit. The dead hook was removed (no mutant remains).
* `fc3_min:-1`: no test sat at 14 tokens. New `fc3_one_token_beyond_each_limit_is_reported_14_and_1024` (and `fc3_the_first_request_is_judged_once_at_its_own_beat`, ps-exact) kill it.
* `max_tokens:+1`: no test at 1024 tokens. Same new test; `fc3_upper_limit_1023_tokens_...` (hand-fed, 16 x 64 tokens, report at the 16th TRET) judges the beat.

## 2. Emission sites of `chk.rs` (`emit`, `tools/hmc/mutation-source-emit.tsv`)
`tools/mutate/mutate.py` on every `self.v(Rule::X, ..)` site (disable, invert guard, literal +-1, comparison twin, `&&` / `||`): **217 mutants, 213 killed, 4 equivalent (0 unexplained)**. The first run had 17 survivors; 13 are killed by new cited tests:
* `chk.rs:311` LNG limit 17 -> 18: `pk2_limit_a_header_with_lng_17_starts_a_packet_and_one_with_lng_18_cannot` (the impossible length is reported at the header beat).
* `chk.rs:474` `&&` -> `||` (IN1 repeated for every later packet): `in1_...` now feeds a second packet and demands exactly one report.
* `chk.rs:584` LK4 for an IRTRY with neither / both flags: `lk4_an_irtry_packet_with_neither_or_both_flags_is_reported_at_its_beat` (rules_lk2.rs).
* `chk.rs:612` `&&` -> `||` (a retransmitted packet with another SEQ would be LK7 instead of LK6): `lk6_negative_a_retransmitted_packet_with_another_sequence_number_...` with the new link quirk `replay_seq_add` (`link.rs`).
* `chk.rs:661/665/676/683` open loop exemptions and the FC3 first-request / upper-limit checks: `fc2_open_loop_exempts_only_the_hosts_token_returns`, `fc3_the_first_request_is_judged_once_at_its_own_beat`, `fc3_upper_limit_1023_tokens_...`, `fc1_open_loop_exempts_only_the_cubes_responses` (rules_misc.rs, hand-fed, report time checked).
* `chk.rs:736` PK6 for an ERROR response of another cube: `pk6_an_error_response_of_another_cube_is_reported`.

Equivalent (`tools/hmc/mutation-explained.tsv`): `chk.rs:378 disable InTiming` and `chk.rs:368 3->4` (the cube-TS1 lateness report duplicates the armed pending deadline that `pending_check` reports at the same beat with the same limit; h_ts1 refreshed per beat is read only by that duplicate), `chk.rs:496 1->2` (a revision 1.1 CMD is 6 bits, every since-2 command has code >= 0x40: test `pk3_every_command_is_from_revision_1_or_2_...`) and `chk.rs:496 2->3` (no command has since > 2, same test).

## 3. Whole-file source mutants (`region`, `tools/hmc/mutation-source-region.tsv`) - OPEN
`mutate.py --region --invert-regions` over the production code (up to `#[cfg(test)]`) of addr, atomic, chk, cmd, crc, cube, host, link, mem, phy, pkt, rules, rules_since, timing_gen:
**2 594 mutants: 1 812 killed, 48 do not compile, 734 survived**. The survivors, by file: cmd.rs 151, host.rs 108, link.rs 83, timing_gen.rs 76, chk.rs 71 (non-emission code), pkt.rs 68, phy.rs 60, cube.rs 58, addr.rs 25, atomic.rs 17, mem.rs 15, crc.rs 2.
They are not triaged. Expected classes (to be confirmed one by one, not assumed): table literals of `cmd.rs` / `timing_gen.rs` (need a known-answer test of every field against the spec tables, or an unused-field argument); stimulus-side code of `host.rs` (traffic generator: equivalent when any legal traffic is legal, killed by a shape assertion when not); initial values (`0 -> 1`) that are overwritten before use (equivalent); the seed constants of `phy::seed` (any distinct non-zero seeds are legal: equivalent, with the PH2 distinctness test as the guard); atomic / address-map / memory golden code (judged by the SV cube and the golden Checker in the E2E runs, which share the code under mutation: known-answer unit tests are needed).
(The mutants of the unit-test modules, 1 000+ in the first pass, were removed from the results: mutating test code is not a target. `mutate.sh region` now stops at `#[cfg(test)]`.)

Update (lane hmcsurvA): cmd.rs, timing_gen.rs and host.rs are triaged (`docs/ref/hmc/mutation-region-a.md`): 227 + 108 survivors, 0 unexplained (cmd + timing_gen all killed, host 45 equivalent). link.rs (83) and the other files remain open (`tools/hmc/mutation-survivors.tsv`, 317 rows).
