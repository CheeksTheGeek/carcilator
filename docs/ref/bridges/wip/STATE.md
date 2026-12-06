<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# Coherent-model mutation: state (2026-12-06, after lane `cohfix`)

Closed: all 11045 mutants of the 13 coherent files are KILLED, CFAIL, or SURVIVED with a written proof (`logic-mutation-results-coherent.tsv`, `tools/mutate/logic-explained-coherent.tsv`,
`logic_check.py`: 0 unexplained, 0 stale). The report is the coherent-model section of `docs/ref/bridges/mutation-report.md`. The per-group runs of the first campaign are `{A1,A2,B,C,D,E}-result.tsv` here (their line numbers are those of the old source for the five files
that lane `cohfix` changed); the runs of the second campaign are in `cohfix/` (pass 1, pass 2, re-judgements, timeout re-runs; `cohfix/gates/` has the logs of the end-to-end gates and the seed sweeps).

The four model findings that the first campaign had pinned as "current behaviour" (WriteNoSnpPtl zero fill, the one-manager DVM Sync, the CHI monitor on 128 / 512-bit channels, SnpDVMOp packing and the tracker leak) are fixed and tested; so are two DVM-Sync attribution bugs and the `+AMBA_SEED` of the
end-to-end glue that the 20-seed sweep exposed (report: "Model bugs found and fixed").

Open items (none blocks the mutation closure):
* 7 mutants hang (do not end in 2400 s): documented in the report ("The 14 resource-limit kills"), recorded as `resource limit: hang`.
* Dead-code candidates (write-only fields, redundant statements) are listed in the report; removing them shifts ids and needs another whole-file run of the file.
* Several EQUIV proofs hold only in the release profile (masked shifts, no overflow checks, `debug_assert` off): the 5 of the first campaign and, in `explain_frag_F.py`, `byte_mask`, the `min(7)` of `data_beat`.
* Several EQUIV proofs are domain arguments (`data_bytes` is 16, 32 or 64: `/ 15` = `/ 16`, `min(64)` = `min(65)`).
* The pinned digests (`*.pins`) change with every model change that touches a seeded run: re-pin with `COH_PINS_PRINT=1` (print the new digests, replace them) after checking that the changed runs are the ones the change reaches.
* Cleanup owed: /mnt/bulk/carc-target/cohmut*, /mnt/bulk/carc-scratch-models/cohmut* (first campaign); lane `cohfix` removed its own scratch.
