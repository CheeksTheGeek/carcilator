<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# NVMe models (`nvme`)

An NVMe controller model, host driver and driver-visible rule checker written from NVM Express Base 2.1 (2.3 for the version
table), NVM Command Set 1.1 and NVMe over PCIe Transport 1.3. Same pattern as `usbhc`: driver + behavioural controller + checker
that run in-process and as a Carcilator PCIe host program. The specifications are licensed: sources cite figures and sections and quote
nothing but a few words.

| Item | Where |
|------|-------|
| Crate (pure Rust, simulator independent) | `crates/nvme` |
| Carcilator foreign modules + PCIe host program `nvme_drv` | `crates/nvme-carc` |
| Rule catalogue (generated, gated) | `docs/ref/nvme/rules.md` |
| Build / run / gates | `tools/nvme/{build,run_all,test,mutate}.sh`, `tools/nvme/gen_tb.py`, `tools/nvme/faults.tsv` |
| AXI adapters; the SV reference controller | `rtl/nvme_ref/axi_adapt.sv`, `rtl/nvme_ref/nvme_ref.sv` |

## What is modelled

* `regs`, `cmd`: CAP / VS / INTMS / INTMC / CC / CSTS / AQA / ASQ / ACQ, doorbells with stride `4 << CAP.DSTRD`, SQE / CQE codecs,
  status codes, PRP entries and lists, SGL descriptors (Data Block, Bit Bucket, Segment, Last Segment; Keyed / Transport are refused
  as unsupported on PCIe).
* `model`: the controller. Enable / Controller Reset / normal and abrupt shutdown with CSTS.RDY and CSTS.SHST timing (one CAP.TO unit
  is 2048 clocks, defined here), Admin SQ / CQ, I/O queues (contiguous), round-robin arbitration, completion queue flow control, phase tag,
  Invalid Doorbell Write Value event, interrupts (pin, MSI, MSI-X; INTMS masking; Interrupt Coalescing and Vector Configuration).
  Admin: Identify (CNS 00 01 02 03 05 06 07 10 11 12 13), Create / Delete I/O SQ / CQ, Get / Set Features (arbitration, power, temperature
  threshold, error recovery, volatile write cache, number of queues, interrupt coalescing, interrupt vector configuration, write
  atomicity, async event config), Get Log Page (error, SMART, firmware slot with offset), Abort, Asynchronous Event Request (AERL 3),
  Format NVM (512 B / 4 KiB LBA formats). NVM: Read, Write, Flush, Compare, Write Zeroes, Dataset Management (deallocate), with LBA range,
  MDTS and namespace checks and their status codes. One namespace (NSID 1; NSID 2 is valid but inactive), no metadata, no protection information.
* `driver`: a driver written the way system software follows Base chapter 3 (init, queues, PRP lists, SGLs with Bit Bucket, I/O, shutdown).
  `DrvFault` (57 variants) breaks exactly one rule.
* `checker`: 76 rules (`NVME-R/V/D/Q/P/C/A/N/I`), cited by figure or section (`rules.md`). A scenario can flag a deliberately invalid command
  (`HostIf::negative`); the checker then expects the status code the specification names (`NVME-V10`) instead of reporting the host rule.
  `ModelFault` (26 variants) breaks the controller rules.
* `scenario`: the session both the tests and the Carcilator run execute (init, identify, features, queue creation, data-checked workload
  with PRP lists / SGLs / Bit Bucket / Compare / Write Zeroes / Dataset Management / Flush, ~35 deliberately invalid commands with their statuses,
  asynchronous event and abort, log pages, interrupt tests, Format NVM, shutdown, reset, second life).

## Limits (defined here)

* The xdma AXI Bridge has one user interrupt: Carcilator runs use MSI with one vector. Rules NVME-I1, I3, I4, I5 (several vectors,
  MSI-X aggregation) are exercised in-process only (`tools/nvme/sim_only.tsv`).
* Memory page size 4 KiB in the SV reference; non-contiguous queues (CAP.CQR = 0) are in the Rust model only (`PC = 0` with CQR = 1 is a rule).
* The DMA bus moves 16 bytes per beat, so Carcilator runs use small transfers (at most 24 blocks).
* The SV reference controller (`nvme_ref.sv`) is the "min" subset: Admin queue + one I/O pair, PRP, Read / Write / Flush, Identify, a few features.

## Running

```
tools/nvme/test.sh          # cargo test + clippy -D warnings for nvme and nvme-carc
tools/nvme/run_all.sh       # builds the Carcilator configurations (model, ref) and runs the driver over the PCIe BAR
tools/nvme/mutate.sh out.tsv "1 2 3 4 5 6"   # mutation run of the checker
```

## Open-source controller RTL

Searched 2026-12 (GitHub); clones under `/mnt/bulk/carc-scratch-models/oss/`, nothing is committed.

* `antmicro/alkali-csd-hw` (commit `868f273c4771b02b9d991460600050effddf2ec1`, via `antmicro/alkali-csd-projects` commit
  `83945484f84adf75f2a9c20564a9e28a59402c4e`): Chisel `NVMeCore` is only the NVMe register file (CSR) of an accelerator board; queue processing
  is done by firmware on a CPU and the build needs sbt / Vivado 2019.2 and the board. Not runnable with this driver under Carcilator.
* `yu-zou/DirectNVM` (commit `c3c3b1e9b73ca548489a7aacf0bca0fefa44c804`): a Vivado block design with Xilinx IP (vendor models) driving an
  SSD: a host-side design. Not a device-side controller.
* `antmicro/nvme-verilog-pcie`: a copy of `verilog-pcie` (PCIe-to-AXI bridges, DMA), no NVMe controller.
