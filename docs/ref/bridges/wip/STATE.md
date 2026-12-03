<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# Coherent-model mutation: state at the WIP commit (2026-12-03 12:2x)

Done and committed: `tools/mutate/logic.py` lists the 13 coherent files (`--pass1` fast screens, one cargo run per test binary, COH_FAILFAST); new tests (all green on the
unmutated tree, pins regenerated with `COH_PINS_PRINT=1`): tilelink `tl_{coh,hub,cache,golden,net,xbar}_logic`; amba `ace_{coh,quick,chk,replay}_logic`,
`chi_{coh,quick,chk,replay,pin,link,ext}_logic`; `Checker::tap` / `chi::Checker::cfg` added for the replay tests.

Pass-1 results (this directory; ids = file:line:kind:change, line numbers of the committed sources, do not edit the sources before pass 2):
* tilelink (1401 mutants, all five files): `tl1234.tsv` 1349 killed, 13 CFAIL, 36 survive, all explained in `tools/mutate/explain_gen.py` (EQUIV / DEAD / UNREACHABLE proofs).
* `a12.tsv` ace.rs + chi.rs (2783): 2558 killed, 110 CFAIL, 117 survive (before the later sweeps; re-run with `--pass1 --only a12.tsv` then pass 2).
* `b1.tsv` chi_link + chi_pin + ace_sys (1247): 1105 killed, 49 CFAIL, 93 survive (re-run after chi_link/chi_pin tests were added).
* `b2x.tsv` ace_pin + chi_sys (merged): 2622 killed, 76 CFAIL, 396 survive (chi_sys ext_* lines are now covered by `chi_ext_logic`, not yet re-run).
* `b3.tsv` chi_nodes: 1526 of 2237 mutants run (1260 killed, 57 CFAIL, 209 survive); the run was stopped, the rest (use --new-only b3.tsv) is not run.

Not done: pass 2 (`--only <survivors>` without `--pass1`, FILE_FAST binaries), triage of the ACE/CHI survivors (tests or proofs in explain_gen.py), the
coherent results/explained files under docs/ref/bridges, the report update, and the gates (cargo test --workspace --release, clippy, tools/{amba,tilelink}/test.sh,
run_coh.sh, tilelink run_all.sh, bridges run_all.sh). `/mnt/bulk/carc-scratch-models/cohmut/chain4.sh` (running when this was written) continues b3 -> a3/b1b -> pass 2 into
`/mnt/bulk/carc-scratch-models/cohmut/res/`. Cleanup owed: delete /mnt/bulk/carc-target/cohmut* and /mnt/bulk/carc-scratch-models/cohmut when done; stale `until ! pgrep` shell loops of this session.
