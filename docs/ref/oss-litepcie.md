# enjoy-digital/litepcie, UltraScale+ standalone core on the pcie4 shell

Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.

Script: `tools/oss/litepcie.sh`. Nothing cloned or generated is committed (clone `/mnt/bulk/carc-scratch-models/oss/litepcie`, venv
`/mnt/bulk/carc-scratch-models/oss/venv` made with `uv`, generated Verilog under `/mnt/bulk/carc-scratch-models/oss/out/litepcie`).

**Result: PASS** (`OSS litepcie: PASS`; 21 host-program checks, CHK-TL 0 violations; 157 endpoint reads, 152 endpoint writes, 19 MSIs).
Run time about one minute including the Carcilator build.

## Pin, flavour, inspection

| item | value |
|---|---|
| repository | `https://github.com/enjoy-digital/litepcie` at `2d7377ad52eac5a0f17871f23d98e08a7cad3faf` (package 2026.08) |
| generator | `litepcie.gen` (`litepcie_gen`), run with the Python of the venv (litex `cb7527b6`, migen `e19524c9`: the pins of `tools/litedram/setup.sh`) |
| flavour | **UltraScale+** (`USPPCIEPHY` -> `pcie4_uscale_plus`, instance name `pcie_usp`), Gen3 x4, 128-bit AXI4-Stream, 250 MHz, `xcu250` |
| config | `tools/oss/cfg/litepcie_usp.yml` (= litepcie's `examples/kcu105.yml`, the repository's UltraScale example, moved to `USPPCIEPHY`; the examples cover only 7-series and UltraScale); 1 DMA channel (reader + writer, loopback, monitor), MMAP master window at BAR0 + 0x20000, MMAP slave, 16 MSI sources; `clk_external: False` (sys clock = PCIe user clock, so no MMCM) |

Inspected before running: `litepcie/gen.py` (the generator's builder; it only writes Verilog + CSR headers, `compile_gateware=False`),
`litepcie/phy/usppciephy.py` (the IP instance and its Vivado Tcl, read to write `tools/oss/cfg/litepcie_usp.json`: the IP's defaults are
the generated Tcl's), `litepcie/software/kernel/main.c` + `config.h` (the driver's DMA table protocol, reproduced by the host program). The
generated `litepcie_core.v` instantiates only two vendor primitives: `IBUFDS_GTE4` (the stand-in of `tools/oss/rtl/ibufds_gte4.v`) and
`FDPE` (its reset synchronisers; `tools/oss/rtl/fdpe.v`, our behavioural stand-in written from the primitive's ports). No vendor
simulation model or encrypted IP. The core's `pcie_usp` instance is the generated shell; everything else is the generated core unmodified.

## What runs

`tools/oss/rtl/tb_litepcie.sv` provides board pins, a 1 KB AXI-Lite RAM on the MMAP master, idle DMA streams (the core's own loopback is
used) and the user interrupt lines. Host program `litepcie_usp` (`crates/pcie4-carc/src/oss_litepcie.rs`) follows the Linux driver:

1. enumeration: IDs 10ee:9034, BAR0 256 KB, MSI enabled by the host;
2. PHY CSRs: `link_status` (link up, 0x20ad: Gen3 x4 L0), `bus_master_enable`, `msi_enable`, max request / payload size;
3. `ctrl_scratch` write/read, then 8 words through the MMAP window to the testbench RAM and back;
4. DMA loopback: reader and writer tables of 4 host buffers of 4 KB (`litepcie_dma_{reader,writer}_start`: flush, loop_prog_n 0, per
   entry length|flags / address LSB / address MSB, loop_prog_n 1, enable), loopback on, wait for 2 laps of the writer table, disable; each writer
   buffer must equal the reader buffer of the same index, byte for byte (all four do);
5. MSI: the DMA interrupts raise MSIs (18 seen, data 0x4000), then user interrupt line 2 (MSI source 18) raised from the testbench raises one more.

## Failures

None in the shell or the design. The generator's `--header-dir` must exist (it fails with `FileNotFoundError: hdr/csr.h` otherwise: a
generator nit, the script creates it). `--legacy-star-init` is passed to Carcilator as for verilog-pcie (docs/ref/oss-verilog-pcie.md);
whether the generated core also needs it was not tested.

The design ties `cfg_fc_sel` and `cfg_mgmt_*` to 0, so the shell paths fixed for verilog-pcie (transmit credits, config reads) are not
exercised here. Only this config was run; the 7-series (`S7PCIEPHY`) and UltraScale (`USPCIEPHY`, `pcie3_ultrascale`) flavours have no shell here.
