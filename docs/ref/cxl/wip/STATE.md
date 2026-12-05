<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# cxl5 lane state (switch windows + ACS)

Env: `bash /mnt/bulk/carc-scratch-models/cxl5/cx.sh <cmd>` sets CARGO_TARGET_DIR / TMPDIR / OUT_ROOT / CXL_TARGET_ROOT for the lane (never /tmp).

Done (committed): model + checker + unit tests of rules CXL-SW7..SW12 (Type 1 prefetchable 64-bit / I/O windows, Bus Master Enable, Upstream routing) and CXL-AC1..AC9
(ACS: Source Validation, Translation Blocking, Request / Completion Redirect, Upstream Forwarding, Egress Control, Direct Translated P2P, registers, violation handling);
`swref.rs` = independent prescription, `swcfg.rs` = model + `SwCfgChecker`, `swacs.rs` = ACS model; `tests/swwin.rs`, `tests/swacs.rs`, negatives in `tests/common/swneg.rs`;
PCIe revision history (`PHIST`, `tools/cxl/hist.py`).

Left (in order): (1) cxl-carc `swtop.rs`: devices originate requests, windows/IO/ACS programmed by config writes, seed, counters; (2) SV reference `rtl/cxl_ref/cxl_swref.sv` +
gen_shell ports + tb_sw; (3) run_all.sh runs (PASS + fault + 20 seeds); (4) mutation hooks + mutate.sh SUITES + run + docs/ref/cxl/mutation.md; (5) docs: README gaps 4/10,
compliance.py, rules/history regenerate; (6) test.sh + clippy gates, final report.
