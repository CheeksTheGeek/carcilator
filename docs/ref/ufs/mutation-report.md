<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# UFS mutation report (round 2)

Two kinds of mutation protect the UFS models; round 1 (`tools/ufs/mutate.sh`) shifts the 15 hooked numeric limits by +/- 1 and switches each of the rules
off (140 mutants, all killed). Round 2 mutates the source text itself.

## Method

`tools/ufs/mutate_src.sh` runs `tools/mutate/mutate.py` over the non test text of `crates/ufs/src/{dev,chk,chk_rpmb,hchk,hchk_mcq,hci,mcq,drv,rpmb,
rpmb_adv,sys,scsi,upiu,desc,sha,mem}.rs` (the model, the link checker `LinkChk`, the UFSHCI checker `HciChk`, the controller, the driver and the
helpers; the file `scen.rs` is the session the tests and the Carcilator runs execute, i.e. the stimulus, and is not mutated: a changed stimulus is
judged by the session's own `want()` checks and by the checkers, it has nothing to be killed by). Per file: every comparison operator moved to its
boundary twin (`<` / `<=`, `>` / `>=`, `==` / `!=`), `&&` / `||` swapped, every integer literal moved by +1 and by -1, and the condition of every
`if` / `else if` / match guard negated (an inverted `if`). Every mutant is built and tested in a private copy of the tree with the memory cap
`--cap-as 8589934592`; KILLED = the build succeeded and a test failed (a run that hit the cap or the timeout is reported apart and never counted
as a kill), CFAIL = it does not compile (not counted), SURVIVED = every test passed. `rev.rs` has no numeric tokens: `tools/ufs/mutate_rev.py` drops
each rule name from each arm of `since()` / `changes()`, swaps the revision strings and turns every `changes()` arm into `None`.

A survivor is either killed by a new test (`tests/limits.rs`, `table.rs`, `fields.rs`, `reserved.rs`, `device.rs`, `reset.rs`, `stats.rs`, `hci_fuzz.rs`,
`hci2.rs`, each citing its clause) or has a written equivalence argument in `tools/ufs/mutation-classes.tsv` (columns: file, source line, mutant, class,
argument); `tools/ufs/mutation_triage.py` applies the classes and writes `tools/ufs/mutation-explained-src.tsv`, `tools/ufs/mutation_check.py` fails when a survivor
is left without one. The merged verdict of every mutant is `docs/ref/ufs/mutation/final.tsv`.

## Tests that came out of the survivors

* `tests/table.rs`: specification tables as literals (UPIU codes, task management, query, SCSI opcodes with their mandatory marks, register offsets, IS / HCS
  bits, IDNs, flag / attribute access and defaults, RPMB frame offsets and codes), the "defined here" numbers, golden byte images of every encoder.
* `tests/fields.rs`: IID / EXT_IID nibbles, header bytes copied into answers, Flags bits, CDB length, padding, EHS, the sparse memory, SHA-256 and HMAC at
  the sizes where padding and key handling change.
* `tests/reserved.rs`: the reserved bit matrix (UFS-U5) of every UPIU type.
* `tests/device.rs`: the answer matrices of the device (commands, unit attention, power conditions, task management, query) and the bit flip fuzz of the
  link checker over the transcripts of those commands.
* `tests/reset.rs`: RST_n widths, reset defaults per reset kind, fDeviceInit instant, task management on outstanding tasks.
* `tests/stats.rs`: the exact counters. `tests/hci_fuzz.rs`: descriptor bit flips and register write matrix of the UFSHCI checker.


## Status at the end of round 3 (lane ufs3): NOT closed

Merged verdicts (`docs/ref/ufs/mutation/final.tsv`, built by `tools/ufs/mutation_triage.py`): 6295 mutants, 4687 killed, 210 do not compile, 1398 survived;
265 survivors are explained by the classes of `tools/ufs/mutation-classes.tsv`, **1145 survivors are still unexplained** (grouped by source line in
`docs/ref/ufs/mutation/unexplained.txt`: hci.rs 131, drv.rs 96, chk.rs 81, hchk.rs 57, dev.rs 55, mcq.rs 44, hchk_mcq.rs 32, rpmb_adv.rs 27, chk_rpmb.rs 19, rpmb.rs 14,
sys.rs 10). The last full rerun (r4) was stopped at 283 of 1549 mutants when the coordinator capped the lane at 8 workers (shared machine, load above 160), so
most of the survivors above were last run before the tests listed below existed and are probably fewer now; none of that is claimed.

Classes with an argument (`tools/ufs/mutation-classes.tsv`): mutation hooks, DEEP sentinel, defect-injection lines, overwritten initial values, host waits and
watchdogs of the driver, PRNG shift constants, the dead sense key of a GOOD response (`respond_good`).
Documented rule gaps (not equivalences, not claimed as such): the host side reserved fields of the UTRD (DW0 bits 27 / 22:16 / 7:0, DW1, DW3: JESD223G 6.1.1
reserved when CAP.CS = 0) are not checked by any HCI rule.

Tests added in round 3 that came out of survivors or of the spec check: `layout.rs`, `chkunit.rs`, `concurrent.rs`, `sweep.rs`, `mcq_regs.rs`, three more seeds of the
defect table, driver counters (`stats-session.txt`), host structures above 4 GiB.

Resume: see `docs/ref/ufs/wip/STATE.md`.
