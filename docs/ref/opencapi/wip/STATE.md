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

## NOT done / next lane
1. Mutation: tools/opencapi/mutate.sh + report (hooks `lim("...")` / `off(id)` exist in chk.rs / tlchk.rs: b_repeat_min/max, t_a, t_b, deskew_period, n_blocks, n_replay, buf_depth, nack_window, replay_window, ack_window, fp_timeout, loc_size, credit_max, rate_gap); no run yet. Template: tools/hmc/mutate.sh on branch worktree-agent-a8a9ab666587a400c.
2. crates/opencapi-carc (foreign module with two endpoints + both checkers), rtl/opencapi_ref/ (SV reference of the DL link + TL exchange), tools/opencapi/{build,run_all,sweep}.sh, 20-seed Carcilator sweeps. Compliance map: no official OpenCAPI compliance spec on disk (say so).
3. Not modelled: lane multiplexing tables 2-9 .. 2-20, lane reversal, 64/66 encoding + PRBS23 scrambler, per-lane parity headers, degraded modes, speed discovery, alternative training step; PM / recalibration procedures beyond the message code sequences;
   invalid-run-length link down; retrain from TS2 / TS3.
4. TL: field codecs of TL 4.0 cache commands, atomics, translation, interrupts, write_mem.be; Table 7-1 errors; Table 8 profiles; operation ordering; config T=1 failure and Resp_code values; data-carrying templates x04..x0B beyond locations; credit initial values from the host platform.
5. PHY signalling (25G / 32G), mechanical, DSC-CFG v2.01, Overview: untouched.
