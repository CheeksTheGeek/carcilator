# ZipCPU/sdspi (SPI-mode SD host) against the SD card model

Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.

Script: `tools/oss/sdspi.sh`, bench `tools/oss/rtl/tb_sdspi.sv`. Nothing cloned is committed (clone `/mnt/bulk/carc-scratch-models/oss3/sdspi`,
`https://github.com/ZipCPU/sdspi` at `a7403ac9d99251c560f997a34aea14d6fa719e03`, GPL-3.0).

**Result: PASS** (`OSS sdspi: PASS`): CMD0, CMD8, ACMD41 (3 iterations), CMD58 (OCR `c0ff8000`), then 8 single-block writes (CMD24) and 8 reads
(CMD17) of 512 bytes at 25 MHz, every sector compared word for word with what was written (SDHC card, SPI mode). One checker rule fires, 15 times: SD-T8
(finding below).

## Design, inspection, what runs

The repository holds three controllers (SPI mode `rtl/spi`, SD-bus mode `rtl/sdio`, eMMC); this run uses the SPI one (`sdspi.v`, `llsdspi.v`,
`spicmd.v`, `spirxdata.v`, `spitxdata.v`; WISHBONE slave with a command / data register pair and two 128-word FIFOs). Only those five files are
compiled; `bench/`, `sw/` and `formal/` are not run, the design is unmodified. `sw/sdspidrv.c` (the project's C driver) was read: the bench ports its init
and sector read / write sequences to WISHBONE tasks (SETAUX at 400 kHz, CMD0 with REMOVED|CLEARERR, CMD8 with `0x1a5`, ACMD41 with HCS, CMD58, then the
512-byte sector with the 25 MHz divider). The SD card model runs SPI mode on the same pins (CMD = DI = MOSI, DAT0 = DO = MISO, DAT3 = CS_n) with the protocol
checker `periph_sd_mon`. The design drives its pins at the clock edge; the bench adds the 8 ns host output delay of the card model's time contract
(`docs/ref/sd/README.md`, "Clock edges") to MOSI and CS_n.

Card detect: the design debounces `i_card_detect` over 1024 clocks and reports `PRESENTN` until then, so the bench waits 1200 clocks (the driver does the
same by polling).

## Checks

* every sector written reads back identical (8 of 8, in reverse order, FIFO contents compared word by word);
* CMD8 echo pattern, OCR busy bit set after ACMD41, the write data-response token `x05` after every CMD24;
* the SD checker on the bus: only SD-T8 (the run script fails on any other rule ID).

## Findings

* **SD-T8 `Clk8` (design, 15 times: after each of the 8 write data responses and 7 of the 8 reads).** `sdspi` stops SCK as soon as a data block / CRC
  status token transaction ends; SD-PM 4.5 asks the host to keep the clock running for 8 cycles after the end bit of a response, the last data block or
  the CRC status token (the card needs them to finish its internal work). The rule is judged when the clock restarts, so the very last transaction of the
  run, after which no clock ever follows, cannot be flagged: 16 transactions, 15 reports. It does not break this card model (data is intact), but a real
  card that needs the trailing clocks would stall; the next command's clocks cover it in practice.
* No model change was needed.
