# maswx/xdma_uart (open XDMA RTL design) on the xdma shell

Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.

Design (4b): an open XDMA RTL design. Script: `tools/oss/xdma_uart.sh`. Nothing cloned is committed
(`/mnt/bulk/carc-scratch-models/oss/xdma_uart`, `https://github.com/maswx/xdma_uart` at `957edcab5d48fdf972bf3c53af7733d9052ff920`).

**Result: PASS** (`OSS xdma-uart: PASS`; host program `xdma_uart`, 8 checks, `CHK-TL: PASS, 0 violations in 151583 cycles`).

## Search (GitHub, 2026-12-01)

`gh search repos` / `gh search code` for `xdma`, `xdma_0`, `m_axis_h2c_tvalid`, `s_axis_c2h_0_tvalid`, `xdma_0_i` in Verilog / SystemVerilog:

| repository | what it is | verdict |
|---|---|---|
| `WangXuan95/Xilinx-FPGA-PCIe-XDMA-Tutorial` (874 stars) | zipped IP-integrator projects | no RTL to run |
| `rsarwar87/xdma_dsc_byp_cltr` | VHDL descriptor-bypass controller | VHDL (Carcilator takes Verilog / SystemVerilog) |
| `mwrnd/innova2_*`, `FPGANinjas/nitefury_*`, `trustcoinmining/FMx-PG195-PCIe-DMA`, `isi-usc-edu/alex`, `yhqiu16/NVMeCHA`, `mcrl/NVMe`, `jtl06/pnvme`, `CMU-SAFARI/DRAM-Bender` | block designs, exported IP output products (`xdma_0_stub.v`, `sim/xdma_0.v`), or designs that need a DDR4 controller / NVMe IP too | IPI or vendor output products, or too much generated IP besides the XDMA |
| `chenxun233/FPGA_PCIe_simple` | `src_verilog/fpga_top.sv` around a 7-series (`pcie2`) XDMA 4.1 and ILA | 7-series XDMA, not the UltraScale+ block of our shell |
| **`maswx/xdma_uart`** | **one Verilog file** (`fpga/rtl/xdma_uart.v`): an UltraScale+ `xdma_0` (Gen3 x16, AXI4-Lite master only) whose AXI4-Lite master drives an `axi_uartlite_0` whose `tx` is wired to its own `rx` | **chosen**: plain RTL, XDMA as the only host path, the IP configuration is in `fpga/ip/ip_xdma.tcl` |

No license file in the repository (it is public; nothing of it is committed here).

## Inspection and what is unmodified

Read: `fpga/rtl/xdma_uart.v`, `fpga/ip/ip_xdma.tcl`, `fpga/ip/ip_uart.tcl`; the Makefile and `fpga/tcl/*` (a Vivado flow) are **not run**. The design is
unmodified. `tools/oss/cfg/xdma_uart.json` is the design's `ip_xdma.tcl` (all 11 properties equal, `tools/oss/tcl_cfg_check.py`; the AXI data width 512 is
derived from the instance's `m_axi_rdata [511:0]`), and the shell has exactly the 68 ports the instance connects, none left open
(`tools/oss/ip_ports_check.py`). The shell generator learned `cfg_mgmt_if false` (the design's setting: PG195 drops the `cfg_mgmt_*` ports).

The only generated IP besides the XDMA is the AXI UART Lite: `tools/oss/rtl/standins/oss_uartlite.sv` (our own; registers as the Linux driver
`uartlite.c` defines them: RX 0x0, TX 0x4, STAT 0x8, CTRL 0xC; 16-byte FIFOs, 115200 baud at 250 MHz, level interrupt). **The text of PG142 could not
be retrieved** (docs.amd.com search did not return it), so every behaviour beyond those register definitions is marked [I] in the file header.

## What runs

`crates/xdma-carc/src/oss_xdma_uart.rs`: the Linux UART driver the design's readme says is still missing (it only has the FPGA side): STAT after reset, FIFO reset,
six bytes through the TX FIFO over the XDMA AXI4-Lite BAR and back from the RX FIFO (serial loopback, 2170 clocks per bit), STAT after the transfer,
then an interrupt driven byte: UART `interrupt` -> `usr_irq_req` -> XDMA user interrupt 0 -> MSI, `user_int_request` read back, the ISR masks the
interrupt and clears the source, `user_int_request` returns 0.

## Failures

None in the shell. The design has no interrupt-clear path in hardware beyond the UART's own (as the IP defines); the program does the ISR's part.
