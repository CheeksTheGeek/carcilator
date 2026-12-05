<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# nvme2 lane: state and resume notes

Lane `nvme2` (follow-ups to NVMe round 1). Scratch: `/mnt/bulk/carc-scratch-models/nvme2` (OUT_ROOT `.../nvme2/out`, TMPDIR `.../nvme2/tmp`),
CARGO_TARGET_DIR `/mnt/bulk/carc-target/nvme2`, NVME_TARGET_ROOT `/mnt/bulk/carc-target/nvme2`.
Specs extracted: `/mnt/ssd/carc-models-specs/nvme/` (Base 2.4, PCIe Transport 1.4, NVM Command Set 1.3 text).
New rules cite "Base 2.4" / "Transport 1.4" figures (the round-1 header says Base 2.1; 2.4 numbering differs after Figure ~100).

## Done (committed)
* a. MSI-X under Carcilator: the controller keeps the MSI-X Table / PBA in BAR 0 (`MSIX_TABLE` 0x4000, `MSIX_PBA` 0x3000), sends each message as a
  4-byte posted write on its DMA bus (bridge user logic owns the table: PG194 Table 11 pf0_msix_cap_*; `msix_enable` / function mask are not
  ports of the bridge variant, so the Function Mask is a defined limit). Rules NVME-I6..I9, model faults MsixMaskIgnored / MsixPbaNotSet /
  MsixUnmaskLost, driver fault MsixLateProgram. Build with `tools/nvme/build.sh msix <out> --user model --msix`, run with `+NVME_MSIX`.
* c. Non-contiguous queues: the model reads the PRP List of PC = 0 queues from host memory (chained lists), rules NVME-Q11, Q12, model fault
  QueueListIgnored (caught as NVME-C3), driver faults QueueListEntryOffset / QueueListShort. Carcilator: `--param CQR=0 --param MQES=511`, `+NVME_NC`.

## Not done yet (in order)
* d. CMB / PMR (design in this file's history: flat BAR space, CMB in BAR 0 at 0x8_0000, PMR in BAR 2 at 0x10_0000; HostIf mread / mwrite become async).
* e. Mandatory 2.x audit table (`docs/ref/nvme/audit-2x.md`) and the items it finds.
* b. Fuller SV reference controller (`rtl/nvme_ref/nvme_ref.sv`), `REF_FAULTS` derived from faults.tsv.
* version history (`docs/ref/nvme/versions.md`), run_all.sh rows for msix / nc configs, mutation (`tools/nvme/mutate.sh`), 20-seed sweeps.
