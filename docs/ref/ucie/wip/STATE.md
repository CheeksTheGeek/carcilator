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
1. **Item 2** (Advanced Package clock / track / Valid repair, sideband repair, register 9.5.3.39): NOT started; see the decision in `spec-review.md`.
2. `run_all.sh` full run in a fresh OUT_ROOT + `SWEEP=1` (same OUT_ROOT, `SKIP_BUILD=1`), `tools/ucie/test.sh`, cargo test, clippy: not yet run on the final SHA.
3. The four timeout reruns (advrep run8, advrev run29, mgmt run243, mgmt run247) with `RUN_TIMEOUT=3600`: pin them by plusargs from the run list, not by index.
4. Source mutation (copy `/mnt/bulk/carc-scratch-models/ucie6/mut_all.sh`, retarget REPO / target / TMPDIR / output to ucie7, <= 8 workers, add `rlt` / `noretry` to the stage map) and
   `tools/ucie/mutate.sh`; `mutation-report.md` and README section 5 counts.
