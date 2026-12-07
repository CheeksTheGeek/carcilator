<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# GDDR5 mutation report (`tools/gddr5/mutate.sh`)

Every numeric limit of the checker (`tools/gddr5/mutation-targets.txt`: 65 rules x two kinds) is offset by +1 and -1: `rule:<Ident>` moves the limit by one clock, `ps:<Ident>` by one
picosecond (`crates/gddr5/src/mutation.rs`, cargo feature `mutation`, off by default). A mutant is killed when the tests (`tests/chk.rs` with its picosecond-exact
variant `exact_one_picosecond_negatives`, `tests/scenario.rs`, `tests/clamshell.rs`) fail; `survived` means the offset was applied (marker file written) and no test failed; `na` means it was never applied.

Result of the last full run: **260 mutants, 254 killed, 6 survivors, 0 unexplained, 0 never applied.**

| Survivor | Why it is equivalent |
|---|---|
| `ps:tCKSRE` +1 / -1 | the limit is a whole number of clocks counted by the checker (`lit_ck`: the offset in ps is divided by tCK, one picosecond is 0 clocks); the clock-count mutants `rule:tCKSRE` +-1 are killed |
| `ps:tCKSRX` +1 / -1 | same (clocks of stable CK before CKE_n low) |
| `ps:tCPDED` +1 / -1 | same (command pass disable window counted in clocks); `rule:tCPDED` +-1 are killed by the first-cycle-after / last-cycle-inside negative and positive |

Findings of the mutation work that changed the model or the tests:

* `tPD(max)` had two evaluators (the CK-edge watch and the exit) and neither was hooked: now one `pd_max_check`, hooked; `tRAS(max)` and `tCPDED` hooked.
* The auto precharge settle compared in ps against the time of the second address half instead of the command time and decided the at-limit ACTIVE before `tDAL` could be evaluated, so a
  `tDAL` limit that was too large survived and the one-picosecond-early ACTIVE was labelled `tRP`; `settle` now takes the command time and follows the mutated `tDAL` / `tRP`.
* Picosecond-exact negatives (`go` shortens / lengthens the last clock period) were added for every case built on `gp` / `gx`, for `tINIT2`, `tABREF`, `tWCK2MRS`, `tMRSTWCK`.
