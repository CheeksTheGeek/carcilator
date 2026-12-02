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

Not covered by the hook, and why: the revision comparisons inside the GPL crates (`pcievhost::specrev`, `pcie-pipe`: the 64 / 12 ms Detect.Quiet, the Rate table of PIPE-RATE-02, the x12 width list) are
constants of those crates, not data of this one; `pcievhost_limits_agree` pins them to `Limits`, and the unit tests `negative_det_04`, `rate_02_follows_the_revision`, `neg_phy_wid_01_x12_and_x32_by_spec_rev`
pass at every revision on both sides of each step.
