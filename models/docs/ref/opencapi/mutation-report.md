<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# OpenCAPI mutation report

Two drivers, both run on the tree of this report (lane ocapi2, 2026-12-07). **0 unexplained survivors; no equivalent mutants.**

1. `tools/opencapi/mutate.sh tools/opencapi/mutation-results.tsv` (8 workers, every test under `prlimit --as=8 GiB` and `timeout`): the 15 numeric limits hooked with `lim("<name>", ..)` / `limu(..)`
   in `crates/opencapi/src` (`b_repeat_min`, `b_repeat_max`, `t_a`, `t_b`, `deskew_period`, `n_blocks`, `n_replay`, `buf_depth`, `nack_window`, `replay_window`, `ack_window`, `fp_timeout`,
   `loc_size`, `credit_max`, `rate_gap`) each shifted by +1 and -1 (30 mutants), and every one of the 48 rules of `docs/ref/opencapi/rules.md` switched off (`off:<id>`: 34 DL rules, 14 TL rules):
   **78 mutants. The first run killed 76, one survived and one was not reached**, both closed:
   * `loc_size:+1` survived: the slot-count limit of a packet location (`op.slots > loc.size`). Every existing test put a packet that is 2 or more slots too big into a location, and no operation has
     exactly `size + 1` slots in the locations the tests used. Closed by the new test `slots_one_slot_location_limit` (`crates/opencapi/tests/tl_rules.rs`): in the 1-slot locations of the TL 3.1 / 4.0
     template x'05' a 1-slot nop is accepted (at the limit) and a 2-slot `xlate_done` (one slot more than the location) is reported at its own time (`loc_size:+1` killed by it, `-1` by `slots_at_limit`).
   * `off:OC-TL-8` was not reached: the CreditMax report was the only emission that bypassed `TlChecker::rep` (it pushes to the violation list from inside the credit-return loop), so switching the rule
     off had no effect and the rule could not be mutated. This is a checker defect of the hook, not of the rule: the push now honours `off(TlRule::CreditMax.id())`; the mutant is killed by
     `credit_max_negative`.
   Final: **78 of 78 killed**, `tools/opencapi/mutate.sh` prints `unexplained: 0`.
2. `MUT_EMIT_EXTRA=rep tools/mutate/mutate.py --pkg opencapi --files crates/opencapi/src/chk.rs crates/opencapi/src/tlchk.rs --workers 8 --cap-as 8589934592 --no-baseline --stage1 "chk.rs=rules_flit,rules_train,catalogue,faults;tlchk.rs=tl_rules,tl_faults,catalogue"`
   (`tools/opencapi/mutation-source-results.tsv`): the source mutants of every rule emission site of the two checkers (`self.rep(Rule::X, ..)`: disable, cond / invert of the nearest guard, a literal of the statement or
   its guards moved by +-1, comparison operators moved to their boundary twin, `&&` <-> `||`). `MUT_EMIT_EXTRA` adds the emission function name `rep` to the driver's list (new, default unchanged; the opencapi
   checkers call `rep` and the generic list did not know it). **282 mutants built and run: 281 killed, 1 CFAIL, 0 survived, 0 timeouts.** The CFAIL is `tlchk.rs:239 lit 1->0` (the `1u128` of the mask `(1u128 << 48) - 1` of the 48-bit credit return field becomes `0u128`, and `(0u128 << 48) - 1` is rejected by the compiler as an overflow), not counted.

Scope: the two checkers are where the 48 rules live, so they are the mutation target of driver 2; the numeric limits of every file are covered by driver 1. The models (`ep.rs`, `tlmodel.rs`, `link.rs`) are the
stimulus side: a defect there changes behaviour that the 35 + 14 fault knobs, the exchange tests and the end-to-end runs observe (a model that stops replaying, acknowledging or answering fails
`tests/sweep.rs`, `tests/tl_exchange.rs` and the SV runs of `tools/opencapi/run_all.sh`), and mutating them was not done. Training (`train.rs`) and the codecs (`flit.rs`, `crc.rs`, `tlpkt.rs`) are checked by their
unit tests and by the independent SV reference, which implements all of them separately.

## End-to-end reference runs (not mutation, listed with it)

`tools/opencapi/run_all.sh` builds the Rust host (`crates/opencapi-carc`) and the independent SV device (`rtl/opencapi_ref`) at TL 3.0 / 3.1 / 4.0 under Carcilator and runs 63 runs: 12 PASS runs (clean and with wire errors,
NACK and replay across the boundary) and 51 fault runs, each judged by the EXACT rule set (`tools/opencapi/faults.tsv`: 17 SV fault knobs x 3 revisions). `tools/opencapi/sweep.sh`: 20 seeds x 3 revisions.
