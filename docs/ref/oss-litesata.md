<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# LiteSATA (enjoy-digital/litesata) against the Serial ATA models

Script: `tools/oss/litesata.sh` (prints `OSS litesata: PASS|FAIL`). Clone: `/mnt/bulk/carc-scratch-models/oss/litesata`, pinned at
`238b95db5fad5a6542b44d18061588545dd40536` (24 Nov 2026, BSD-2-Clause). The design is **unmodified**; the script checks `git status` of the clone.

## What was read first (build files)

* `setup.py`: Python package, `install_requires = ["pyyaml", "litex"]`, no build step.
* `test/Makefile`: only the `examples` target (core generation); the unit tests are pytest modules under `test/`.
* `litesata/gen.py`: the standalone core generator; its PHYs are Xilinx GTP / GTX / GTH / GTY and Lattice ECP5 transceivers.
* `bench/*.py` and `test/test_bench.py`: hardware benches of boards (`litex_boards`), not a simulation.
* `test/model/crc.c`, `scrambler.c`: C models adapted from the specification (Appendix A of Serial ATA).

## What the script runs

1. `uv venv` outside the repository with LiteX at the pinned commit `9feb39a841f1978a68fe0a26fbdd0f799b3a1cb6`, migen 0.10.0 (the PyPI release of LiteX of 2024 and the m-labs
   migen master fail the project's tests: 8 and 17 failures respectively, the combination above passes), `pyyaml`, `pytest`, `liteiclink`, `litex-boards`.
2. The project's **own tests, unmodified**: `pytest test --ignore=test/test_bench.py` (Migen simulation of the Link layer, scrambler, CRC, CONTP, the command layer, IDENTIFY, DMA
   engines, BIST, mirroring / striping, the PHY control and the ECP5 OOB checker, and the standalone core generator): **50 passed, 37 subtests passed**.
3. A differential of its C reference models against `crates/sata/src/code.rs` (`crates/sata/examples/oss_vectors.rs`): the CRC of 40 random Dword sequences (1 to 520 Dwords,
   seeded) and the whole 65 535 Dword scrambler sequence are **identical**.

## What was not done (stated)

LiteSATA is a SATA *host* whose PHY boundary is a vendor transceiver (GTX / GTH / GTY / ECP5 DCU: OOB, 8b/10b, clock recovery inside the hard macro). Its link, transport and command layers
therefore cannot be put at the 10-bit pins of the Carcilator testbench (`rtl/sata_ref/tb_sata.sv`) without a PHY shim that provides the transceiver side (OOB, speed negotiation, the 32-bit
data path with K flags, the clock domains `sata_tx` / `sata_rx`), and the generated standalone core instantiates the vendor primitives. No such shim was written, so **LiteSATA's RTL has not
been run against the Rust device model or the SV reference device**, and the checker has not been applied to LiteSATA's output. The result above is the open source design's own verification,
re-run unmodified, plus a cross-check of two numeric kernels (CRC, scrambler) against LiteSATA's C reference models (these are adapted from the same specification listing, Appendix A, so this is a transcription cross-check, not an independent derivation); it is not a conformance verdict on LiteSATA.
