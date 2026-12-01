# Xilinx/open-nic-shell (QDMA): what was checked, why it was not simulated

Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.

Design (4) of the open-source list: "a well-known open design using XDMA or QDMA with our shells". **Status: not simulated; the port
compatibility of its QDMA instantiation was checked** (`tools/oss/open_nic_qdma_ports.py`, no simulator). Nothing cloned is committed
(`/mnt/bulk/carc-scratch-models/oss/open-nic-shell`, shallow clone of `https://github.com/Xilinx/open-nic-shell`, main at
`940907fc99fc8d73dbea0028b3a23095a660a42a`).

## Why open-nic-shell

XDMA designs that are public are Vivado IP-integrator projects (block designs in zip/Tcl: `WangXuan95/Xilinx-FPGA-PCIe-XDMA-Tutorial` holds
only zipped IPI projects; `rsarwar87/xdma_dsc_byp_cltr` is VHDL, which Carcilator does not take; `mwrnd/innova2_xdma_demo` is IPI). The one
public RTL design that instantiates a DMA IP of the AMD family from plain Verilog is AMD's OpenNIC shell, around the **QDMA** IP
(`qdma_no_sriov`, `src/qdma_subsystem/qdma_subsystem_qdma_wrapper.v`: the only file that touches it).

## Result of the port check

`python3 -I tools/oss/open_nic_qdma_ports.py <clone> tools/qdma/samples/qdma_st512.json tools/qdma/samples/qdma_mm_st512_byp.json`
(the design's instance connects 152 ports; our shell is generated under the module name `qdma_no_sriov`):

| shell configuration | shell ports | ports the design connects that the shell lacks | shell inputs the design leaves open |
|---|---|---|---|
| `qdma_st512` (AXI-Stream with completion, no bypass) | 107 | **45** (`h2c_byp_*`, `c2h_byp_*` descriptor bypass) | 0 |
| `qdma_mm_st512_byp` (MM + ST, descriptor bypass) | 216 | 0 | 35 (the AXI-MM master and the MM bypass inputs: they would be tied 0, as an IP configured without MM) |

The design's configuration (`vivado_ip/qdma_no_sriov_au250.tcl`: `dma_intf_sel_qdma AXI_Stream_with_Completion`, `en_axi_mm_qdma false`,
`dsc_byp_mode Descriptor_bypass_and_internal`, 512-bit, X16 Gen3) is **ST-only with descriptor bypass**. `docs/ref/qdma_ports.md` has no such
variant (variants are `mm_st*`, `mm512`, `st512`, `mm_st*_byp`, `mm_st512_sriov`), so the shell generator cannot produce the port list of this
IP: **shell gap** (the table must be regenerated with `tools/qdma/ports.sh`, which runs Vivado, for an ST + descriptor-bypass template and
the generator's variant selection extended). Not done here.

## What else blocks a simulation

Beyond the QDMA boundary, `qdma_subsystem` instantiates generated Xilinx IP that a simulation without vendor models needs stand-ins for
(`vivado_ip/*.tcl`): an AXI4-Lite crossbar (`qdma_subsystem_axi_crossbar`, address map from the tcl), AXI4-Lite and AXI4-Stream clock
converters, a 57-bit ECC encoder (`qdma_subsystem_c2h_ecc`, 7 check bits fed to the QDMA's C2H control), a clock wizard, XPM FIFOs
(`xpm_fifo_sync`) and, for the full shell, the CMAC and GT blocks. The design's own simulation (`script/tb`) uses ModelSim with the exported
Vivado IP libraries. Writing those stand-ins and the SR-IOV-less QDMA host program is the remaining work; the first step is the shell gap above.
