<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# UCIe round 5: state (RESUME note, lane ucie6 stopped on the shared-machine limits)

## Done (all committed on branch worktree-agent-adf5f5b5b11a2e2e2)
Six of the seven mandatory items, each with Rust model, SV module, checker rule(s), unit tests, Carcilator runs and fault runs (see `spec-review.md`, README 7d):
sideband parity UIE (UC-SB16), Adapter LSM PM negotiation (UC-PM6/PM7), RDI/FDI stall handshake (UC-RD6/RD7/FD4/FD5), Runtime Recalibration (UC-RC1/RC2),
Management Transport Heartbeat / Init Done (UC-MG5/6/7), hardware-driven registers + Link Control enables (UC-RG5/RG6). 120 rules.

## Left (exactly)
1. **Runtime Link Testing parity (3.9)**: not started, design in `spec-review.md` (block-granular insert / strip in Rust `Adapter::data` / `rx_bytes`, SV block queue / `block_done`, checker `s.chunks`).
2. **Open E2E bug**: `+UCIE_ADV_SV=1F800B0 +UCIE_ADV_RUST=1F800B0 +UCIE_LC_SV=0000a000 +UCIE_LC_RUST=0000c000` (common format = Start Header only, bit 25) and also `+UCIE_LC_SV=8000` / `+UCIE_LC_RUST=8000`
   alone hang (watchdog, both ACTIVE) while Rust-vs-Rust (`tests/hwregs.rs`) passes; `{24,25}` common works (`+UCIE_ADV_SV=B0000B0 +UCIE_ADV_RUST=30000B0`). Suspect: a Rust Adapter that starts with
   `fmt=3` and resolves to Format 4 from a single bit, or the SV, in one-bit resolution. Not diagnosed. The run in `run_all.sh` (`UCIE_LC_SV=0000a000 +UCIE_LC_RUST=0000c000`) will MISMATCH until fixed.
3. **E2E matrix**: last full quick run (dev7, before the compliance-mode latch fix): only the COMP / seed runs and the run above mismatched; after the fix `+UCIE_COMP=` is 21/21. The full `run_all.sh`
   (all 10 configs) + `SWEEP=1` on the final SHA, and the 4 timeout reruns (advrep run8, advrev run29, mgmt run243, mgmt run247) with `RUN_TIMEOUT=3600`, were NOT run to completion.
4. **Source mutation** (`/mnt/bulk/carc-scratch-models/ucie6/mut_all.sh <name> <workers<=8> [files] [-- --no-baseline]`, `NOREG=1` for emission mutants only, `REGIONS="file:a-b:name"` for token ranges):
   7792 mutants in total (d2d.rs 3018, chk.rs 2002, mpg 640, phy 557, mb 342, flit256 337, sb 247, ...), 517 emission mutants (chk, ifc). Only 21 rows exist (`mE.partial.tsv`), none triaged.
   `tools/ucie/mutate.sh` (limits + 120 rules off) was not rerun; `mutation-report.md` is still the round-4 report.
5. README section 5 run counts are not updated (the quick config now has about 450 runs with SWEEP).
6. Cleanup: ucie5* / ucie6m-* target dirs and ucie6 dev dirs were deleted; `/mnt/bulk/carc-target/ucie6*` (the cargo target and `ucie6-quick`) and `/mnt/bulk/carc-scratch-models/ucie6` remain.
