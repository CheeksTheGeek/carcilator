# SATA lane state (assessed 2026-12-06 by lane sata2, HEAD 4c25eb66 + main)

## Built and passing (commands run on this tree)
* `cargo test --release -p sata`: 161 passed, 0 failed (11 test binaries); `cargo clippy --release -p sata --all-targets -- -D warnings`: clean.
* `tools/sata/test.sh` (cargo test + clippy of sata and sata-carc): rc 0, "tests passed: 161".
* `tools/sata/run_all.sh` (OUT_ROOT=/mnt/bulk/carc-scratch-models/sata2/out): "runs matching their expectation: 129, not: 0" (model 20 seeds + plain + 64 faults, ref/SV device 20 seeds + plain + 15 faults, 8 speed-pair runs).
* 75 rules (catalogue gate), checker, Phy / Link / Transport / Command models, pin endpoint + session, 64-defect fault table with exact-rule isolation, SV reference device (non-queued DMA subset), mutation (129 limit/rule mutants + 548 checker source mutants, 0 unexplained; models themselves not mutated), versions.md, compliance-map.md, LiteSATA own tests.

## Failing
Nothing in the gates above.

## Missing against the LANE-RULES bar
1. Power states at the pins (bar 3: fault isolation; bar 1): Session / Endpoint do not drive wake from Partial / Slumber or DEVSLP, so rules O13, P2, P3, P4, P5, P6, P7 (and E8, C3, C11, C13) have only a trace-level negative test, no system-level fault run, and there is no golden session through a power cycle.
2. SV reference lacks NCQ, PIO data-out, ATAPI, PM, CONTP transmission; no SV host (bar 5).
3. Four-state (X/Z) pin rules absent (bar 1).
4. Models (phy/link/device/host) not mutated (bar 4 scope is the checker only).
5. LiteSATA RTL at the pins (needs a Dword-level PHY shim).
6. HoldNotAnswered gives SATA-L3 as well as L4 at sweep seed 5 (pinned to seed 1 in run_all.sh); decide checker over-report vs true second violation (bar 3).

Scratch: /mnt/bulk/carc-scratch-models/sata/{out,out2,out3,oss,tmp}; build CARGO_TARGET_DIR=/mnt/bulk/carc-target/sata*.
