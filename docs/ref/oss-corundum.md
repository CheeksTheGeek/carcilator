# corundum/corundum (mqnic), Alveo AU250 PCIe / DMA part on the pcie4 shell

Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.

Script: `tools/oss/corundum.sh`. Nothing cloned is committed (`/mnt/bulk/carc-scratch-models/oss/corundum`, shallow fetch of the pin).

**Result: PASS** (`OSS corundum: PASS`; 17 host-program checks, CHK-TL 0 violations; 7 endpoint reads, 8 endpoint writes). The Carcilator build of the
design takes about 5 minutes, the run seconds.

| item | value |
|---|---|
| repository | `https://github.com/corundum/corundum` at `1ca0151b97af85aa5dd306d74b6bcec65904d2ce` |
| design | `fpga/mqnic/Alveo/fpga_100g`, build `fpga_AU250` (`rtl/fpga_core.v` and the `SYN_FILES` of `fpga_AU250/Makefile`, `fpga/common/rtl/*`, `fpga/lib/*`) |
| IP | `pcie4_uscale_plus`, Gen3 x16, 512-bit, CQ/RQ/CC straddle + RC 4-TLP straddle, client tags, MSI-X external (table BAR0+0x10000, BIR `BAR_1:0`), BAR0 16 MB 64-bit prefetchable, IDs 1234:1001, class 020000 (`ip/pcie4_uscale_plus_0.tcl`) |

## The boundary (what is ours, what is the design's)

`fpga_core.v` is unmodified (it is also the module the design's own cocotb test wraps). The board top-level `fpga_au200.v` is not used:
it contains the clock generation (MMCM, BUFGs, IBUFDS), the vendor `pcie4_uscale_plus_0`, the CMAC/GTY wrapper (`cmac_gty_wrapper.v`,
`cmac_usplus` IP) and the pins. `tools/oss/gen_corundum_tb.py` writes the testbench that does the top-level's job at the `fpga_core`
boundary:

* PCIe: our shell (`pcie4_uscale_plus_0`, generated from `tools/oss/cfg/corundum_au250.json`) is wired to the core's RQ / RC / CQ / CC,
  sequence-number, `cfg_fc`, `cfg_mgmt` and MSI-X ports as `fpga_au200.v` does (`pcie_tfc_*_av`: low two bits);
* **CMAC / Ethernet stubbed**: the MAC-level AXI4-Stream ports `qsfp_tx_*` / `qsfp_rx_*` of every channel are looped back (TX stream to RX
  stream, `tready` high, link status up, no flow control), and the CMAC's TX timestamp interface is emulated per channel: at the end of each
  frame `qsfp_tx_ptp_ts_valid` pulses with the 16-bit tag the frame carried in `tx_axis_tuser[16:1]` (what `cmac_gty_wrapper.v` feeds the CMAC IP
  as `tx_ptp_tag_field_in`) and a free-running timestamp, because with `PTP_TS_ENABLE` the TX completion waits for it. DRP, module-present and
  interrupt pins are idle; DDR / HBM are disabled (`DDR_ENABLE = 0`), the CMS slave never answers;
* clocks and resets: 322 MHz MAC clock, 156.25 MHz PTP clock, 125 MHz sample clock, reset pulses; `clk_250mhz` / `rst_250mhz` come from the shell.

Configuration (`fpga_AU250/config.tcl` values except): `EQN_WIDTH=2` (4 event queues and interrupts), `TX_QUEUE_INDEX_WIDTH=3` and
`RX_QUEUE_INDEX_WIDTH=3` (8 queues each: the driver model opens them all and each is a handful of MMIO round trips),
`IF_COUNT=1`, `PORTS_PER_IF=2` (see finding 1). Vendor primitives: none of the compiled files uses one (the board top-level was the only user);
no vendor simulation model or encrypted IP.

## What runs

Host program `corundum_mqnic` (`crates/pcie4-carc/src/oss_corundum.rs`), the register flow of the design's own driver model
(`tb/fpga_core/mqnic.py`, `test_fpga_core.py`): enumeration (IDs, 16 MB BAR, MSI-X capability: table in BAR0 at 0x10000), the design's MSI-X
table programmed through BAR0, register-block walk (14 blocks; FW ID block: FPGA ID 0x04b37093, board ID 0x10ee90c8), interface 0 (features
0x1f11, 2 ports, 2 scheduler blocks, MTU 9214), event / completion / TX / RX queue managers, RX queue map, port and round-robin scheduler enable,
EQ 0 + CQ 0 (RX) + CQ 1 (TX), RXQ 0 with 16 buffers, TXQ 0; then one 1024-byte packet from host memory (TX descriptor read, data read with a 10-byte
misalignment), looped back by the stub, received into the RX buffer; checks: both completion records, the packet bytes, the RX checksum
(`~checksum(data[14:])`, as the design's test asserts), the event record and the MSI-X message of vector 0.

## Failures and findings

| # | symptom | root cause | disposition |
|---|---|---|---|
| 1 | build: `%Error-UNSUPPORTED: mqnic_rx_queue_map.v:259:9: Unsupported in carcilator: type '<error>'` | with `PORTS_PER_IF = 1` (the AU250 configuration: one port per interface) `CL_PORTS = $clog2(1) = 0` and the statement `indir_tbl_index_reg[INDIR_TBL_ADDR_WIDTH +: CL_PORTS] <= req_id` sits in `if (PORTS > 1)`: a zero-width part-select in a dead branch. LRM 11.5.1 requires a positive width; Verilator 5.032 rejects it too, iverilog accepts it | **design finding** (LRM-illegal dead code), not a shell bug; Carcilator agrees with Verilator (docs/ref/carcilator-findings.md O2, repro `tools/oss/repro/dead_branch_zero_width_select.sv`). Worked around by configuring one interface of two ports |
| 2 | the RX completion arrived but the TX completion never did | the CMAC stub returned no TX timestamp; the design's TX completion waits for the MAC's `ptp_ts` with `PTP_TS_ENABLE = 1` (first stub version: tag and valid tied 0) | **stub bug** (mine): the stub now returns the frame's tag and a timestamp |
| 3 | MSI-X table placement | the shell's BIR parsing fix of `docs/ref/oss-verilog-pcie.md` (item 1): the IP's `PF0_MSIX_CAP_TABLE_BIR = BAR_1:0` was read as BIR 10 before the fix | covered there (the host program checks BIR 0 / offset 0x10000) |
| 4 | `RX checksum 0xd6cd, want 0x2932` | **host-program bug** (mine): the design's test asserts `rx_checksum == ~scapy.checksum(data[14:]) & 0xffff`; scapy's `checksum()` is already the complement, so the expectation is the ones' complement sum (0xd6cd), which the design returned | fixed in `oss_corundum.rs` |

The 4-state run needed `--legacy-star-init --comb-nba-blocking` as the verilog-pcie runs (the same `lib/pcie` and `queue_manager` style RTL).
Not covered: the CMAC / GTY / board clocking (stubbed or outside `fpga_core`), PTP behaviour, RX RSS / queue map beyond queue 0, several packets,
interrupts beyond the first EQ event, the DDR / HBM variants, `fpga_25g` and the other boards.
