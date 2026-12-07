<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# UCIe round 7: state (RESUME note, lane ucie7)

Branch `worktree-agent-a3d9004d293fa0eff` (round 6 `worktree-agent-adf5f5b5b11a2e2e2` merged, then `main`). Scratch: `/mnt/bulk/carc-scratch-models/ucie7` (`b.sh` runs a repo script with the lane's
environment, `runq.sh` runs one quick E2E run, `lint.sh` is a fast SV lint), targets `/mnt/bulk/carc-target/ucie7*`.

## Done and committed
* **Item 4 (the E2E "hang")**: root cause = the task's vector `+UCIE_ADV_SV=1F800B0 ...` has 7 hex digits: that is bits 19 .. 24, not the flit formats 23 .. 27 (`1F8000B0`), so with the
  Link Control enables the two dies had **no common flit format**; a sole common format of bit 25 passes (`+UCIE_ADV_SV=1F8000B0 +UCIE_ADV_RUST=1F8000B0 +UCIE_LC_SV=0000a000 +UCIE_LC_RUST=0000c000`).
  `+UCIE_LC_SV=8000` alone has the same no-format cause (the module's default is Format 3 only). The real model bug: both dies went on to ACTIVE with format 0 (the Rust die sent flits the
  module could not parse). Fixed: Invalid Parameter Exchange (9.5.3.2 bit 5) + 8 ms timeout -> LinkError + Adapter Timeout encoding 0001b (UC-AD19) in Rust, SV, checker; `run_all.sh` words fixed.
* **Item 3 (flit formats without Retry)**: Tables 3-2 / 3-4 headers, implicit sequence number, no Ack / Nak / replay / Sequence Number Handshake Phase, CRC error = UIE (UC-AD17, UC-AD18):
  Rust Adapter, SV module (`nrt`), checker, `+UCIE_LD=7` (a bad flit after the batch), faults 207 .. 209.
* **Item 1 (Runtime Link Testing parity, 3.9)**: `crates/ucie/src/rlt.rs`, {ParityFeature.Req / Ack / Nak} in Retrain and L1, hold of the exit request, inserts / checks, Parity Log, Correctable
  Error Status bit 4, Nak bit 9, 8 ms handshake timeout (Adapter Timeout 0001b), UC-RL1 .. UC-RL3: Rust Adapter, SV module, checker, `+UCIE_RLT_RUST / _SV / UCIE_RLT / UCIE_RLT_BAD / UCIE_RLTMUTE`,
  faults 210 .. 213.
* 123 rules (120 + AD17 .. AD19, RL1 .. RL3 = 126; see `rules.md`).

## Lane ucie7b (done, committed on top of the round 7 tip)
* **Item 2, decision layer only**: `crates/ucie/src/ckrepair.rs` + rules UC-CR1 .. CR7 (clock pattern drive, 16-consecutive-iteration detection, plan / TRAINERROR exits, 4.3.5 remap, check repair, VALTRAIN drive, Valid decision) with
  `tests/ckrepair.rs` (negative / at-limit / ps-exact) and `negatives.rs` arms; 133 rules. NOT wired into phy.rs / mb.rs / chk.rs, no fault runs, no SV reference, no Carcilator run: the OPEN row of spec-review.md stays OPEN.
* **Gate on the round 7 tip (7c1c64b3 content, scripts of ucie7b, fresh OUT_ROOT, RUN_TIMEOUT=3600)**: 331 runs, 327 match, 4 mismatches, all dealt with:
  run90 +FAULT=111 got RG3+RL3: a real checker bug of round 7 (a host write of 1 to a w1c Runtime Link Testing bit, 0x30 bit 9, made the checker report UC-RL3); fixed in chk.rs (`w1_ce` / `w1_ctl`), run90 and faults 210..213 re-verified on the new build.
  runs 318 / 319 (one-direction RLT) demanded both `rlt_req_*>=1`: only the requesting die sends the Req, gate lines fixed (requester >=1, other <=0); run323 (Format 2, RLT=900) got 1 insert per direction, the counter needs 2: RLT raised to 1400 (2 inserts each, checked). All three re-run: match.
  Counts of the final tree: `cargo test --release -p ucie` 256 tests ok, clippy -D warnings clean, tools/ucie/test.sh rc=0.

## Left (exactly)
1. **Item 2 wiring and reference** (big): data-dependent REPAIRCLK / REPAIRVAL program in phy.rs + gen_seq.py (6 pattern rounds, branches to apply repair / check repair), per-pin patterns and per-pin detection in mb.rs / pins.rs (`rdck`, `rdvld` exist), channel defects on clock / track / Valid pins in link.rs, chk.rs judging UC-CR1..CR7 from the pins (UC-TR1 / TR2 / PN3 / PN4 judge three pins as one today), register 9.5.3.39, sideband repair (4.5.3.2), and an Advanced Package x64 SV module (gen_shell.py / tb_ucie.sv with RDCK, RDVLD, redundant sideband pins) for an independent reference; then fault runs 214+ (one per CR rule) and Carcilator E2E.
2. **Final gates on ONE final SHA** (the ucie7b gate ran on the round 7 tip, not on the final tree): `b.sh`-style env (scratch /mnt/bulk/carc-scratch-models/ucie7b/b.sh <gate|main> <script>; gate = `git archive` copy of the tree), full `tools/ucie/run_all.sh` with RUN_TIMEOUT=3600 (~3 h, 331 runs + CR runs), then `SWEEP=1 SKIP_BUILD=1` with the SAME OUT_ROOT (NOT run in ucie7b), then tools/ucie/test.sh. Update README section 5 counts.
3. **Mutation**: unchanged from before (see ucie7 note: `/mnt/bulk/carc-scratch-models/ucie7/mut_all.sh`, ~20 h in total, per file; survivor `rlt.rs:57 lit 1->0`; also new ckrepair.rs mutants, none run yet).
4. Known limits listed in spec-review.md (round 7 section); SV mute-responder not E2E-tested.
Target dirs of ucie7b are deleted; rebuild with the b.sh above.
