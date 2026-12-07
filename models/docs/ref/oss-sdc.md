# mczerski/SD-card-controller (OpenCores WISHBONE SD Card Controller) against the SD card model

Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.

Script: `tools/oss/sdc.sh`, bench `tools/oss/rtl/tb_sdc.sv`. Nothing cloned is committed (clone `/mnt/bulk/carc-scratch-models/oss3/sdc`,
`https://github.com/mczerski/SD-card-controller` at `7a5dfa89744e77840dada990ebf7397a1dbe261d`, LGPL-2.1).

**Result: PASS** (`OSS sdc: PASS`): SD bus mode, SDHC card model: CMD0, CMD8, ACMD41, CMD2, CMD3, CMD7 at 400 kHz, then at 25 MHz a 1-bit block write + read (CMD24 / CMD17), ACMD6 to 4 bit and the
controller's bus-width bit, a 4-bit block, CMD23 + CMD25 / CMD18 of 4 blocks and the first block again (7 blocks compared word for word, DMA through the controller's WISHBONE master into a bench memory).
The checker reports `SD-T6` and `SD-X2` only (design findings below). Two negative runs of the same binary (`+STALE_CLKS=0`, `+MEM_WAIT=0`) must fail, and do.

## Design, inspection, what runs

`rtl/verilog/*.v` (the design's `sd_defines.h` included) unmodified; `bench/`, `sim/`, `sw/`, `syn/` are not run. The driver is the design's own example software (`sw/example/src/ocsdc.c`: soft reset,
clock divider, command and argument registers, command / data interrupt status polling, block size / count and DMA address registers) ported to WISHBONE tasks. `sd_clk_i_pad` is the input clock of the
clock divider (not a loop-back of the SD clock pad), the host outputs reach the card 8 ns after the SD clock edge (time contract of docs/ref/sd/README.md).

## Findings

* **Model bug, FIXED: no NAC gap between the blocks of a multiple block read.** The card model counted the NAC gap while the previous block was still being sent, so the next block's start bit
  followed the end bit directly, against SD-PM Figure 4-17 (NAC cycles between the blocks). The controller (which waits for the start bit with a registered DAT0 sample) then lost the first nibble of
  every block after the first (`CMD18` data status CCRCE, second block shifted by one nibble). `crates/periph/src/sd/card.rs` counts the gap once the block is out; new test
  `crates/periph/tests/sd_block_gap.rs` (it fails without the fix: the start bits of two blocks are 1042 clocks apart instead of 1042 + NAC).
* **Design: a command written within one SD clock of the previous command's completion completes at once with the previous response** (the serial host's `finish_o` is still set when the command master
  enters EXECUTE): CMD8 and CMD55 never reached the card, their "responses" were the previous ones. Software of the design's own speed (microseconds between commands at 400 kHz) does not hit it; the
  bench waits 4 SD clocks after every completion (`+STALE_CLKS=0` shows the failure).
* **Design: the first word of a block written to the card is lost when the DMA slave acknowledges at once** (`+MEM_WAIT=0`): the controller's transmit FIFO leaves reset two WISHBONE clocks after `en_tx`
  rises, a write issued before that increments no pointer, so word 1 overwrites word 0 (the first word on the wire was word 1). With three wait states per beat (default) no word is lost.
* **`SD-T6` FreqOd (15 times, design):** after reset the SD clock runs at wb_clk / 2 (50 MHz) until the driver writes the divider, i.e. during the card identification phase (limit 400 kHz).
* **`SD-X2` DatLanes (design):** the controller has one output enable for DAT3..DAT0 and drives all four lines in 1-bit mode (DAT1 / DAT2 driven high); SD-PM 4.4.1 leaves them released.

`+PERIPH_PER_RULE` is used for the rule listing; `+SDC_DEBUG`, `+SDC_TRACE_FROM/TO` (bit level SD bus) and `+SDC_WBTRACE` (DMA cycles) are the bench's debug traces.
