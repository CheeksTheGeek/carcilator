# alexforencich/verilog-uart against the periph UART link model

Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.

Script: `tools/oss/vuart.sh`, bench `tools/oss/rtl/tb_vuart.sv`. Nothing cloned is committed (clone `/mnt/bulk/carc-scratch-models/oss3/vuart`,
`https://github.com/alexforencich/verilog-uart` at `1b867e53af738e4a8bc7c839ca2f1c07f40382dc`, MIT).

**Result: PASS** (`OSS vuart: PASS`): 200 bytes per run through `rtl/uart.v` at 625 kBaud (100 MHz clock, `prescale` 20), run twice (nominal and a
+2 % stimulus baud error); scoreboard clean, 0 checker violations on either line, 0 frame / overrun errors.

## Design, inspection, what runs

`rtl/uart.v` = `uart_rx.v` + `uart_tx.v` (8N1, AXI-Stream on both sides, `prescale` bit time = prescale x 8 clocks). Only those three files are
compiled; the design is unmodified and nothing else of the repository is run (the Makefile / cocotb tests are not used).

The design has no FIFO and no echo of its own, so the bench loops `m_axis` into `s_axis` through a 16-entry bench FIFO (what the reference
`uart_loop_fifo.sv` of the periph gate does); `rx_frame_error` and `rx_overrun_error` are counted into the link model's error input. The UART
link model (`periph_uart_link`) transmits 200 random bytes with random gaps and checks that the same 200 bytes come back in order; a
`periph_uart_mon` watches the stimulus line and a second one the DUT's `txd` (framing, stop time, bit time, idle level).

## Checks

* scoreboard: 200 sent = 200 received, in order (both runs);
* UART line checker on `txd` of the design: 0 violations; on the stimulus: 0;
* the design's own error flags stay 0 (also with +2 % baud error, inside the receiver's mid-bit sampling margin).

Negative controls (the same binary, plusargs only): `+UART_FAULT=stop` (a low stop bit) is reported by the stimulus-line monitor as
`UART-R1 StopBit` / `UART-R4 StopTime` (its own rule IDs); `+UART_FAULT=break` makes the scoreboard fail (it expects the corrupted byte to be dropped).

## Findings

* Design behaviour, not a bug: on a frame error (low stop bit, break) `uart_rx` still presents the received byte on `m_axis` and raises
  `rx_frame_error` for a cycle; it does not drop the byte. The `+UART_FAULT=break` negative control therefore ends in a scoreboard
  mismatch (2 characters wrong, 3 frame errors counted): the user logic is expected to qualify the byte with the error flag. No rule of the
  periph catalogue is about what a receiver delivers after a frame error (UART-R1 / R4 are properties of the line), so no rule ID applies.
* Nothing in the model needed a change.
