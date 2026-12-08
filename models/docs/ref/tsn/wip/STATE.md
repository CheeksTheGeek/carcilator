# TSN family: state and resume notes (lane tsn2, after round 2)

## Done and committed (branch of lane tsn2; see git log)
- Item 9 amendments: history.rs has 802.1Qdj / Qdy entries from their text (Qdj: CUC/CNC, Clause 46, lists CBS/Pre/ST/PSFP among CNC-configurable features; Qdy: MSTP YANG, Table 13-5 Max Hops, no TSN rule). README line 11-12 still says "contain no data-plane rule": fine.
- Item 10 MEF 10.3: NOT in /root/hw-specs (searched the tree and Standards_Specs.zip). 8.6.5.5 cites it (NOTE 2: "reduced functionality algorithm described in 12.2 of MEF 10.3"); needed clause: MEF 10.3 Section 12 (Bandwidth Profile Algorithm, 12.2). F6 remains "defined here / not verified against MEF 10.3". README still carries this wording (not rewritten).
- Item 8: per-rule coverage tables (neg / limit / exact) in tests psfp, preempt, bridge, bmca.
- Item 1 PSFP + bridge port: ingress stage in rtl/tsn_ref/tsn_port.sv (rx_*, rxc_* side bands), BridgePort::transmit, PortChecker::tx_in_class; scenario [psfp] (SCN=4). Manually verified: clean PASS and faults 40..50 each exactly F1,F2,F3,F4,F5,F6,F7,F8,BR1,BR2,F6.
- Item 2 Talker [talker] SCN=5: faults 51..54 = E1..E4 exactly (manual).
- Item 4 preemption [pre] SCN=6 (mPackets, hold/release windows): faults 60..64 = P1..P5 exactly (manual, before final model tweak of P3 lead + lim("P3.lead")). Model bugs fixed: P4 ignored the wait behind a preemptable fragment (TxFrame.express_busy_until added), P3 lead (hold_advance + lat) for frames ready just before a hold.
- Item 3 BMCA + item 6 A17: tsn_gptp.sv BM=1 bench (config bmca: -G BM=1 -G RUN_COLS=2600000 -G WATCH_US=40000): clean PASS; faults 37 A17, 38 B1, 39 B2, 40 B3, 41 B4, 42 B5 each exactly their rule (manual). decide_with / check_*_with added (DUT-observed comparison), GptpChecker::restart_intervals.
- Item 5 reconf [reconf] SCN=7: tsn_gcl.sv rewritten with literal Figures 8-19..8-21 + look-ahead; clean PASS, fault 70 = G10 only (manual).
- Item 7 plumbing: tools/tsn/gen_seeds.py -> sched_seeds.txt (8 scenarios x 20 variants), run_all.sh seedargs (+LINK/+PPM/+OFF for gptp/gptpfar/bmca), sweep.sh, NOSEED removed. tests/sched.rs checks variants load and differ.
- tsn::monitor (decision, choice_cmp, Reassembler) with tests/monitor.rs; tsn-carc uses them.
- Mutation lim/off run (tools/tsn/mutate.sh, 8 workers): 167 targets, 163 killed, 4 survived: A18.frac -1, A18.meanlo +1/-1, A8.meanlo -1 (the old "killed" came from catalogue test noise). NOT yet fixed: the new test a8_and_a18_... (see below) was not appended.

## Lane tsn3 (round 3)
- DONE item 1: test a8_and_a18_the_lower_mean_edge_and_the_ninety_percent_fraction in crates/tsn/tests/gptp.rs (announce_gaps helper). Mutation `ONLY='A8.meanlo|A18' tools/tsn/mutate.sh` = 9 targets, 9 killed, 0 survived (the 4 old survivors are killed).
- DONE item 2 (first pass, seed 0): `tools/tsn/run_all.sh` on the tree at 629fab1e (+ test only): all 11 configs built and ran, 73 runs match, 0 MISMATCH (log /mnt/bulk/carc-scratch-models/tsn3/runall.log, OUT_ROOT .../tsn3/run1). Verified: cargo test --release -p tsn = 77 passed, 0 failed; clippy -p tsn clean. NOT run this lane: tsn-carc test/clippy, tools/tsn/test.sh, sweep.
- Builds take ~10 min per config on the loaded machine (about 2 h for all 11).

## Remaining (exact)
1. Seed sweep: `SKIP_BUILD=1 OUT_ROOT=/mnt/bulk/carc-scratch-models/tsn3/run1 TSN_TARGET_PREFIX=tsn3 TMPDIR=/mnt/bulk/carc-scratch-models/tsn3/tmp tools/tsn/sweep.sh 20` (run1 builds may be gone if cleaned: rebuild with run_all.sh, same OUT_ROOT). Tune tools/tsn/gen_seeds.py if a variant breaks exactly-own-rule.
2. Gates: tools/tsn/test.sh, cargo test / clippy -p tsn-carc, tools/oss/tsn.sh.
3. Mutation of the new code: `tools/mutate/mutate.py --pkg tsn --files crates/tsn/src/{bridge,monitor,bmca,preempt,sched}.rs --workers 8 --cap-as 8589934592 --out ...` (monitor.rs needs `--region crates/tsn/src/monitor.rs:1-120` token mutants); plus the lim run above after item 1. Delete /mnt/bulk/carc-target/<lane>-mut* afterwards.
4. Gates: tools/tsn/test.sh, cargo test / clippy for tsn and tsn-carc (clippy for both was clean at commit aa2b15ae), tools/oss/tsn.sh (not re-run), README / compliance.md / mutation-results / sweep log update (README still says PSFP, BMCA, Talker, preemption, reconf, A17 are not end-to-end and the sweep is shift-only: rewrite "Test, end-to-end", "Mutation", "Seeds", "What is not done" sections; regenerate docs with TSN_WRITE_CATALOGUE=1 cargo test -p tsn --test catalogue).
5. Known limitation to document: the Talker per-stream shaper reference uses real CBS clamping while TalkerChecker keeps the credit unbounded (equal on bursts, as in the scenarios); preemption bench disables PortChecker S/G rules for the run; BM bench is a single-port system (no Passive state end-to-end).

Scratch: /mnt/bulk/carc-scratch-models/tsn2 (builds out/, run1/), spec extracts /mnt/ssd/carc-models-specs/ethernet.
