<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# qdma-carc

The queue DMA engines of the `qdma` (QDMA Subsystem for PCI Express, PG302)-shaped shell (`docs/design/qdma-shell.md`), simulator independent.

* `src/ctx.rs`: the context bit vectors with PG302's field positions. `src/dev.rs`: `Qdma` (CSR file, indirect context interface, FMAP, PF / VF
  queue registers, MSI-X tables, mailbox, FLR). `src/engine.rs`: the engines (descriptor engine, MM, H2C / C2H stream, completion engine,
  interrupts, bypass, credits). `src/env.rs`: the `Host` / `User` boundary and the user-interface values. `src/driver.rs`: the register
  sequences of the Linux driver.
* Tests: `cargo test -p qdma-carc` (`tests/queues.rs`: a driver-style host program against memory models).
* Not yet: the Carcilator foreign module over `pcie4_carc::core::Core` and the multi-function / SR-IOV PCIe core it needs (design doc Q2, Q3).
