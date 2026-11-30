<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# GDDR5X mutation report (`tools/gddr5x/mutate.sh`)

Method as docs/ref/gddr5/mutation-report.md: every numeric limit of the checker (`tools/gddr5x/mutation-targets.txt`, 69 targets x two kinds) is offset by +-1 clock (`rule:`) and +-1 ps (`ps:`)
through the `mutation` feature of `crates/gddr5x` (`GDDR5X_MUTATE`, marker file `GDDR5X_MUTATE_MARK`); the tests are `tests/chk.rs` (with `exact_one_picosecond_negatives`), `tests/scenario.rs`,
`tests/clamshell.rs`.

First full run: 272 mutants, 264 killed, 8 survivors. One survivor (`ps:tABREF` -1) was a test gap (the at-limit positive was floored to a whole clock, 272 ps below the limit); the positive is now
exactly at the limit in the picosecond-exact variant and both `tABREF` ps mutants are killed (rerun of the two `tABREF` targets, 4 of 4 killed).

QDR work: the targets were regenerated (`tools/gddr5x/gen_mutation_targets.py`): the new numeric limit `tWCKQ` (rule and ps) and the literal `fifo_mod` (the modulus 6 of the READ FIFO count rules, `lit:`) were added, the
nine new protocol / count rules have no numeric limit and are not targets; the runner now also runs `tests/qdr.rs`. The QDR sweep of the catalogue (`qdr_mode_sweep_of_the_catalogue`) re-runs every DDR case with the device in QDR mode.

Final state: **278 mutants (139 targets x 2), 271 killed, 7 survivors, 0 unexplained, 0 never applied.** `tWCKQ`: 4 of 4 killed; `fifo_mod`: 2 of 2 killed (needs the seven-stage case: 7 LDFF15 against 1 RDTR is balanced modulo 6).

| Survivor | Why it is equivalent |
|---|---|
| `ps:tCKSRE` +1 / -1, `ps:tCKSRX` +1 / -1, `ps:tCPDED` +1 / -1 | clock-count limits (`lit_ck`: one picosecond is 0 clocks); the `rule:` +-1 clock mutants of the same rules are killed |
| `ps:tINIT3` -1 | `tINIT3` is 100 tCK between the CK edge that samples CKE_n low and the first command, both CK edges of the same grid: a gap of 100 tCK minus one picosecond needs a jittered CK edge, which the harness cannot place without also moving the `tINIT2` instant. `ps:tINIT3` +1 and `rule:tINIT3` +-1 are killed |

Not a target by design: the `wck_q_missing` detection window (1 tCK, defined here, not a limit of the standard).
