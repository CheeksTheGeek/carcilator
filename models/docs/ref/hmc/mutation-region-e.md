<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# HMC region-mode mutation, lane hmc6: chk.rs and host.rs after the PS rules and the class generator

Scope: the code added by lane hmc6 to `crates/hmc/src/chk.rs` (PS1 .. PS3, `req_codes` / `rsp_codes`, the sleep snapshot) and `crates/hmc/src/host.rs` (`only` class generator, `hold` / `allow`, `issued_codes`), re-run over the whole of both files because the added lines moved the line numbers of every earlier argued row. Re-run: `ONLY="chk host" OUT_DIR=<scratch> tools/hmc/mutate.sh region` (copy `tools/hmc/mutation-explained.tsv` into `OUT_DIR` first). Stage 1 of chk.rs now includes `rules_ps`, of host.rs `class_runs`.

## Result
`ONLY="chk host"`, full suite, 8 workers, 0 timeouts: 772 mutants (chk 532, host 240) = 692 killed + 15 compile-fail + 65 survived; all 65 survivors are argued in `mutation-explained.tsv` (chk 20, host 45), `unexplained: 0`. Debug first: `cargo test -p hmc` (no `--release`) passes (16 binaries, 279 tests before the last additions; see the lane report for the final counts).

The earlier argued rows of both files (labels of the run of 2026-12-07) were carried over to the new line numbers by the key (file, kind, source text, mutation); 3 chk rows and 6 host rows were re-labelled by hand because the text of their line changed (`allow` / `hold` / `issued_codes` in `Host::new`, the `hold` condition of the issue line, the MODE-share line moved into the `else if` chain). Two host rows (of the first re-run) were killed by the tests added below and removed. A second host.rs re-run followed the fix of the host bookkeeping bug below (on_response); its rows were carried over to the new line numbers the same way.

## Tests added (class_runs.rs, rules_ps.rs)
* `a_new_host_has_issued_nothing_and_holds_no_allowance`, `hold_stops_new_requests_and_allow_lets_exactly_that_many_through`: `hold`, `allow` and the issue condition; `allow -= 1` by exactly one.
* `class_streams_carry_the_stimulus_the_generator_promises`: MODE packets address the scratch register, WRITE payloads are random in both halves, READ packets carry no payload, arithmetic atomics are never zero-masked, BWR / P_BWR masks are zero for between a quarter and three quarters of the packets.
* `the_response_and_request_code_sets_are_exact`: `req_codes` / `rsp_codes` are exactly the sets of the commands answered.
* `a_mode_slot_is_freed_by_the_mode_request_not_by_the_type_of_the_response` (class_runs.rs): model bug found by sweep seed 7 of config r11 (`+FAULT=4`, a write answered with MD_WR_RS): the host freed its single MODE slot by the TYPE of the response, so the next MODE request went out while one was open and the run reported TX5, TX7 and PK6 besides TX1. `Host::on_response` now frees the slot by the request of the tag.
* rules_ps.rs (12 tests): PS1 .. PS3 and the Table 101 flow codes.

## Equivalence arguments (the new rows)
* K4, K5, K10: the three old chk rows moved by the PS code (same sites and arguments as before).
* `chk.rs:871` `last.unwrap_or(0)` sits in the message of PS1 and `last` is `Some` there.
* H5 / H8 / H12: the old host rows (initial gap, MODE share, issue-condition pacing), same arguments as `mutation-region-a.md`.
* S1 (`host.rs:154`, `:155`): start and size of a MODE access in the class generator. Any pair inside the register is a legal MODE access, judged by the golden cube; the Rust-only tests compare the model with itself and cannot tell two ranges apart, the end-to-end run `+CLASS=4` against the SV register model exercises the real range (and `class_streams_carry_the_stimulus_the_generator_promises` pins the register field and that start and size vary).
* S2 (`host.rs:165`): the probability that a BWR mask is zero: 1/3 instead of 1/2, or `== 1` / `!=` (the same probability). The test pins "between a quarter and three quarters", which the 1/3 variant satisfies.
