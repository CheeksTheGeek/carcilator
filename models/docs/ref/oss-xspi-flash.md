# ZipCPU/qspiflash `spixpress` (open SPI-flash controller) against the xSPI NOR flash model

Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.

Script: `tools/oss/xspi_flash.sh`, bench `tools/oss/rtl/tb_spixpress.sv`. Nothing cloned is committed (clone `/mnt/bulk/carc-scratch-models/oss/qspiflash`,
`https://github.com/ZipCPU/qspiflash` at `f0a3d2ac4c0e2d4bd2a7847bc0df24bb3a7c11ad`, LGPL-3.0).

**Result: PASS** (`OSS xspi_flash: PASS`), two runs of one bench: with CS# and SCK edge aligned the functional test passes and the xSPI checker reports one rule,
**XSPI-S4** (tCSHCKH), 6 times (finding below); with CS# delayed by 14.5 ns relative to SCK (`+CSDELAY=14500`) the same test passes with 0 violations.

## Design, inspection, what runs

The repository holds four controllers (`wbqspiflash`, `qflexpress`, `dualflexpress`, `spixpress`) and Verilator / C++ benches (`Makefile`, `rtl/Makefile`,
`bench/cpp/Makefile`: Verilator builds of each core and a `flashsim.cpp` flash model; none of it is run here). `spixpress.v` was chosen because it is the one that
speaks only what JESD251D Table 3 requires of a 1S-1S-1S xSPI target: it reads with the **03h Read Zero Latency** command and a 24-bit address (its header: "it uses the
8'h03 read command from the flash, and so it cannot be used with a clock speed any greater than 50MHz", the 50 MHz of Table 3) and, through its control port, sends
arbitrary single bytes. `qflexpress` / `dualflexpress` use quad / dual I/O reads with mode bits and dummy cycles that JESD251 does not define (they would exercise the
legacy W25Q model of `crates/periph`, not this family); `wbqspiflash` likewise. Only `rtl/spixpress.v` is compiled (unmodified) under Carcilator.

The core is a WISHBONE slave: a memory read sends `{03h, address}` and shifts 32 bits back (`OPT_PIPE` keeps the transaction open for sequential words); the control
port sends one byte per write (bit 8 releases CS#). The SCK output of the design is a registered clock ENABLE: the pin is the clock gated by it through an ODDR (the design's
own comment: "SCK is delayed by one clock from our request"; the author's bench `spixpress_tb.cpp` evaluates the flash model with SCK rising on the second tick after the
request). The bench models the ODDR the same way (first SCK rising edge samples the first command bit), and adds a 4 ns output delay on MOSI because the design changes MOSI on the
clock edge that raises SCK (tIH 0 otherwise): setup 16 ns, hold 4 ns at the 50 MHz clock. The flash is `XspiDevice` in its power-up 1S-1S-1S mode (IO0 = MOSI, IO1 = MISO), the checker
is `XspiMonitor` (grade xSPI400, boot mode 1S).

## Checks

* JEDEC ID `EF 40 14` through the control port (9Fh);
* WREN, 64 KB sector erase (D8h, 24-bit address), status polling (05h) until WIP clears, the sector reads `FFFFFFFF` through the memory port (03h);
* WREN, page program of 16 bytes (02h), read back as single words and as a pipelined burst of 8 words (erased words on both sides of the data);
* a second program over programmed bytes ANDs (NOR semantics), another erase restores `FFFFFFFF`;
* the checker on the bus: only XSPI-S4 is accepted in the edge-aligned run, nothing in the delayed run (the script fails on any other rule).

## Findings

* **XSPI-S4 `CsHCkH` (design pin alignment, 6 times, one per memory read).** At the end of a memory read the design raises CS# on the same clock edge on which its last SCK
  pulse rises (the SCK ODDR is one clock behind the CS# register), so the checker sees SCK rising 0 ps after CS# rose, against tCSHCKH = 4 ns (JESD251D Table 25); a CS# rise inside the
  SCK HIGH pulse is also outside tCKLCSH (XSPI-S3 / K5), which is why the delayed-CS# run needs 14.5 ns (more than half a 50 MHz clock plus tCKLCSH). Data is intact (the flash ignores the
  clock after CS# rises) and with an output delay on CS# of that size there is no violation. Whether a real board shows it depends on the IOB / package skew between the CS# and SCK paths,
  which a pin-level bench cannot know; the cfg-port transactions do not end with a clock pulse and are clean.
* **Checker bug found and fixed by this run:** XSPI-K4 (clock duty-cycle distortion) measured the cycle across the clock stops between control-port bytes (SCK stopped LOW for 110 ns with
  CS# held), reporting 32 false violations. JESD251D 5.3 allows CK to stop LOW; the rule now ignores a cycle whose LOW pulse exceeds twice the grade's tPERIOD (defined here,
  `crates/xspi/tests/rules.rs::a_stopped_clock_is_not_a_distorted_cycle`).
* No change to the device model was needed.
