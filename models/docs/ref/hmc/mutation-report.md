<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# HMC mutation report (hmc5, 2026-12-07)

Driver: `tools/hmc/mutate.sh [hooks|emit|region|all]`, at most 8 workers, every test binary under `prlimit --as=8 GiB` and `timeout`, per-worker target dirs `/mnt/bulk/carc-target/hmc5-mut-*` (deleted after the run).
**Status (lane hmcsurvD, 2026-12-07): all three drivers are triaged with 0 unexplained; `tools/hmc/mutation-survivors.tsv` is empty (header only). Whole-crate totals are in section 3.**

## 1. Hooks (`hooks`, `tools/hmc/mutation-results.tsv`)
20 numeric limits hooked with `lim` / `limu` in `crates/hmc/src` shifted by +1 and -1 (40 mutants) and the 44 rules of `docs/ref/hmc/rules.md` switched off (`off:<id>`): **84 mutants, 84 killed, 0 survived, 0 not reached**.
The first run killed 82 and left 4 survivors, all closed:
* `seq_modulo:+1 / -1`: the hook sat on a dead line (`let _ = lim_seq`); the SEQ modulus is the 3-bit field width, not a limit. The dead hook was removed (no mutant remains).
* `fc3_min:-1`: no test sat at 14 tokens. New `fc3_one_token_beyond_each_limit_is_reported_14_and_1024` (and `fc3_the_first_request_is_judged_once_at_its_own_beat`, ps-exact) kill it.
* `max_tokens:+1`: no test at 1024 tokens. Same new test; `fc3_upper_limit_1023_tokens_...` (hand-fed, 16 x 64 tokens, report at the 16th TRET) judges the beat.

## 2. Emission sites of `chk.rs` (`emit`, `tools/hmc/mutation-source-emit.tsv`)
`tools/mutate/mutate.py` on every `self.v(Rule::X, ..)` site (disable, invert guard, literal +-1, comparison twin, `&&` / `||`): **217 mutants, 215 killed, 2 equivalent (0 unexplained)** (the first run had 4 equivalent; see "Reconciliation" below). The first run had 17 survivors; 13 are killed by new cited tests:
* `chk.rs:311` LNG limit 17 -> 18: `pk2_limit_a_header_with_lng_17_starts_a_packet_and_one_with_lng_18_cannot` (the impossible length is reported at the header beat).
* `chk.rs:474` `&&` -> `||` (IN1 repeated for every later packet): `in1_...` now feeds a second packet and demands exactly one report.
* `chk.rs:584` LK4 for an IRTRY with neither / both flags: `lk4_an_irtry_packet_with_neither_or_both_flags_is_reported_at_its_beat` (rules_lk2.rs).
* `chk.rs:612` `&&` -> `||` (a retransmitted packet with another SEQ would be LK7 instead of LK6): `lk6_negative_a_retransmitted_packet_with_another_sequence_number_...` with the new link quirk `replay_seq_add` (`link.rs`).
* `chk.rs:661/665/676/683` open loop exemptions and the FC3 first-request / upper-limit checks: `fc2_open_loop_exempts_only_the_hosts_token_returns`, `fc3_the_first_request_is_judged_once_at_its_own_beat`, `fc3_upper_limit_1023_tokens_...`, `fc1_open_loop_exempts_only_the_cubes_responses` (rules_misc.rs, hand-fed, report time checked).
* `chk.rs:736` PK6 for an ERROR response of another cube: `pk6_an_error_response_of_another_cube_is_reported`.

Equivalent (`tools/hmc/mutation-explained.tsv`): `chk.rs:496 1->2` (a revision 1.1 CMD is 6 bits, every since-2 command has code >= 0x40: test `pk3_every_command_is_from_revision_1_or_2_...`) and `chk.rs:496 2->3` (no command has since > 2, same test).

## 3. Whole-file source mutants (`region`, `tools/hmc/mutation-source-region.tsv`) - DONE (lane hmcsurvD)
**Whole-crate totals (all three drivers, 0 unexplained):** hooks 84 (84 killed); emit 217 (215 killed, 2 equivalent); region 2 594 production mutants = 2 419 killed + 49 compile-fail + 126 equivalent (argued; the emission sites are inside this count, see Reconciliation), 0 timeouts, 0 unexplained.
The region figure is the sum of the full-suite re-runs of every file group, none of them `--stage1-only`: cmd + timing_gen 627 (622 killed, 5 compile-fail, 0 survived; A), host 204 (159 killed, 45 equivalent; A), link 221 (213 killed, 8 equivalent; B, `docs/ref/hmc/mutation-region-b.md`), chk + pkt + phy 1 103 (1 030 killed, 17 compile-fail, 56 equivalent; C, `docs/ref/hmc/mutation-region-c.md`), cube + addr + atomic + mem + crc 439 (395 killed, 27 compile-fail, 17 equivalent; D, `docs/ref/hmc/mutation-region-d.md`). 627 + 204 + 221 + 1 103 + 439 = 2 594, the size of the first run. The first run counted 48 compile-fail and 1 812 killed; the re-runs build mutants again and count 49 compile-fail (the argued rows below are the same mutants). `tools/hmc/mutation-explained.tsv` has 126 argued rows (reconciled below).
History of this section (first run, before triage): 2 594 mutants: 1 812 killed, 48 do not compile, 734 survived. The survivors, by file: cmd.rs 151, host.rs 108, link.rs 83, timing_gen.rs 76, chk.rs 71 (non-emission code), pkt.rs 68, phy.rs 60, cube.rs 58, addr.rs 25, atomic.rs 17, mem.rs 15, crc.rs 2.
`mutate.py --region --invert-regions` over the production code (up to `#[cfg(test)]`) of addr, atomic, chk, cmd, crc, cube, host, link, mem, phy, pkt, rules, rules_since, timing_gen:
**2 594 mutants: 1 812 killed, 48 do not compile, 734 survived**. The survivors, by file: cmd.rs 151, host.rs 108, link.rs 83, timing_gen.rs 76, chk.rs 71 (non-emission code), pkt.rs 68, phy.rs 60, cube.rs 58, addr.rs 25, atomic.rs 17, mem.rs 15, crc.rs 2.
(Historical, written before triage; all are now triaged.) Expected classes at the time (to be confirmed one by one, not assumed): table literals of `cmd.rs` / `timing_gen.rs` (need a known-answer test of every field against the spec tables, or an unused-field argument); stimulus-side code of `host.rs` (traffic generator: equivalent when any legal traffic is legal, killed by a shape assertion when not); initial values (`0 -> 1`) that are overwritten before use (equivalent); the seed constants of `phy::seed` (any distinct non-zero seeds are legal: equivalent, with the PH2 distinctness test as the guard); atomic / address-map / memory golden code (judged by the SV cube and the golden Checker in the E2E runs, which share the code under mutation: known-answer unit tests are needed).
(The mutants of the unit-test modules, 1 000+ in the first pass, were removed from the results: mutating test code is not a target. `mutate.sh region` now stops at `#[cfg(test)]`.)

Update (lane hmcsurvA): cmd.rs, timing_gen.rs and host.rs are triaged (`docs/ref/hmc/mutation-region-a.md`): 227 + 108 survivors, 0 unexplained (cmd + timing_gen all killed, host 45 equivalent). link.rs (83) and the other files remain open (`tools/hmc/mutation-survivors.tsv`, 317 rows).

## Reconciliation of the argued rows (hmc6, 2026-12-08)

The earlier text said the lane tallies counted 126 region survivors against 124 region rows (128 rows, 4 of them emission-site rows) and left the difference of two unreconciled. Done group by group against the lane result files:
* Tallies: host 45, link 8, chk + pkt + phy 56, cube + addr + atomic + mem + crc 17 = 126. Rows of `mutation-explained.tsv` at the start of this lane: host 45, link 8, cube 9 + addr 4 + atomic 1 + mem 1 + crc 2 = 17, and chk 21 + pkt 13 + phy 24 = 58. Only group C differs, by two.
* The two extra rows were `chk.rs:378 disable InTiming` and `chk.rs:368 lit 3->4`: argued equivalent in the emit round, written before test `chk_ts1_on_an_active_link_is_in_order_and_ts1_deadline_uses_the_first_host_ts1` (mut_region_c.rs) existed. The full-suite region run of group C (`hmcsurvC/out/mutation-source-region.tsv`) lists both as KILLED by exactly that test and its 56 survivors are the other 56 rows (chk 19, pkt 13, phy 24). So the rows were wrong, the tally was right. The two rows are removed: `tools/hmc/mutation-explained.tsv` now has 126 rows = 126 region survivors, as tallied.
* The emission-site rows are not a separate population: the region driver visits the emission lines too (all 217 emit mutants are also in the region run), so the "4 emission rows" are the two stale rows plus `chk.rs:496 lit 1->2` and `2->3`, which stay (and are among the 126 region rows). The emit driver, re-run on the final tree: `mutants 217, killed 215, survived 2, compile-fail 0, timeout 0, unexplained: 0`.
* Whole-crate totals after the fix: hooks 84 / 84 killed; emit 217 = 215 killed + 2 equivalent; region 2 594 = 2 419 killed + 49 compile-fail + 126 equivalent (argued), 0 unexplained.
* Debug check (Lane rule "Mutation false-kill trap"): `cargo test -p hmc` in DEBUG (no --release) passes in every binary (14 binaries, 264 tests, 0 failed, 0 panics), so no mutant was falsely killed by a debug-only panic; no mutation re-run was needed for that.

## Final record after lane hmc6 (2026-12-08), on the final tree

* hooks: `hooks: limits 21, rules 47, test binaries 10; mutants 89, killed 89, survived 0, not reached 0` (the PS1 .. PS3 rules and the `tQUIESCE` hook added; `tools/hmc/mutation-results.tsv`).
* emit: `mutants 235, killed 233, survived 2, compile-fail 0, timeout 0, unexplained: 0` (`tools/hmc/mutation-source-emit.tsv`; the 2 survivors are the equivalents `chk.rs:496 1->2`, `2->3`).
* region, files chk.rs and host.rs re-run in full (`docs/ref/hmc/mutation-region-e.md`, `tools/hmc/mutation-region-e-chk-host.tsv`): 776 mutants = 696 killed + 15 compile-fail + 65 argued (chk 20, host 45), 0 unexplained. The other region groups are unchanged from the run of their lanes (1 889 mutants, 62 argued: link 8, pkt 13, phy 24, cube + addr + atomic + mem + crc 17). Whole-crate region: 2 665 mutants, 127 argued rows (`tools/hmc/mutation-explained.tsv` has exactly 127 rows), the rest killed or compile-fail, 0 timeouts, 0 unexplained.
* `tools/hmc/mutation-source-region.tsv` stays the record of the FIRST region run (it still lists the survivors that later lanes killed); the final per-file records are in the `mutation-region-[a-e].md` documents.
