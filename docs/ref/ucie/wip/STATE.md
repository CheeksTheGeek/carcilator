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

## Left (exactly)
Cheap checks done on the current tree: `cargo test -p ucie` 241 tests ok (tools/ucie/test.sh rc=0 incl. clippy of ucie and ucie-carc), rules.md regenerated (126 rules).
E2E spot runs passed on the quick config (no-Retry formats 2/4/5/6 +LD=7, no-format, RLT retrain / L1 / one-direction / Nak / mute, faults 207..213); NOT yet run through run_all.sh.
1. **Item 2** (Advanced Package clock/track/Valid + sideband repair): NOT started, see OPEN row in spec-review.md; needs an Advanced Package SV module for a real reference.
2. **Final gates** (one SHA, fresh OUT_ROOT, RUN_TIMEOUT=3600): `/mnt/bulk/carc-scratch-models/ucie7/b.sh tools/ucie/run_all.sh` with OUT_ROOT set, then `SWEEP=1 SKIP_BUILD=1` with the SAME OUT_ROOT,
   then `b.sh tools/ucie/test.sh`. Item 5 reruns are pinned by plusargs: run8 = `advrep|PASS||$NEED_SELF`, run29 = `advrev|PASS||$NEED_SELF`; the old mgmt run243/247 do not exist at those
   indices (mgmt runs are 267..284): the full gate with RUN_TIMEOUT=3600 covers them. Update README section 5 counts (run total now 331 + SWEEP).
3. **Mutation**: `/mnt/bulk/carc-scratch-models/ucie7/mut_all.sh <name> <=8 workers> [files]` (`LISTONLY=1` lists: 8399 mutants incl. rlt.rs). Measured ~6 mutants/min with 8 workers, so the full
   set is ~20 h: run it per file (`chk`, `d2d`, `phy`, ...), `--only <tsv>` to rerun survivors. Sample done: rlt.rs 52 run, 51 KILLED, 1 SURVIVED (`rlt.rs:57 lit 1->0`, `self.acc[x] ^= b & 1 == 1`
   in `Rx::chunk`: needs a test whose data byte parity matters at the receiver, or an equivalence note). Then `tools/ucie/mutate.sh` and mutation-report.md.
4. Known limits listed in spec-review.md (round 7 section); SV mute-responder not E2E-tested (RLTMUTE makes the Rust die mute, the module times out).
Target dirs were deleted; rebuild with b.sh (it sets CARGO_TARGET_DIR=/mnt/bulk/carc-target/ucie7).
