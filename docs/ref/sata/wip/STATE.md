# SATA lane state (updated 2026-12-07 by lane sata3)

## Built and passing (commands run on the final tree)
* `cargo test --release -p sata`: 170 passed, 0 failed; `cargo clippy --release -p sata --all-targets -- -D warnings`: clean.
* `tools/sata/test.sh` (cargo test + clippy of sata and sata-carc): rc 0, "tests passed: 170".
* `FAULT_SWEEP=1 tools/sata/run_all.sh` (OUT_ROOT=/mnt/bulk/carc-scratch-models/sata3/out; about 2.5 h): "runs matching their expectation: 1730, not: 0" = every one of the 69 faults at all 20 seeds on the Rust device (1380) plus every ref fault at all 20 seeds on the SV device, the 20-seed PASS sweeps and the speed pairs. The default (one rotating seed per fault) is 134 runs as before.
* Mutation: sata3 changed no checker code (only link.rs fault injection, tests, run_all.sh), so there was no new checker mutation round; the checker report stands.
* (older, sata2) default run_all: 134 runs, model 20 seeds + plain + 69 faults = 90, ref/SV device 36, speed pairs 8.
* 75 rules, checker, models, pin endpoint + session, 69-defect fault table with exact-rule isolation, SV reference device (non-queued DMA subset), mutation of the checker (129 + 548 mutants, 0 unexplained), versions.md, compliance-map.md, LiteSATA own tests.
* Done in sata2: power at the pins. Endpoint steps the Link while the Phy is in Partial / Slumber and wakes it on a far-end COMWAKE; golden Partial and Slumber cycles woken by host or device (tests/session.rs `golden_power_cycles_are_clean`); system level faults O13, P2, P3, P4, P5. Model bugs fixed: Link never ran in low power (wake could not happen); sustained PMREQ replayed after the wake (elastic buffer / last_rx not flushed); Phy exit latency was counted from entry into Partial / Slumber, not from the wake request (P4 could never fire).

## Failing
Nothing in the gates above.

## Missing against the LANE-RULES bar (in order)
1. DEVSLP at the pins: Session has no DEVSLP sideband (Tap does not forward `chk.devslp`, Endpoint.devslp is never set), so P6 / P7 have only trace tests; needs `Session::set_devslp`, a DevSleep exit (device resets and sends COMINIT, host must handle the unsolicited COMINIT), a golden DEVSLP cycle and P6 / P7 faults.
2. System level faults still missing for E8 ContPrimitive, C3 (device side), C11 SoftResetFlow, C13 PacketSequence (needs an ATAPI device in the session).
3. (closed in sata3, NOT a defect) Host Phy and COMWAKE on a device-initiated wake: SATA 3.2 Figure 259 HP9 (HR_Partial) transition 2 and HP10 (HR_Slumber) transition 2 go straight to HR_AwaitNoCOMWAKE (HP5B) when COMWAKE was detected from the device (footnote a: the Phy remembers whether the wake originated from the host or the Phy); only transition 1 (no COMWAKE detected) goes to HR_COMWAKE (HP4). The model already did exactly that, so the earlier "HP4 transmits COMWAKE on every resume" reading was wrong. Pinned by tests/session.rs `only_the_end_that_requests_the_wake_transmits_comwake`. There is no rule or fault for it: the specification does not forbid or require a host COMWAKE there, so no rule can catch its absence.
4. SV reference has no NCQ / PIO-out / ATAPI / PM, and there is no SV host (bar 5).
5. Four-state (X/Z) pin rules absent (bar 1).
6. Models (phy/link/device/host) not mutated (the mutation report covers checker.rs only). The phy / link changes of this lane are covered by the golden power cycles and fault runs, not by a mutation round.
7. LiteSATA RTL at the pins (needs a Dword-level PHY shim).
8. (closed in sata3) HoldNotAnswered L3 at sweep seed 5: cause was fault injection in link.rs. The `no_holda` defect substituted SYNCP for the missing HOLDAP; SYNCP mid-frame is the LT4:5 escape that ends the frame, so the sender's data after the HOLDP was released was a real second violation (the checker was right). Now the sender ignoring HOLDP keeps sending data and the receiver keeps sending R_IPP. Regression: tests/rules_link.rs `the_unanswered_holdp_defect_never_leaves_the_frame` (fails without the fix); the run_all.sh seed pin is gone; `FAULT_SWEEP=1 tools/sata/run_all.sh` runs every fault at all 20 seeds (see below for the result). Note the Rust Session did not reproduce seed 5 (only the Carcilator run did), so Session-level sweeps are not a substitute for the E2E sweep.

Scratch: /mnt/bulk/carc-scratch-models/sata*/; build CARGO_TARGET_DIR=/mnt/bulk/carc-target/sata*. Commands: tools/sata/test.sh; OUT_ROOT=<dir> tools/sata/run_all.sh (needs CARC_SRC=/mnt/bulk/carc-scratch-models/carc-e97c); regenerate tools/sata/faults.tsv with `SATA_WRITE_FAULTS=1 cargo test --release -p sata --test faults`.
