<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# qdma-carc

The `qdma` (QDMA Subsystem for PCI Express, PG302)-shaped queue DMA subsystem (`docs/design/qdma-shell.md`) as a Carcilator foreign module,
`qdma_carc::QdmaCore`: the queue engines on `pcie4_carc::core::Core`'s CQ/CC/RQ/RC interfaces with the IP's Vivado port names. Like
`xdma-carc` it is not a member of the workspace: `Cargo.toml` is generated from `Cargo.toml.in` (and `.gitignore`d) by `tools/qdma/test.sh` /
`tools/qdma/build.sh`.

* Engines (simulator independent, transaction level): `src/ctx.rs` the context bit vectors with PG302's field positions, `src/dev.rs` `Qdma` (CSR
  file, indirect context interface, FMAP, PF / VF queue registers, MSI-X tables, mailbox, pre-FLR / FLR), `src/engine.rs` (descriptor engine, MM,
  H2C / C2H stream, completion engine, interrupts, bypass, credits), `src/env.rs` the `Host` / `User` boundary and the user-interface values,
  `src/driver.rs` the register sequences of the Linux driver.
* Shell: `src/task.rs` runs the engines as a lock-step task so a host read can take many cycles, `src/shell.rs` + `src/shell/tick.rs` `QdmaDev`
  (`tick(&UserIn) -> UserOut` per `axi_aclk` edge: CQ routing by BAR and function, CC, requester `src/req.rs`, AXI master `src/axi.rs`, streams,
  completions, bypass, interrupts, FLR), `src/ports.rs` the user port values, `src/foreign.rs` the Carcilator port mapping, `src/cfg.rs` the IP
  configuration parameters.
* Host programs (`+PCIE4_HOST=qdma_regs|qdma_mm|qdma_st|qdma_st_aggr|qdma_byp|qdma_byp_st|qdma_sriov`): `src/programs.rs`, `src/programs_sriov.rs`.
* Tests: `tools/qdma/test.sh` (`tests/queues.rs` engines against memory models, `tests/shell.rs` the shell through the real endpoint core with a
  Rust user model, composed and fast path); Carcilator `tools/qdma/run_all.sh`; guest `tools/qdma/run_guest.sh` (AMD's unmodified driver).
* Shell generator `tools/qdma/gen_shell.py`, testbench `tools/qdma/gen_tb.py`, user designs `rtl/qdma_ref/`.
