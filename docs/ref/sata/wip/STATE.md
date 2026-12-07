# SATA lane state (updated 2026-12-06 by lane sata2)

## Built and passing (commands run on the final tree)
* `cargo test --release -p sata`: 167 passed, 0 failed; `cargo clippy --release -p sata --all-targets -- -D warnings`: clean.
* `tools/sata/test.sh` (cargo test + clippy of sata and sata-carc): rc 0, "tests passed: 167".
* `tools/sata/run_all.sh` (OUT_ROOT=/mnt/bulk/carc-scratch-models/sata2/out3): "runs matching their expectation: 134, not: 0" (model 20 seeds + plain + 69 faults = 90, ref/SV device 36, speed pairs 8).
* 75 rules, checker, models, pin endpoint + session, 69-defect fault table with exact-rule isolation, SV reference device (non-queued DMA subset), mutation of the checker (129 + 548 mutants, 0 unexplained), versions.md, compliance-map.md, LiteSATA own tests.
* Done in sata2: power at the pins. Endpoint steps the Link while the Phy is in Partial / Slumber and wakes it on a far-end COMWAKE; golden Partial and Slumber cycles woken by host or device (tests/session.rs `golden_power_cycles_are_clean`); system level faults O13, P2, P3, P4, P5. Model bugs fixed: Link never ran in low power (wake could not happen); sustained PMREQ replayed after the wake (elastic buffer / last_rx not flushed); Phy exit latency was counted from entry into Partial / Slumber, not from the wake request (P4 could never fire).

## Failing
Nothing in the gates above.

## Missing against the LANE-RULES bar (in order)
1. DEVSLP at the pins: Session has no DEVSLP sideband (Tap does not forward `chk.devslp`, Endpoint.devslp is never set), so P6 / P7 have only trace tests; needs `Session::set_devslp`, a DevSleep exit (device resets and sends COMINIT, host must handle the unsolicited COMINIT), a golden DEVSLP cycle and P6 / P7 faults.
2. System level faults still missing for E8 ContPrimitive, C3 (device side), C11 SoftResetFlow, C13 PacketSequence (needs an ATAPI device in the session).
3. Host phy does not transmit COMWAKE when the device initiates the wake (HP4 transmits COMWAKE on every resume); it goes straight to AwaitAlign. Checker P4 only measures the answer when one exists. Check against Figure 259 / HP4 and fix both host and golden test.
4. SV reference has no NCQ / PIO-out / ATAPI / PM, and there is no SV host (bar 5).
5. Four-state (X/Z) pin rules absent (bar 1).
6. Models (phy/link/device/host) not mutated (the mutation report covers checker.rs only). The phy / link changes of this lane are covered by the golden power cycles and fault runs, not by a mutation round.
7. LiteSATA RTL at the pins (needs a Dword-level PHY shim).
8. HoldNotAnswered gives SATA-L3 as well as L4 at sweep seed 5 (pinned to seed 1 in run_all.sh); decide checker over-report vs true second violation.

Scratch: /mnt/bulk/carc-scratch-models/sata*/; build CARGO_TARGET_DIR=/mnt/bulk/carc-target/sata*. Commands: tools/sata/test.sh; OUT_ROOT=<dir> tools/sata/run_all.sh (needs CARC_SRC=/mnt/bulk/carc-scratch-models/carc-e97c); regenerate tools/sata/faults.tsv with `SATA_WRITE_FAULTS=1 cargo test --release -p sata --test faults`.
