<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# Mutation of the PCIe spec-revision data

`tools/pcie-rev/mutate.py` (runtime hook of `pcie-rev --features mutation`, `PCIE_REV_MUT=<kind>:<key>:<delta>`) moves one datum after it is read:
the introducing revision (`intro`) or applied-from revision (`eff`) of every rule that `spec_rev` switches (kind base / model), every numeric limit
of `Limits`, the revision that defines each data rate and each message code. Each mutant runs the test binaries of the family that consumes the
datum under `prlimit --as=8589934592 -- timeout 300` (a cap or timeout counts as killed); the document snapshot test is never one of them. Killing
tests are the sweeps of the checkers (every negative at all six revisions against the hand-written `pcie_rev::oracle`) and the oracle / limit tests
of `crates/pcie-rev/tests/gate.rs`.

First run: 511 mutants, 450 killed, 61 survived. Causes and what changed:

* 28 `CHK-TL:*` intro mutants: the hook split the rule id at its own colon, so the mutation never applied (a harness bug). Parser fixed; the 28 rerun: 28 killed.
* 8 numeric limits that no checker consumes (`cto_*`, `max_tag_bits`, `polling_active_ms`, `skp_*`): new test `limits_follow_the_cited_texts` pins every `Limits`
  value of every revision to the cited text; rerun: killed. New test `message_codes_follow_the_cited_tables` does the same for the message codes (it killed the codes the checkers never reach).
* 11 `msg:<code>:-1` mutants of codes that are in the table of 1.0: the shift is clamped to 1.0, so the mutation changes nothing (equivalent). The driver no longer generates them.

Final of the first lane: 500 mutants, 500 killed, 0 survived, 0 unexplained.

Final (per-rule anchors, PIPE-POL-01 and CHK-TL:CplTimeout added, six intro corrections): 506 mutants (`mutate.py --workers 14`), 506 killed, 0 survived, 0 unexplained (`docs/ref/pcie-rev/mutation-results.tsv`). The hook still moves only `intro` / `eff` and the limits, rate and message tables; the anchors, the shared-sentence declarations and the quotes are data of the evidence, gated by `gen.py` (one rule, one sentence) and by `every_rule_with_base_text_has_its_own_anchor`.

Final of the exact-anchor lane (no `late_ok`: the 1.0 PDF read for the I/O and Completion headers and MSI; five Completion-header rules move to 2.0, CS-MSI-01 to 1.0; FC-06 is a 4.0 text applied in Flit Mode from 6.0, `eff` after `intro`; the pcieVhost Completion Timeout observer added): 510 mutants (`mutate.py --workers 8`), 510 killed, 0 survived, 0 unexplained (`docs/ref/pcie-rev/mutation-results.tsv`). The first pass of 510 ran on a box at load 80 and 12 `lane` mutants were counted killed by the 300 s timeout only; they were rerun one rule at a time with `MUT_TIMEOUT=1500` and all 12 (22 mutants of those rules) are killed by a failing test (`lane (fail)`), so the table holds no timeout or cap kill. The driver skips the `intro` mutants of a rule that is applied later than its text (FC-06: `intro` only dates the text, no checker reads it) and mutates its `eff` instead (`eff:FC-06:-1`, killed by the Flit negatives). The new GPL-side table `pcievhost::specrev::SpecRev::cto_bounds_us` is pinned to `Limits::cto_bounds_us` for all sixteen values at all six revisions by `pcievhost_limits_agree`, so `lim:cto_min_us` is killed there (`lim:cto_max_ms` by the `tl` suite first).

Not covered by the hook, and why: the revision comparisons inside the GPL crates (`pcievhost::specrev`, `pcie-pipe`: the 64 / 12 ms Detect.Quiet, the Rate table of PIPE-RATE-02, the x12 width list) are
constants of those crates, not data of this one; `pcievhost_limits_agree` pins them to `Limits`, and the unit tests `negative_det_04`, `rate_02_follows_the_revision`, `neg_phy_wid_01_x12_and_x32_by_spec_rev`
pass at every revision on both sides of each step.
