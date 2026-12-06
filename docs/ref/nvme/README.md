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
| Rule catalogue (generated, gated) | `docs/ref/nvme/rules.md`; version history `versions.md` (`tools/nvme/versions.py`); 2.x audit `audit-2x.md` |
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
  `DrvFault` (63 variants) breaks exactly one rule.
* `checker`: 117 rules (`NVME-R/V/D/Q/P/C/A/N/I`), cited by figure or section (`rules.md`). A scenario can flag a deliberately invalid command
  (`HostIf::negative`); the checker then expects the status code the specification names (`NVME-V10`) instead of reporting the host rule.
  `ModelFault` (69 variants) breaks the controller rules.
* `scenario`: the session both the tests and the Carcilator run execute (init, identify, features, queue creation, data-checked workload
  with PRP lists / SGLs / Bit Bucket / Compare / Write Zeroes / Dataset Management / Flush, ~35 deliberately invalid commands with their statuses,
  asynchronous event and abort, log pages, interrupt tests, Format NVM, shutdown, reset, second life).

## Round 2 (lane nvme2, 2026-12)

New rules cite Base 2.4, PCIe Transport 1.4 and NVM Command Set 1.3 (the round-1 rules keep their Base 2.1 figure numbers; `versions.md` lists both).

* MSI-X under Carcilator (NVME-I6 .. I9): the controller keeps the MSI-X Table (BAR 0 offset 0x4000) and PBA (0x3000) itself and sends each message as a
  4-byte posted write on its DMA bus, as user logic does behind an AXI Bridge (PG194 Table 11 `pf0_msix_cap_*` advertise the capability; the bridge has no
  `msix_enable` / function-mask port, so the Function Mask is not visible to the model: a defined limit). Held messages (mask bit) set the PBA and are sent on unmask.
* Non-contiguous queues (NVME-Q11, Q12): PC = 0 queues are read from the pages of a PRP List in host memory (chained lists included); CAP.CQR = 0 configuration.
* Controller Memory Buffer and Persistent Memory Region (NVME-R14, Q13, P13, V16 .. V20): registers CMBLOC / CMBSZ / CMBMSC / CMBSTS / CMBEBS / CMBSWTP and PMRCAP / PMRCTL /
  PMRSTS / PMREBS / PMRSWTP / PMRMSCL / PMRMSCU, the controller address range (CBA, CMSE, CBAI), the CMB in BAR 0 (0x8_0000, 64 KiB) and the PMR in BAR 2
  (4 KiB to 8 MiB, 64 KiB by default), submission and completion queues, PRP Lists and data in the CMB, data buffers in the PMR, Invalid Use of Controller Memory Buffer (12h), PMR readiness,
  write barriers (PMRSTS read, PMR read) and persistence across Controller Reset, PMR disable and a power cycle (test hook BAR 0 + 0xF04).
* Mandatory 2.x behaviour the round-1 model left out (`audit-2x.md`; NVME-V21 .. V24): CNTRLTYPE, Identify CNS 08h, log pages 00h, 04h, 05h, 12h, CRTO.
* The SV reference controller grew to four I/O queue pairs, Compare, Write Zeroes and the identify structures of CNS 03h, 05h .. 08h (round 3: the full controller,
  every driver defect of `tools/nvme/faults.tsv` is routed to it by `tools/nvme/run_all.sh`; the old `ref_faults.tsv` subset list is gone).

## Round 3, item 2: every mandatory Identify Controller field (lane nvme3, NVME-V25 .. V46)

* `audit-2x.md` lists every `M` field of the I/O controller column of Base 2.4 Figure 338, the value both controllers report and the rule that judges it
  (22 new rules, 23 `ModelFault` variants, all `V` group; `checker/ident.rs`). Fields the host can only compare with something else it sees are judged when both
  sides are known, whichever arrives last: VER and VS, FR and the Firmware Slot Information log page, the CNTLID in the Controller Lists (CNS 12h, 13h, with the
  CDW10.CNTID filter), VWC.FB and the outcome of Flush with NSID FFFFFFFFh, VWC.VWCP and Set / Get Features 06h, FNA.FNVMBS and Format NVM with NSID FFFFFFFFh,
  OACS.FNVMS and Format NVM, LPA and the log pages 00h, 05h, 12h, OAES / Set Features 0Bh and the Namespace Attribute Changed notice.
* RTD3R / RTD3E (2 us each, defined here) are judged on the reads of CSTS and reported when the wait ends; a wait that also exceeds the CAP.TO window is NVME-V1 / V3 only.
* The session now sends one Flush and, in the full session, one Format NVM with NSID FFFFFFFFh, and enables Asynchronous Event Configuration bit 8 only after the
  controller was shown not to send the Namespace Attribute Changed notice before (the model drops the hook event while the bit is clear).
* The SV reference controller has to report the same values (audit-2x.md) and accept Flush with NSID FFFFFFFFh (VWC.FB = 11b); it is edited by another lane.

## Round 3, item 7: the PMR at every size and timeout (lane nvme3, NVME-V47, V48)

* The Persistent Memory Region is any power of two from 4 KiB to 8 MiB (`NvmeCfg::pmr_kib`; Carcilator parameter `PMR_KIB`). 4 KiB is the unit PMRMSC.CBA
  is in and the smallest window the AXI BARs of the bridge take (PG194, `xdma-carc` cfg: AXI BAR windows are at least 4 KB), 8 MiB keeps BAR 2 inside the
  24-bit register bus. On the register bus BAR 2 starts at the larger of 1 MiB and the PMR size (`regs::bar2_base`; the bridge wants PCIEBAR2AXIBAR_2
  aligned to the size of BAR 2), so 64 KiB keeps 0x10_0000. `tools/nvme/build.sh --pmr-kib N` writes the matching bridge JSON into the output directory.
* PMRCAP.PMRTO (1 ..= 255, `PMR_TO`) and PMRCAP.PMRTU (0: 500 ms, 1: minutes, `PMR_TU`); a minute is 120 units of 2048 clocks (defined here). PMRSTS.NRDY clears
  `pmr_ready_clks` (`PMR_READY_CLKS`, default 8) after PMRCTL.EN is set, at most the whole window; NVME-V17 judges the window with a 64 clock slack to the
  picosecond (`tests/boundaries.rs`: PMRTO 255 in both units). PMREBS = PMRWBZ (24 bits, `PMR_EBS_BASE`, 0: no information) x PMRSZU (`PMR_EBS_UNIT`: bytes,
  KiB, MiB, GiB), default 4 KiB; PMRSWTP stays 0 (no information); PMRRBB is 0.
* NVME-V47 (PMRCAP defined) and NVME-V48 (PMREBS defined) with 6 `ModelFault` variants; the BAR the host used is `Checker::pmr_bar` (2: the bridge's BAR 2).
* The session adapts to the size of BAR 2 (`NvmeDriver::pmr_bytes`): the first and the LAST dword of the region are written, barriered and read back (also after
  PMR disable / enable and the power cycle), the PMR data buffer is two blocks at 4 KiB, one block at 2 KiB in a region below 8 KiB, and skipped when no block fits.
* Write barriers cost the pages written (a 4 KiB dirty set), not the size of the PMR.
* Model fix found on the way: PMRMSCL bit 0 (reserved, RO 0) was writable; it now reads 0.
* Carcilator configurations `pmr4k` (4 KiB) and `pmr8m` (8 MiB, PMRTO 255) in `run_all.sh`.

## Limits (defined here)

* The xdma AXI Bridge has one user interrupt: the `model` Carcilator configuration runs MSI with one vector. Several vectors run in the `msix` configuration
  (the controller's own table, `build.sh --msix`); `tools/nvme/sim_only.tsv` is empty.
* The bridge master serves single-beat AXI transfers (register accesses of 32 bits; CMB accesses are split at 16-byte beats); BAR 0 is 1 MiB and BAR 2 64 KiB
  in the `cmb` configuration (`pciebar2axibar_2 = 0x10_0000`; the PMR configurations `pmr4k` / `pmr8m` size BAR 2 4 KiB / 8 MiB, `pciebar2axibar_2` = 0x10_0000 / 0x80_0000); the interrupt messages use a second AXI window at 0xFEE0_0000.
* Memory page size 4 KiB in the SV reference; the SV reference has no SGLs, Dataset Management, Format NVM, Get Log Page, AER, coalescing, MSI-X, non-contiguous
  queues or CMB / PMR (the Rust model has them).
* The DMA bus moves 16 bytes per beat, so Carcilator runs use small transfers (at most 24 blocks).
* The CMB is 64 KiB (CMBSZ SZU 4 KiB); the PMR is 4 KiB to 8 MiB (a power of two; defined here: the model refuses other sizes when it is built), PMRTO 1 to 255,
  a minute is 120 PMRTO units, the elasticity buffer size is a model parameter and PMRSWTP is 0; PMR persistence needs a write barrier (PMRSTS read or PMR read) before a power cycle (defined here: the
  model snapshots the PMR at each barrier).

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
