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

## Lane ucie7c (done, committed on top of ucie7b)
* **Item 1, Advanced Package clock / track / Valid repair wired end to end**: program (`gen_seq.py`: labels CLK_INIT / CLK_APPLY / CLK_CHK / CLK_DONE, VAL_INIT / VAL_APPLY / VAL_DONE; Standard Package jumps to *_DONE),
  `phy.rs` (`AdvRepair`, `CkFlt` faults, plan / apply / check rounds, `trainerror_stop`), `mb.rs` (per-pin rounds, detectors, remap permutation of Tx outputs / Rx inputs), `pindef.rs` + `link.rs` (channel pin defects),
  `ckchk.rs` + `chk.rs` (UC-CR1 .. CR7 from pins and messages, `declare_pin_defects`), register 9.5.3.39 bits 11:0 (`d2d.rs` hw_regs, `chk.rs` hw_bits, SV `sv_rg_read`), SV x64 mode in `ucie_die.sv` (`ADVP`, `R` / `NT`
  parameters, redundant lanes 64 .. 67 carry their Lane IDs, `tx_ui_step` wrapper over `tx_ui_core` for the pins), shell / tb / `crates/ucie-carc` widened (68 data bits, RDCK / RDVLD / CKN-enable pins, `+UCIE_PINDEF_SV / _RUST / _AB / _BA=ckp:lo,trk:hi,vld:lo,short=ckp+ckn`).
  Model bugs found: the SV reference's TRAINERROR state used a stale `ph_age` and lasted 0 ticks when the TRAINERROR entry came from the partner (LT1 / LT4 false reports): fixed in `ucie_die.sv`; Rust `complete()` re-sent the answered
  step while the TRAINERROR handshake ran (LT3 in the new flows): `trainerror_stop`; `check_clock` demanded exactly 3 check rounds even when the first failed check is the exit (now: in order, the first failure is the last).
* Tests: `tests/ckwire.rs` (14: repairs, unrepairable, one test per CR rule with exactly its own rule, incl. fewer than 8 cycles low between iterations); 270 tests in `cargo test --release -p ucie`, clippy clean, `tools/ucie/test.sh` rc 0.
* E2E (`adv` config of run_all.sh, `-G LANES=64 -G ADV=1`): 10 PASS runs (no defect, each of ckp / ckn / trk / vld defect in both directions, a mixed one) + faults 214 .. 220 (CR1 .. CR7) + 221 (UC-RG5: 9.5.3.39 reads
  "No Repair" after a repair): 18 / 18 match on the final SV; the 9 `x8` runs also match (tb width plumbing). Sample of the existing configs after the shell / SV changes: `quick` FAULT=2* (22), STUCK (11), UCIE_FORMAT=2 (26) and the plain run all match, `advrep` match.
  The full matrix, the sweep and mutation were NOT run (next lane). All `/mnt/bulk/carc-target/ucie7c*` target dirs are deleted: the next lane must rebuild (scratch out dirs under /mnt/bulk/carc-scratch-models/ucie7c are kept).

## Left (exactly)
1. **Sideband repair (4.5.3.2)** with the redundant sideband pair and the 9.5.3.39 fields 19:16 / 23:20 (still 0); the SV x64 module has no redundant sideband pins; data lane repair is not modelled by the x64 module (a failed data lane -> TRAINERROR).
2. **Final gates on ONE final SHA**: full `tools/ucie/run_all.sh` with RUN_TIMEOUT=3600 (~3 h, 331 runs + the 17 adv runs; the `adv` config is a new build), then `SWEEP=1 SKIP_BUILD=1` with the SAME OUT_ROOT, then tools/ucie/test.sh. Update README section 5 counts.
   Scratch: `/mnt/bulk/carc-scratch-models/ucie7c/b.sh <script> ...` (lane environment; OUT_ROOT /mnt/bulk/carc-scratch-models/ucie7c/out); targets /mnt/bulk/carc-target/ucie7c*.
3. **Mutation** of `ckrepair.rs`, `ckchk.rs`, the new `mb.rs` / `phy.rs` branches and the rest as before (see the ucie7 note: `/mnt/bulk/carc-scratch-models/ucie7/mut_all.sh`; survivor `rlt.rs:57 lit 1->0`; none of the new code mutated yet).
4. Known limits listed in spec-review.md (round 7 section); SV mute-responder not E2E-tested; check rounds of the Rust die as the SV's Receiver with a Rust-injected fault (`CkFlt`) are unit-tested only, the E2E faults are the SV's.
