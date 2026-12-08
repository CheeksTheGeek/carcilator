# TSN family: state and resume notes (lane tsn5, after round 5)

## History (one line per lane; details are in history.md "Model rounds", README and the commits)
- tsn1/tsn2: models, checkers, 11 end-to-end configs, generated seed variants (`tools/tsn/gen_seeds.py`), `tsn::monitor`.
- tsn3: all 11 configs built and run seed 0: 73 runs, 73 match.
- tsn4: source mutation of bridge/monitor/bmca/preempt/sched (405 mutants, 12 equivalent, 0 unexplained), tests, README / compliance / rule-coverage.
- tsn5 (this lane): the first 20-seed sweep of the generated variants (coordinator gate: 1288 of 1460) failed; every failing config root-caused and fixed (README "Seeds", history.md round 5):
  model: `PortCfg::start_align` (46.3.1.4 start grid, S1/S2), P4 uncuttable mPacket (`TxFrame::uncut_until`, `Reassembler::cut_align`, 99.4.4) and express priorities only, P3 continuation fragments (`TxFrame::cont_free`);
  generator: `legal()` self-check in `gen_seeds.py` (frame fits an open interval of its class, cooldown >= longest wait) and reconf window choices.
  Tests: `crates/tsn/tests/round5.rs` (12; fail without the fixes). Gates on the final tree: `cargo test --release -p tsn` 116 passed, `cargo test -p tsn` (debug) 116 passed,
  `tools/tsn/test.sh` "tsn: all gates passed" (clippy tsn + tsn-carc, generator check, 118 mutation targets), `tools/tsn/run_all.sh` 73/73, `SKIP_BUILD=1 tools/tsn/sweep.sh 20` 1460/1460 (same OUT_ROOT).

## Remaining (exact)
1. The source mutation of round 4 was NOT re-run on the round-5 changes (`port.rs` start grid, `preempt.rs` P3 loop / P4 bound, `monitor.rs` `uncut_until` / `cont_free`): each new branch has asserting tests in `tests/round5.rs`,
   but a mutation round (`tools/tsn/mutate.sh`, and the source mutation of round 4 over `monitor.rs`, `preempt.rs`, `port.rs`; run `cargo test -p tsn` in DEBUG first, see the lane rules) is the next item.
2. `tools/oss/tsn.sh` (open-source TSN-NI run) was not re-run.
3. Known limitations are in the README; F6 is unverified against MEF 10.3.

Scratch: /mnt/bulk/carc-scratch-models/tsn5 (builds, sweep.log). Target dirs of this lane deleted.
