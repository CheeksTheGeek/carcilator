<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# F-tile / GTS lane (ftile): state

Lane worktree `.claude/worktrees/agent-a06f17d9b3bf3d945`, scratch `/mnt/bulk/carc-scratch-models/ftile`, target `/mnt/bulk/carc-target/ftile`. Both shells are complete; the lane report has the counts.

* F-tile Avalon-ST (UG-683140): `tools/ftile`, `crates/ftile-axis` (89 FT rules), `crates/ftile-carc`, `rtl/ftile_*`, `docs/ref/intel_ftile_*`, `docs/ref/ftile/mutation-report.md`, `docs/design/ftile-shell.md`.
* GTS AXI Streaming (UG-813754): `tools/gts`, `crates/gts-axis` (38 GT rules), `crates/gts-carc`, `rtl/gts_ref`, `docs/ref/intel_gts_*`, `docs/ref/gts/mutation-report.md`, `docs/design/gts-shell.md`.
* Version history of both rule sets: `crates/pcie-rev` (`docs/ref/pcie-versions.md`).

Known gaps are listed in the two design documents (Appendix C forwarding table vs the F-tile text; FT-FR-11 / FT-FL-09 have unit-level isolation only, no reference-application fault).

Re-run: `tools/ftile/test.sh`, `tools/gts/test.sh` (unit level); `tools/<fam>/prebuild.sh <scratch> ...` + `tools/<fam>/run_all.sh <scratch>` (Carcilator E2E); `tools/<fam>/sweep.sh <scratch> 20`;
mutation `tools/mutate/mutate.py --pkg <ftile-axis|gts-axis> --files crates/<pkg>/src/check.rs`.
