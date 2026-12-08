<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# Agilex 5 / Agilex 7 M-Series EMIF user-port shells (crate `agilex-emif`)

Sources: Agilex 5 EMIF IP UG-817467 (Tables 10-14, 29, 37-46, 234-237), Agilex 7 M-Series EMIF IP UG-772538 (2024.04.01, Tables 26-35). Rules: `docs/ref/agilexemif/rules.md`.

## Shape

* `front::Front`: the 256-bit AXI4 slave (32-byte beats). One internal read stream (responses in address-accept order, which satisfies AXI4 same-ID ordering), posted writes
  (B after the last beat is handed to the controller), M-Series exclusive monitors (one per ID), reserved burst types answered SLVERR without a memory access.
* `back::{Backend, MemBack, Ddr4Back, Ddr5Back}`: 32-byte beat in, 32-byte beat out. `Ddr4Back` drives the MIG native interface of `ddr4-mig` (a beat is one half of the 64-byte
  word, the byte mask carries the strobes). `Ddr5Back` drives `ddr5-mc` with x16 devices (one BL16 burst = one beat): partial strobes are a read-modify-write, a refused request
  is retried, read responses are released in issue order.
* `chk::Monitor`: the port monitor with its own shadow (bytes with the values a masked / refused write would have left, outstanding bursts, exclusive monitors); a data mismatch
  is attributed by the hypothesis it fits (same-ID reorder, FIXED / WRAP executed as INCR) and otherwise by what the lane's possible corruptions were.
* `fault`: 16 shell faults (`Fault`) and 10 master faults (`MFault`), each caught by exactly its rule (`tests/faults.rs`, and in the Carcilator runs).

## Family differences (the guides)

| | Agilex 5 | Agilex 7 M-Series |
|---|---|---|
| burst types | guide silent (AXI4: FIXED / INCR / WRAP, 'b11 reserved, defined here) | 'b00 FIXED not supported (reserved), 'b01 INCR, 'b10 WRAP, 'b11 reserved |
| size | up to the bus width | awsize / arsize = 5 on the 256-bit port |
| alignment, narrow reads | Table 13 (32n), Table 12 (narrow reads per configuration) | not stated |
| lock | not stated (ignored) | exclusive access, EXOKAY |
| qos, user | not stated | qos 0..3, awuser[13:2] and aruser[13:1] driven 0 |
| ID | 7 bits (6 on the secondary controller) | not stated (8 here) |
| clocks / reset | s0_axi4_clock_out (SYNC) / clock_in (ASYNC), s0_axi4_reset_n = calibration complete | usr_clk, usr_async_clk, usr_rst_n |
| DDR5 | two channels (s0, s1; mem_0, mem_1) | one channel |

Guide inconsistencies kept as written: M-Series Table 31 prints `s0_axi4_aruser` as `inout` (the shell follows the table); `arlen` is "0 and 128 255" (awlen's 0..255 is followed);
`s0_axi4_awlock` is called a 2-bit signal with values 'b0 / 'b1.

## Not modelled (see docs/ref/agilexemif/wip/STATE.md)

x32 DDR4 channel (ddr4-dfi has 8 or 9 lanes: the channel is x64), lockstep, ECC (the guides' mailbox ECC error buffer and x32+ECC, not the SECDED(72,64) of ddr4-mig), the AXI4-Lite
IOSSM sideband, DRAM pins for DDR5 (the device model is behind the DFI), LPDDR4 / LPDDR5, in-line ECC, HPS EMIF.
