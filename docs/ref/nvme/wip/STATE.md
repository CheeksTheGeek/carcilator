# nvme SV reference controller: state (lane nvme3, SV sub-task)

Brief: /mnt/bulk/carc-scratch-models/nvme3/SV-BRIEF.md. Increments 1 (params + plumbing + full engine with MSI) and 2 (coalescing +
MSI-X) are implemented in rtl/nvme_ref/nvme_ref.sv; increments 3 (non-contiguous queues), 4 (CMB + PMR) are NOT.

## What is in nvme_ref.sv
* Parameters DSTRD MQES MAX_IOQ MDTS CQR MSIX NVEC CMB_KIB PMR_KIB CMB_FLAGS (gen_tb.py now passes them to `nvme_ref` too).
* Registers, enable / reset / shutdown, doorbells with stride and the invalid-doorbell event, test hooks F00h / F04h.
* Admin queue + I/O queues 1..MAX_IOQ (SQ -> any CQ), round robin with CQ flow control.
* Identify CNS 00 01 02 03 05 06 07 08 10 11 12 13; Create / Delete queues with every status of the Rust model's order; Get / Set
  Features 01 02 04-0B (sel 0/1/3); Get Log Page 00 01 02 03 04 05 12 (offset, NUMD, error log with 64 entries); Abort; AER (AERL 3);
  Format NVM (512 B / 4 KiB).
* Read Write Flush Compare Write Zeroes DSM on a 1 MiB namespace (written-sector map: unwritten / deallocated reads zero).
* PRP for any CC.MPS, SGL Data Block / Bit Bucket / Segment / Last Segment; two passes (validate, then move) so an invalid pointer
  touches nothing; byte-granular lane shifter with dm_be.
* MSI from the interrupt status (INTMS / INTMC), MSI-X table 4000h / PBA 3000h, mask / held / unmask, coalescing (thr, time x 16
  clocks, CD per vector).

## Not done (next increments)
* CQR = 0 non-contiguous queues (PC = 0 completes Invalid Field today): refnc.
* CMB / PMR (registers read 0): refcmb, refcmbnocq.
* tools/nvme/ref_excluded.tsv lists the 5 driver defects that need those variants.
* tools/nvme/ref_faults.tsv (the old +NVME_SCEN=min subset list) is no longer read by run_all.sh but is asserted by
  crates/nvme/tests/rules.rs (crates/nvme is the parent's): the parent should drop that test and the file.

## Results (2026-12-05, Carcilator models-bin-e97c, OUT_ROOT=/mnt/bulk/carc-scratch-models/nvme3-sv/out)
Build: `tools/nvme/build.sh ref <out>/ref --user ref`, `tools/nvme/build.sh refmsix <out>/refmsix --user ref --msix`.
Run: `SKIP_BUILD=1 OUT_ROOT=... CPUS=9-15,25-31 tools/nvme/run_all.sh ref` / `... refmsix`.
* run_all prints `ref fault runs: 58 of 63 driver defects (5 excluded in tools/nvme/ref_excluded.tsv)`.
* ref: 77 / 77 runs match (20 seeds PASS with the full CNT counters, +NVME_IRQ seed 3 PASS with irqs, 56 driver defects each FAIL with
  exactly its own rule, MpsAboveMax included: the SV honours CC.MPS).
* refmsix: 23 / 23 match (20 seeds PASS with CNT + msix_masks, +NVME_IRQ PASS, IntmsInMsix -> NVME-I5, MsixLateProgram -> NVME-I9).
* Negative self-test: an SV mutant whose coalescing timer never fires (refmsix, seed 1) fails with exactly NVME-I4.
* No Rust-model or checker bug found: every SV / Rust difference met was a timing difference the checker tolerates.
  Observation only (not a rule): the Rust Identify Controller pads SUBNQN with spaces; Base Figure 312 describes SUBNQN as a
  NUL-terminated string (the SV writes it NUL-terminated).
