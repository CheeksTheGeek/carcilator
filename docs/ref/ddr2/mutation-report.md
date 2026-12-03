<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# DDR2 mutation report

`tools/ddr2/mutate.sh` offsets one limit of the checker by +1 / -1 nCK (or ps) under `DDR2_MUTATE` (feature `mutation`, `crates/ddr2/src/mutation.rs`; each mutant runs under `prlimit --as=8589934592 -- timeout 600`) and runs the CHK suite (stage 1), then every test binary (stage 2). Results: `tools/ddr2/mutation-results.tsv` (152 mutants).

| Status | Count | Meaning |
|---|---|---|
| killed | 127 | the CHK suite (`chk_every_core_rule`) fails |
| killed-stage2 | 11 | killed by an edge / feat test: init clock / PALL waits, tDQSS early side, tCK(abs) maximum, tAOND / tAOFD ODT timing, tWPST maximum (all ps-exact) |
| na | 14 | the mutated limit is never applied: the specification gives no maximum ("-") for tDIPW, tDQSH, tDQSL, tDSH, tDSS, tIPW, tWPRE, so the checker has no max limit to mutate (+1 and -1) |
| survived | 0 | no unexplained survivor |

History: the first run reported two survivors (tWPST max, +1 / -1). Cause: the mutation offset of a fractional-tCK limit was truncated to 0 micro-tCK (a defect of the mutation hook, not of the checker); the offset is now rounded away from zero, and `edge::write_postamble_maximum_is_ps_exact` kills both.
