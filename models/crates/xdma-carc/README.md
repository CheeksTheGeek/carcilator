<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# xdma-carc

The `xdma` (DMA/Bridge Subsystem for PCI Express, PG195)-shaped shell core (`docs/design/xdma-shell.md`) as a Carcilator foreign
module, `xdma_carc::XdmaCore`: our DMA engine (`dev.rs`, `engine.rs`, `req.rs`) on `pcie4_carc::core::Core`'s CQ/CC/RQ/RC interfaces,
with the IP's user ports (AXI4 master, AXI4-Lite master and slave, AXI4-Stream, `usr_irq_*`) in `io.rs` / `mm.rs` / `lib.rs`.

* `src/dev.rs`: `Xdma::tick(&UserIn) -> UserOut`, one call per `axi_aclk` edge, no simulator dependency; register file; BAR routing;
  interrupts. `src/engine.rs`: one channel (H2C/C2H, MM/ST). `src/req.rs`: host reads/writes over RQ/RC.
* `src/programs.rs`: host programs (`+PCIE4_HOST=xdma_regs|xdma_mm|xdma_st|xdma_irq|xdma_poll|xdma_dsc_mm|xdma_dsc_st|xdma_bridge|xdma_multi|xdma_perf|xdma_mgmt|xdma_noninc`) written the way the Linux driver drives the IP.
* Shell: `tools/xdma/gen_shell.py`; testbench: `tools/xdma/gen_tb.py`; user design `rtl/xdma_ref/xdma_user.sv`; build
  `tools/xdma/build.sh`; Carcilator runs `tools/xdma/run_all.sh`; Rust-level tests `tools/xdma/test.sh`; guest `tools/xdma/run_guest.sh`.

* `src/bridge.rs` (AXI Bridge functional mode), `src/dsc_programs.rs`, `src/bridge_programs.rs`, `src/misc_programs.rs`: descriptor bypass, bridge and
  the multi-channel / perf / cfg_mgmt / non_inc host programs. Tests: `tools/xdma/test.sh` (model in `tests/model`, incl. `bridge.rs`).
