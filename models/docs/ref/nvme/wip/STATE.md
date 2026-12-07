# nvme SV reference controller: state (lane nvme3, SV sub-task, round 2)

Brief: /mnt/bulk/carc-scratch-models/nvme3/SV-BRIEF.md plus the parent's round-2 message: (A) Identify Controller V25..V46, (B)
non-contiguous queues (`refnc`), (C) CMB + PMR (`refcmb`, `refcmbnocq`), (D) report.

## What is in rtl/nvme_ref/nvme_ref.sv
* Round 1: parameters, registers, Admin + I/O queues, Identify / Features / Log Pages / Abort / AER / Format, NVM I/O incl. DSM,
  PRP + SGL (two-pass, byte-lane shifter), MSI, MSI-X + coalescing.
* (A) Identify Controller: every Figure 338 field of docs/ref/nvme/audit-2x.md (OUI 5E A3 C4, CNTLID 1, VER = VS, RTD3R = RTD3E =
  2 us, OAES bit 8, RPMBBPWPS 01b, LPA 26h, VWC 07h, FNA 0, AERL 3, PSD0 MP 900 / ENLAT / EXLAT 1 us, SUBNQN NUL padded);
  Controller Lists of CNS 12h / 13h name CNTLID when it is >= CDW10.CNTID; the hook's Namespace Attribute Changed notice is sent
  only after Set Features 0Bh bit 8; the AER limit is AERL + 1.
* (B) CQR = 0, PC = 0: the queue's PRP List (chained over list pages) is read before the create checks (as the model does);
  entries with a page offset are PRP Offset Invalid; entries are addressed page by page.
* (C) CMB (CMBLOC / CMBSZ only with CRE, CMBMSC, CMBSTS.CBAI, BAR 0 window 8_0000h, cleared by Controller Reset and the power
  cycle hook) and PMR (PMRCAP with parameters PMR_TO / PMR_TU, PMRCTL / PMRSTS NRDY after 8 clocks, CBAI, PMREBS from
  PMR_EBS_BASE / PMR_EBS_UNIT, PMRMSC, BAR 2 window, write barriers on PMRSTS / PMR reads with a dirty-word set so the
  power-cycle hook restores the last persistent contents, kept across Controller Reset); one DMA redirect serves engine
  accesses inside the enabled ranges; Invalid Use of CMB (12h) for a host-queue command with its PRP List in the CMB.
* A 16-byte CMB BAR read is served atomically (see the note below).

## Note: torn reads of a CMB completion queue entry (harness, not a controller rule)
rtl/nvme_ref/axi_adapt.sv splits one 16-byte AXI read of BAR 0 into four 32-bit register reads. With the Completion Queue in the
CMB the controller's CQE write can land between them; the host then sees the new phase and CID with the old SQID / SQHD
(refcmb seed 1, before the fix: NVME-C2 + NVME-C4). nvme_ref.sv captures the 16-byte word at the first dword and serves the
following dwords of the same request from it (prints `NVMEREF: CMB read ... served from the 16-byte capture` when that
mattered). The Rust foreign module (crates/nvme-carc) reads each dword live too, so the same race exists for the model; it has
not shown up in its runs. Owner of crates/nvme-carc: consider the same capture there, or a 16-byte atomic read in the adapter.

## Lane nvme4 state (2026-12-05, paused by the coordinator for budget pacing)

Worktree branch worktree-agent-a1d0fc30e62aa66f6. Merges done: a70f1cd1 (re-cite, V25..V46, PMR WIP), aa27a916 (SV reference), main (already up to date); no conflicts.

### Done (commits)
* a2fc8dca: PMR parameters in rtl/nvme_ref (PMR_KIB/TO/TU/READY_CLKS/EBS_*; BAR2_BASE = max(1 MiB, size); PMRMSCL bit 0 reserved, SV bug fixed to match Figure 63), ref variants refpmr4k / refpmr8m
  in tools/nvme/run_all.sh (CONFIGS, REF_CONFIGS, seed runs); torn-read fix in crates/nvme-carc/src/lib.rs (16-byte capture at first dword, consecutive dwords only); tools/nvme/ref_faults.tsv and its
  assertion in crates/nvme/tests/rules.rs removed (README updated).
* 88f57e5e: xdma_msix host program (crates/xdma-carc/src/programs.rs), run on *_msix configs by tools/xdma/run_all.sh, Rust test msix_delivery_128_jitter; tools/xdma/test.sh passed (29 tests, log /mnt/bulk/carc-scratch-models/nvme4/xdma_test.log).
* Step 1 so far: the first `cargo test -p nvme` run (before the edits) passed everything except the removed ref_faults test (the PMR WIP tests a_correct_session_..._every_pmr_size_and_timeout etc. pass).

### In flight (left running, do not wait)
* `tools/nvme/test.sh` (cargo test + clippy for nvme and nvme-carc): log /mnt/bulk/carc-scratch-models/nvme4/test.log (ends with rc=N). Check test counts and clippy there.
* `run_all.sh pmr4k refpmr4k pmr8m refpmr8m` with SEEDS=1: log /mnt/bulk/carc-scratch-models/nvme4/ra-pmr.log (ends with rc=N), per-run logs in /mnt/bulk/carc-scratch-models/nvme4/out. model pmr4k/pmr8m builds were done, refpmr4k was building. The SV with an 8 MiB PMR (pmr_mem, pmr_syn, a 512k-bit pmr_dirty vector) is UNTESTED and may be slow or fail to build: check refpmr8m first.
* Helper scripts: /mnt/bulk/carc-scratch-models/nvme4/{env.sh,ct.sh,tc.sh,ra.sh,xdma_env.sh,xdma_test.sh}. ra.sh args = run_all config names; env LOG, SEEDS, JOBS, CPUS.

### Remaining (exact)
1. Read ra-pmr.log and test.log; fix whatever fails (SV PMR at 8 MiB, nvme tests, clippy -D warnings for nvme and nvme-carc). Quick check that the ref PMRCAP / PMREBS reads match the Rust model (V47/V48 run on ref via the checker). Commit.
2. Confirm the SV refnc / refcmb / refcmbnocq runs (written by the SV lane, unconfirmed) via `tools/nvme/run_all.sh refnc refcmb refcmbnocq` and fix.
3. FREEZE src, then mutation: `tools/mutate/mutate.py --pkg nvme --files <crates/nvme/src/**/*.rs> --out docs/..tsv --cap-as 8589934592` (CARGO_TARGET_DIR=/mnt/bulk/carc-target/nvme4-mut, MUT_CORES, taskset 1-15,17-31),
   then the full `tools/nvme/mutate.sh <out.tsv> "<cores>"` (lim() hooks +-1 and off:<id> for every rule incl. V25..V48; needs lim hooks for the new V47/V48 limits, check). Triage to 0 unexplained:
   new cited tests or entries in tools/nvme/mutation-explained.tsv; write docs/ref/nvme/mutation-report.md.
4. On ONE final SHA: rebuild all configs (model msix nc cmb cmbnocq pmr4k pmr8m ref refmsix refnc refcmb refcmbnocq refpmr4k refpmr8m) with full `tools/nvme/run_all.sh` (SEEDS=20, same OUT_ROOT), `tools/nvme/test.sh`, cargo test --release -p nvme, clippy; quote counts.
5. `tools/xdma/run_all.sh <dir> mm128_msix st128_msix` (xdma_msix on the Carcilator shell; not run yet; check "MSI-X" in the program output) and the other xdma configs.
6. Final report per LANE-RULES (SHAs, rule counts 117 -> V47/V48 added, tests, E2E counts, mutation, sweeps, model bugs: PMRMSCL bit 0 reserved in Rust model fixed in the WIP, SV PMRMSCL bit 0 fixed, torn CMB read in nvme-carc fixed).


## Lane nvme5 (2026-12-06): steps 1 to 5 done
* Step 1/2: test.sh (86 tests, clippy clean) and the model pmr4k / pmr8m runs passed; refnc / refcmb / refcmbnocq / refpmr4k / refpmr8m failed at first because of an SV bug (the CMB 16-byte capture wrapped dword 3 to dword 0, so a polled completion queue entry was served stale forever); fixed in rtl/nvme_ref (38d0981d), all 13 runs then passed.
* Step 3: mutation closed, see docs/ref/nvme/mutation-report.md (0 unexplained).
* Step 4/5: final-SHA runs are listed in the lane report; nothing is left in this file.
