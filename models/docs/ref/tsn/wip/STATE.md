# TSN family: state and resume notes (lane tsn4, after round 4)

## History (one line per lane; details are in history.md "Model rounds", README and the commits)
- tsn1/tsn2: models, checkers, 11 end-to-end configs (psfp, talker, pre, bmca, reconf added), generated seed variants (`tools/tsn/gen_seeds.py`), `tsn::monitor`.
- tsn3: A8/A18 test, all 11 configs built and run seed 0: 73 runs, 73 match (log /mnt/bulk/carc-scratch-models/tsn3/runall.log).
- tsn4 (this lane): source mutation of bridge/monitor/bmca/preempt/sched (405 mutants, 362 killed, 31 build failures, 12 equivalent with arguments, 0 unexplained: `docs/ref/tsn/mutation-results/round4-source-mutation.md`);
  new tests `tests/round4.rs` (23), `tests/monitor.rs` (+3), `tests/config.rs` (+1 coverage table); README (end-to-end table of the 11 configs, mutation, seeds, known limitations), compliance.md (A.29, A.44 .. A.46,
  AS Annex A rows with the end-to-end evidence), history.md (model rounds table, generated from `crates/tsn/src/history.rs`), `rule-coverage.md` (per rule neg / limit / exact and the gaps closed).
  Gates on the final tree: `cargo test -p tsn` debug 104 passed, `cargo test --release -p tsn` 104 passed, `cargo clippy --release -p tsn --all-targets -- -D warnings` clean, `tools/tsn/test.sh` "tsn: all gates passed"
  (includes tsn-carc clippy, generator check 118 targets).

## Remaining (exact)
1. 20-seed sweep of the generated variants over all 11 configs (NOT run in any lane since round 2; the recorded sweep-20-seeds.txt is round 1):
   `tools/tsn/run_all.sh` with a fresh `OUT_ROOT=/mnt/bulk/carc-scratch-models/<lane>/run1` (about 2 h of builds; run_all.sh Usage line), then
   `SKIP_BUILD=1 OUT_ROOT=<same> TSN_TARGET_PREFIX=<lane> TMPDIR=/mnt/bulk/carc-scratch-models/<lane>/tmp tools/tsn/sweep.sh 20`. Tune `tools/tsn/gen_seeds.py` if a variant breaks exactly-own-rule.
   Then replace the "Seeds" section of the README with the counts. Nothing in `crates/tsn` changed this lane except `history.rs` (docs table) and tests, so the seed-0 run of tsn3 still stands for the RTL side;
   run_all.sh was NOT re-run in this lane.
2. `tools/oss/tsn.sh` (open-source TSN-NI run) was not re-run.
3. Known limitations are written in the README ("Known limitations"); F6 is still unverified against MEF 10.3 (needs the MEF 10.3 document, Section 12.2, from the owner).
4. Optional: the limit mutation (`tools/tsn/mutate.sh`) was not re-run after this lane's test additions; nothing it covers changed (only tests were added), so its result (165 / 165) stands.

Scratch: /mnt/bulk/carc-scratch-models/tsn4 (m1.tsv, m2.tsv, logs), spec extracts /mnt/ssd/carc-models-specs/ethernet. Target dirs of this lane deleted.
