<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# DDR1 mutation report

`tools/ddr1/mutate.sh` offsets one limit of the checker by +1 / -1 nCK (or ps) under `DDR1_MUTATE` (feature `mutation`; each mutant runs under `prlimit --as=8589934592 -- timeout 600`) and runs the CHK suite (stage 1), then every test binary (stage 2). Results: `tools/ddr1/mutation-results.tsv` (112 mutants).

| Status | Count | Meaning |
|---|---|---|
| killed | 91 | the CHK suite (`chk_every_core_rule`) fails |
| killed-stage2 | 8 | killed by an edge test: init clock wait, tDQSS early side at DDR400, tCK(abs) limits, tWPST maximum (ps-exact) |
| na | 10 | the mutated limit is never applied: the specification gives no maximum ("-") for tDQSH, tDQSL, tDSH, tDSS, tWPRE |
| survived | 3 | all explained, below |

Explained survivors:
* `tXP` rule -1 and param -1: the limit is one clock, the earlier edge is the command itself, so a smaller limit (0) cannot be violated; the rule has a positive test only (`POSITIVE_ONLY`, README "Shadowed rules").
* `tWPRE` min +1: the 0.25 tCK preamble is implied by tWPRES (DQS low from the command edge) together with tDQSS (first edge at least 0.72 tCK later), so it fires only together with tWPRES and no legal waveform sits within 1 ps of it (README "Shadowed rules").

History: an earlier run reported more survivors for fractional-tCK limits because the mutation offset was truncated to 0 micro-tCK (a defect of the mutation hook); the offset is now rounded away from zero.
