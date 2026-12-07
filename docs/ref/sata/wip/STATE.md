# SATA lane state

WIP (RESUME list). Done: the checker (75 rules), models, SV device reference, E2E, mutation, LiteSATA own tests.
RESUME:
1. Power states: Session/Tap do not drive wake from Partial/Slumber or DEVSLP; add hooks, golden sessions, the O13 / P2-P7 faults.
2. SV reference has no NCQ / PIO-out / ATAPI / PM, and there is no SV host.
3. Four-state (X/Z) pin rules are absent.
4. LiteSATA RTL at the pins: needs a Dword-level PHY shim (its PHY side may be a 32-bit data + charisk stream); search for other open SATA cores.
Scratch: /mnt/bulk/carc-scratch-models/sata/{out,out2,out3,oss,tmp}; build: CARGO_TARGET_DIR=/mnt/bulk/carc-target/sata.
5. Fault HoldNotAnswered yields SATA-L3 as well as L4 at sweep seed 5 (the device that never answers HOLD keeps streaming data); pinned to seed 1 in run_all.sh. Investigate whether L3 there is a checker over-report or a true second violation.
