<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# Coherent-model mutation: state (2026-12-05)

Closed: all 10764 mutants of the 13 coherent files are KILLED, CFAIL, or SURVIVED with a written proof (`logic-mutation-results-coherent.tsv`, `tools/mutate/logic-explained-coherent.tsv`,
`logic_check.py`: 0 unexplained, 0 stale). The report is the coherent-model section of `docs/ref/bridges/mutation-report.md`. The per-group runs are `{A1,A2,B,C,D,E}-result.tsv` here; the pass-1 re-runs are in `pass1/`; the
older pass-1 files (`a12`, `b1`, `b2x`, `b3`, `tl1234`) are the inputs.

Open items (none blocks the mutation closure):
* Model findings pinned as "current behaviour" (WriteNoSnpPtl zero fill in `chi_nodes.rs` / `chi_sys.rs`; ACE one-manager DVM Sync gives DVM-5; CHI monitor DataID / byte-enable window for 128-bit channels; SnpDVMOp payload packing). A fix shifts line
  numbers of the file: re-run `logic.py` over that whole file afterwards.
* Dead-code candidates (write-only fields, redundant statements) are listed in the report; removing them also shifts ids.
* 5 EQUIV proofs hold only in the release profile (masked shifts, no overflow checks, `debug_assert` off).
* Cleanup owed: /mnt/bulk/carc-target/cohmut* and /mnt/bulk/carc-scratch-models/cohmut* (including cohmut-{A1,B,C,D,E}/wt worktrees), /mnt/bulk/carc-target/cohmut-e2e.
