# OpenCAPI family state (lane ocapi, 2026-12-07)

Specs (licensed, never committed): /root/hw-specs/memory-legacy/OpenCAPI-*.pdf; text extracts in /mnt/ssd/carc-models-specs/opencapi (all present). Figures (CRC register, template tables,
credit return layouts) are only in the PDFs: `pdftoppm -f <page> -l <page> -r 85 -png <pdf> <prefix>` and look at the PNG.
Crate: crates/opencapi (workspace member, only dependency `periph`). Scratch: /mnt/bulk/carc-scratch-models/ocapi, targets /mnt/bulk/carc-target/ocapi*.
Commands (all from the worktree root): `tools/opencapi/cargo.sh test --release -p opencapi`, `tools/opencapi/cargo.sh clippy --release -p opencapi --all-targets -- -D warnings`,
catalogue docs: `OPENCAPI_WRITE_CATALOGUE=1 tools/opencapi/cargo.sh test --release -p opencapi --test catalogue`. Op table: `tools/opencapi/gen_tl_ops.py gen > crates/opencapi/src/tl_ops.rs` (reads the extracts).
Template families for reference: crates/cxl, crates/hmc (branch worktree-agent-a8a9ab666587a400c; `git archive` it into scratch to read).

## Done (lane ocapi)
- Item 1, DL 2.0 (commit ebb7789e): crc.rs (Figure 4-1), flit.rs, train.rs, ep.rs (host DL / device DLX share `Ep`, `Cfg::host`), chk.rs, rules.rs (34 rules OC-DL-1..34), rules_since.rs, link.rs (two endpoints + wire + checker), 35 fault knobs
  (`ep::Fault`), mutation.rs hooks. Tests: tests/rules_flit.rs (61), rules_train.rs (42), faults.rs (every rule has a knob caught by exactly that rule, clean variants), clean.rs, sweep.rs (3 categories x 20 seeds, random traffic and wire errors).
- Item 2, TL 3.0 / 3.1 / 4.0: tlspec.rs + tl_ops.rs (108 operations, generated), tlpkt.rs (codecs for rd_mem, write_mem, pr_rd/wr_mem, config_read/write, mem_rd/wr_response / fail, mem_cntl_done, both credit returns), templates x00..x0B,
  tlchk.rs + tlrules.rs (14 rules OC-TL-1..14 with `since()` / `changed()` derived from the tables), tlmodel.rs (Host, Afu, `TlLink` over the DL, 14 `TlFault` knobs). Tests: tl_rules.rs (43), tl_faults.rs (3), tl_exchange.rs (2: 3 revisions x 20 seeds, data verified).
- Docs: docs/ref/opencapi/{README,rules,history}.md (rules.md / history.md generated, gated by tests/catalogue.rs).
- Counts on the final tree: `cargo test --release -p opencapi` 173 tests pass (14 unit + 159 integration), clippy `-D warnings` clean, `--features mutation` builds.

## Decisions (defined here, see history.md)
- Time model: one beat slot = one 64/66 block per lane of a x8 link = 66 UI = 2560 ps at 25.78125 Gbps (exact); a 16-byte short idle = 640 ps. Pattern A / B / sync are one event per slot, B carries its FF00 repeat count.
- Reserved fields: models drive zeros, checkers ignore them. Acknowledge sequence number per category at face value (3.0 / 4.0 last received, 3.1 next required). Only NACK=0 replay flits count towards the nine that end replay pending.
- A replay sequence without NACK freezes its acknowledge pointer; ACK counts arriving meanwhile are applied after the resent flits. A replay flit's acknowledge sequence number clears the owed ACK counts.
- An all-zero flit is both a null control flit and a data flit of zeros; while data are owed the DL checker counts it as data (framing cannot be judged for it).
- The model retrains on a TS1 block from the remote while running (not on stale TS2 / TS3 / deskew blocks); retraining from a training state is not produced.
- TL: a credit return is usable from the end of its control flit; the rate gap is measured from the last non-null control flit; only reserved slots are checked for zero.

## Done (lane ocapi2, 2026-12-07)
- Item 1, independent SV reference + Carcilator E2E (commit 1436c674 and the final commit): rtl/opencapi_ref/{oc_dlx,oc_afu,tb_oc}.sv, crates/opencapi-carc (foreign module, Cargo.toml generated from Cargo.toml.in, gitignored), tools/opencapi/{build,run_all,sweep}.sh,
  gen_shell.py, faults.tsv. `tools/opencapi/run_all.sh` (builds r0 / r1 / r2 = TL 3.0 / 3.1 / 4.0 under /mnt/bulk/carc-scratch-models/ocapi2/out, ~5 min): 63 runs, 12 PASS (clean seed 1, wire errors by chosen indexes, random errors, 11 consecutive bad flits that need a
  forward-progress retrain) and 51 fault runs (17 SV knobs x 3 revisions) each caught by EXACTLY its own rule; `tools/opencapi/sweep.sh` 60 / 60 (20 seeds x 3 revisions, 1..5 random wire errors per direction, 1421 NACK flits). Run on this tree: `SKIP_BUILD=1` needs the SAME OUT_ROOT.
  SV knobs: DL 1 Crc, 2 RunLen, 3 ReplayMin, 4 ReplayLast, 5 ReplayStartSeq, 6 AckSeq, 7 AckOver, 8 PatB, 9 TsFormat, 10 Deskew, 11 GoodLane; TL 12 Opcode, 13 Template, 14 Reserved, 15 TagMatch, 16 CreditPool, 17 Dlength.
  Knobs 4 / 5 (replay sequence fields) are run with a wire error at device flit 1300 (the buffer is empty then: otherwise the wrong start sequence number also breaks OC-DL-14, a real consequence, not a knob defect).
  Not covered by SV knobs (Rust knob + unit tests only): OC-DL-3..6, 10, 12, 14..20, 22, 23, 26..29, 31..34, OC-TL-2, 5..8, 10, 12, 14.
  Model change for the E2E: `Ep::got` (frames delivered by `poll` with the start time of their control flit) so a checker outside the link sees the first reception of every device frame.
  Findings: (a) a corrupted flit inside a replay sequence while the receiver is in replay pending is not re-NACKed by the Rust `Ep` (it only resets the run count): the link recovers by the forward progress retrain (50 us); the SV device does the same (FP_SLOTS = 16000 slots = 41 us). Runs with such
  luck need RUN_US >= 150 (run_all / sweep use +OC_RUN_US=150). (b) Retrain keeps the replay buffer and sequence numbers; the initial replay sequence after a retrain starts at the acknowledge pointer with its previous command run length (SV does this).
- Item 2, mutation: tools/opencapi/mutate.sh (78 mutants: 15 limits x 2 + 48 rules off, 78 killed after one new test `slots_one_slot_location_limit` and the CreditMax `off` fix), `MUT_EMIT_EXTRA=rep tools/mutate/mutate.py` over chk.rs + tlchk.rs (282 source mutants: 281 killed, 1 CFAIL, 0 survived). docs/ref/opencapi/mutation-report.md; 0 unexplained.
- Counts: `cargo test --release -p opencapi` 174 passed (14 unit + 160 integration), clippy `-D warnings` clean for opencapi and (via --manifest-path) opencapi-carc.

## NOT done / next lane
1. Mutation of the models (ep.rs, tlmodel.rs, link.rs, train.rs, flit.rs, tlpkt.rs) is not done (the checkers and every hooked limit are).
2. SV reference gaps: short idle flits (DL 3.1 4.7.1), power management / recalibration messages, data stalled run lengths (the SV never stalls but handles a host that does), TL templates x'04'..x'0B', TL commands beyond the six memory / config ones, TL 3.1 `mad`, split write responses.
   More SV knobs would cover more rules (see the list above); a lane-level `OC_HIT_*` plan for NACK-related rules (OC-DL-15..17) needs an SV delay knob.
3. Not modelled: lane multiplexing tables 2-9 .. 2-20, lane reversal, 64/66 encoding + PRBS23 scrambler, per-lane parity headers, degraded modes, speed discovery, alternative training step; PM / recalibration procedures beyond the message code sequences;
   invalid-run-length link down; retrain from TS2 / TS3.
4. TL: field codecs of TL 4.0 cache commands, atomics, translation, interrupts, write_mem.be; Table 7-1 errors; Table 8 profiles; operation ordering; config T=1 failure and Resp_code values; data-carrying templates x04..x0B beyond locations; credit initial values from the host platform.
5. PHY signalling (25G / 32G), mechanical, DSC-CFG v2.01, Overview: untouched.
