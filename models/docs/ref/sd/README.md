<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# SD memory card: sources, registers and "defined here" choices

The `periph::sd` model (`crates/periph/src/sd/`) is written from the documents below. The rule catalogue is [rules.md](rules.md) and the command and
state tables are [commands.md](commands.md); both are generated from the code (`crates/periph/tests/sd_catalogue.rs`) and gated against it.
The PDFs are third-party documents kept outside git: text extracted with `pdftotext -layout` lives in `/mnt/ssd/carc-models-specs/sd/`.
Nothing of those documents is copied here beyond short cited quotes and the numbers of tables (command indices, field positions, timing limits).

## Sources

| Document | File | Used for |
|----------|------|----------|
| SanDisk Secure Digital Card Product Manual, **Version 1.9, document 80-13-00169, December 2003** ("SD-PM") | `SD_Card_Product_Manualv1.9.pdf` | everything: bus protocol (chapter 4), SPI protocol (chapter 5), registers (3.5), timing (Tables 3-7, 4-17, 5-5), time-outs (4.7.2, 5.1.9.2) |
| Microsoft "FAT: General Overview of On-Disk Format" (FAT specification) | `FAT_Specification.pdf` | the BPB layout, FAT12 / FAT16 / FAT32 selection by cluster count, directory entry format and the FAT32 FSInfo sector, for the generated test images (`periph::sd::fat`) |

**What the manual is.** It describes the SD card of the SD Physical Layer Specification versions 1.0 and 1.01: byte-addressed cards of at most 4 GB, a CSD
version 1.0 structure, ACMD41 without the HCS bit, no CMD8, no R7 response, no CMD6 switch function, 25 MHz maximum. The model implements that card
completely. The later features the task names (SDHC / SDXC block addressing and the CCS bit, CMD8 with its R7 response, CMD6 high speed, CMD23 set
block count) are **not in the manual**; they are implemented as an opt-in "layer 2.00" card (`CardCfg::v2`) from the generally known later
behaviour and every one of them is marked `ext` in [commands.md](commands.md) and "defined here" below. A v1.01 card answers CMD6, CMD8 and CMD23 as
illegal commands (they are reserved in the manual's tables).

## Registers (SD-PM 3.5)

| Register | Where | Model |
|----------|-------|-------|
| OCR (32 bit) | Table 3-8, Figure 3-8 | `00FF8000h` voltage window 2.7 - 3.6 V; bit 31 = 1 when the power-up routine is finished (the card is "busy" while it is 0); layer 2.00: bit 30 = CCS |
| CID (128 bit) | Table 3-9 | MID 03h, OID "SD", PNM "SD016", PRV 30h, PSN, MDT, CRC7 over bits 127:8 (bit 0 = 1) |
| CSD (128 bit) | Table 3-10 | version 1.0 structure: TAAC 1.5 ms, NSAC 0, TRAN_SPEED 25 MHz, CCC 1F5h, READ_BL_LEN = WRITE_BL_LEN = 9, READ_BL_PARTIAL = 1, C_SIZE / C_SIZE_MULT from the capacity, ERASE_BLK_EN = 1, SECTOR_SIZE, WP_GRP_SIZE, WP_GRP_ENABLE, R2W_FACTOR, COPY = 1, CRC7. The R2W_FACTOR slice is misprinted in the manual's table (`[1:16]`); bits 28:26 are used (the only free place between WP_GRP_ENABLE and WRITE_BL_LEN) |
| SCR (64 bit) | Table 3-23 | structure 1.0, SD_SPEC 1.01, DATA_STAT_AFTER_ERASE 0, SD_SECURITY 2, SD_BUS_WIDTHS 5 (1 and 4 bit) |
| Card status (32 bit) | Table 3-28 | `cmds::status`; error bits are cleared when sent (conditions B and C) |
| SD Status (512 bit) | Table 3-29 | DAT_BUS_WIDTH, SECURED_MODE, SD_CARD_TYPE, SIZE_OF_PROTECTED_AREA, the rest zero |
| RCA (16 bit) | 3.5.7 | 0000h after reset and CMD0; every CMD3 publishes a new non-zero RCA |

## "Defined here" choices

Protocol content the manual does not state, or states only as a figure:

* **Idle levels.** CMD and DAT have pull-up resistors (3.2, "RCMD / RDAT"): a line nobody drives reads 1. Z bits are released lines, P bits are driven 1.
* **Clock edges.** Both sides launch on the rising edge and sample on the rising edge (4.11.1: "clocked out with the rising edge of the host clock"). A bit
  that a side launches at rising edge k is sampled at k + 1. The host launches `th` after the edge (default 8 ns: inside tIH = 5 ns and tISU = 5 ns at
  40 ns), the card `tco` after it (default 3 ns, tODLY 0 to 14 ns). The checker measures setup, hold and output delay against the edge.
* **NCR, NAC, NWR counting.** The number of clocks between the end bit of the command and the start bit of the response (or data block) is the number of rising
  edges strictly between the two (Figure 4-13: end bit, two Z, P bits, start bit = NCR 2 or more). The card answers after `ncr` clocks (default 4), CMD2 and
  ACMD41 exactly NID = 5 (Table 4-17: min = max = 5). Read data starts `nac` (default 4) clocks after the response ended. The CRC status token starts two
  clocks after the data end bit (4.11.3). Busy (DAT0 low) starts in the clock after the CRC status end bit, and after the end bit of an R1b response.
* **Busy durations.** Programming one block, erase per block, write-protect commands take `CardCfg::prog_clks`, `erase_clks_per_block`, `wp_clks`
  clock edges (the card needs clock edges to finish, 4.5); the manual gives only the order of magnitude (R2W_FACTOR times the read access time).
* **Time-out limits.** 100 ms for reads and 250 ms for writes and erases (4.7.2, 5.1.9.2). A checker run may scale them (`CheckerCfg::read_timeout_ps`) so a
  hang does not cost 100 ms of simulated time; the scaled value is the test's choice, not the manual's.
* **Address errors at the command.** OUT_OF_RANGE and ADDRESS_ERROR (type ERX) are reported in the R1 of the command that caused them and the card stays
  in (or returns to) the transfer state; the manual lists them as X bits the host polls. A misaligned partial block in a multiple block read is detected
  where it starts (4.4.2): ADDRESS_ERROR, transmission stops, the card waits in the data state for CMD12.
* **Write block length.** The only valid write block length is 512 bytes (3.5.3 notes, 4.4.3): a write with another CMD16 length sets BLOCK_LEN_ERROR and is not
  accepted. The read block length may be 1 to 512 bytes (READ_BL_PARTIAL = 1); a block must not cross a 512-byte boundary.
* **CMD7.** The R1 is sent only by the card that is selected (Table 4-3); a card that is deselected by a CMD7 with another RCA stays silent. CMD7 of the
  addressed card in the transfer state is illegal (Table 4-11).
* **ACMD41.** An argument with no voltage window bit is an inquiry (the OCR is returned, no state change, no poll counted). A window that does not overlap
  the card's makes the card inactive and silent. The card reports busy for the first `init_polls` real polls (default 2).
* **Not implemented** (the manual lists them without a usable definition): CMD11, CMD42 lock/unlock (SDA optional, format not given), CMD56, the security
  commands ACMD18 / 25 / 26 / 38 / 43-49, the DSR (DSR_IMP = 0, CMD4 is accepted without effect), CMD30 returns the 32 protect bits of the groups from the address.
  Every one of them answers as an illegal command (SD bus: silence and ILLEGAL_COMMAND in the next response; SPI: R1 bit 2).
* **Write protection.** CMD28 / 29 set and clear the protect bit of the group of the address (group = (WP_GRP_SIZE + 1) * (SECTOR_SIZE + 1) blocks), CMD30 reads
  the bits of 32 groups from a group address; a write to or an erase of protected blocks sets WP_VIOLATION (write) or WP_ERASE_SKIP (erase leaves them intact);
  TMP_WRITE_PROTECT and PERM_WRITE_PROTECT of the CSD (CMD27) protect the whole card. The manual's footnote says the SanDisk card does not support CMD28 / 29 /
  30 ("not currently supported") while its CSD says WP_GRP_ENABLE = 1; the model supports them and `CardCfg::wp_groups = false` removes them.
* **SPI mode.** The R1 of CMD0 is 01h. Bytes are shifted MSB first, mode 0 timing: the card launches a bit after the rising edge and the host samples at the next
  rising edge. After power-up the card is in SD bus mode and enters SPI mode when CMD0 arrives with DAT3 (CS) low (5.1.1); CRC checking is off until CMD59,
  except CMD0 (always) and CMD8 (defined here). The card answers R1 after `spi_ncr` filler bytes (default 1). A data response token is `0x05` (accepted), `0x0B`
  (CRC), `0x0D` (write error): the three leading `x` bits are 0. Busy is 00h bytes on DO. Chip select rising releases DO; chip select falling while the card is
  still busy forces DO low again (5.1.4).
* **Error token** (read failure in SPI mode): bit 3 out of range, bit 2 ECC, bit 1 CC error, bit 0 error; the manual's Figure 5-10 shows the order top to bottom
  as Error, CC Error, Card ECC Failed, Out of Range, Card is Locked for bits 0 to 4. The model emits bit 3 (out of range, the address was bad) or bit 0.
* **Layer 2.00 extension (`CardCfg::v2`)**: CMD8 echoes the check pattern and the VHS bit (R7: R1 and the 32-bit argument in SPI mode); with `high_capacity` the
  OCR has CCS = 1, commands carry block addresses (CMD16 is ignored, the block length is fixed at 512), the CSD is the 22-bit C_SIZE structure of
  `Csd::high_capacity`; CMD6 (mode 0 check / mode 1 switch of function group 1: access mode default 0 / high speed 1) returns a 64-byte status block and
  raises the maximum clock to 50 MHz after a successful switch (the checker follows); CMD23 sets the block count of the next CMD18 / CMD25 (the multiple
  block transfer then needs no CMD12). SCR SD_SPEC = 1.

## Checker scope

`periph::sd::Checker` is a passive monitor on the bus pins (clock, CMD, DAT0-3, with the driver output-enable of the host and the card for the contention and
delay rules). It follows the traffic, so it knows which phase the bus is in: it tracks the card state with Table 4-11 and the R1 CURRENT_STATE fields. It
does not model the card's memory: payload content is not checked, only framing, CRCs, timing, state and status conformance.

* A command is "legal" for the response rules (SD-R8 / R9) when its row of Table 4-11 has an entry for the tracked state, the tracker is synchronised and, for
  addressed commands, the RCA matches (an RCA is known after the first R6). In the first commands after a power-up or when the tracker is not synchronised the
  response rules are not applied.
* SD-S1 needs a synchronised tracker; the tracker is synchronised by CMD0 (idle) and by every R1 that reports a CURRENT_STATE (it adopts the reported state
  when the previous command left it unknown, never silently overwrites a known one).
* The SD-T rules measure against the rising clock edge: the line change is attributed to the side that drives the line at that time (the output-enable inputs).

## Carcilator end-to-end runs

`crates/periph-carc/src/sd.rs` (`SdHost`, `SdCard`, `SdMonitor`), `rtl/periph_ref/tb_sd.sv` and `rtl/periph_ref/sd_host_ref.sv`, built by
`tools/periph/build.sh sd <name> <dir>` and gated by `tools/periph/run_all.sh` (the `sd_*` configurations).

* **Scripted host against the card model** (`HOST = 0`): the Rust host driver runs the initialisation and then the read / write / erase scoreboard
  (`+SD_BUS4=1`, `+SD_SPI=1 [+SD_CRC=1]`, `+SD_HC=1`) or reads `DATA.BIN` from a generated FAT16 (`+SD_FAT=16`) or FAT32 (`+SD_FAT=32`) image through the card
  (`fat::build`, the file's content is compared with the generated pattern). The monitor must report 0 violations.
* **SystemVerilog reference host** (`HOST = 1`, `sd_host_ref.sv`): initialisation and CMD25 + CMD12, CMD18 + CMD12, CMD24, CMD17 with a data compare, in SD bus
  mode (1 bit, 4 bit, SDSC and SDHC) and SPI mode (SDSC, SDHC with CRC protection). It is a behavioural bit-banging host written from the same manual; its
  twelve faults (`+FAULT=n`, header of the file) are each caught by exactly one rule.
* **Negatives**: `+SD_FAULT=<name>` selects one of the 72 one-step faults of `periph::sd::Fault` with the scenario it is defined in; `run_all.sh` expects
  `ONLY:<rule>` (the rule of the fault appears, no other rule does, except the cascades listed in `tools/periph/sd_negs.txt`), never a time-out. The table is
  generated from the Rust fault list by `crates/periph/tests/sd_rules.rs`.
* **Time contract**: the models are exact at multiples of 1 ns; the testbench's `wake` clock has edges every 1 ns (see `crates/periph-carc/README.md`).

## Mutation

`mutation-report.md` (109 of 113 mutants killed, the 4 survivors explained; `tools/sd/mutate.sh`), exact-boundary tests `crates/periph/tests/sd_bounds.rs`.
