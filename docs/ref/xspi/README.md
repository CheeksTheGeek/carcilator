<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# xSPI (JESD251D, JESD251-1.01) + SFDP (JESD216H): sources, scope, choices, gaps

Crates `crates/xspi` (models, checker) and `crates/xspi-carc` (Carcilator foreign modules); data in this directory; SV references in
`rtl/xspi_ref`; scripts in `tools/xspi`. Rule catalogue: `rules.md` (generated from the catalogue, gated by `crates/xspi/tests/catalogue.rs`);
version history: `history.toml`; mutation: `mutation-report.md`.

## Sources (licensed, not committed; text extracts under `/mnt/ssd/carc-models-specs/{flash,modules}`)

| Document | Used for |
|---|---|
| JESD251D (xSPI, 2023): clauses 5 (signals, modes), 6 (transactions, Tables 3-6, 12), 7.2 (signals), 8.7 (AC Tables 22-25), Annex A | `timing.toml` (Tables 23, 24, 25), `commands.toml` (Tables 3, 4, 5, 6, 12), checker rules, device model |
| JESD251-1.01 (Addendum 1, x4 Quad with DS, 2021) | 4S-4D-4D mode, `commands.toml` x4 rows (Tables 2, 3) |
| JESD216H (SFDP, August 2025): 4, 5, 6.2-6.4, 6.8, 6.9, 6.19, Annex B | `sfdp.toml`, `crates/xspi/src/sfdp.rs`, rules XSPI-F1..F14, device SFDP image |

Only JESD251D, JESD251-1.01 and JESD216H exist in `/root/hw-specs`; earlier revisions of JESD251 / JESD216 are not available, so the version
history (`history.toml`) is limited to what JESD251D Annex A and JESD216H Annex B state. No JEDEC compliance specification for xSPI / SFDP is
available: the compliance-spec map below is the clause -> rule -> test map of this family.

## What is modelled

* **Pins** (JESD251D Table 13): CS#, CK, IO[7:0] (1S: IO0 in, IO1 out; 4S: IO[3:0]; 8D: IO[7:0]), DS. CK# (differential clock), RESET#, WP#, INT#, ECS#, RSTO#,
  VPP, CK2/CS2 and IO[15:8] are not modelled (gap).
* **Protocol modes**: 1S-1S-1S (power-up default, SDR, MSb first, IO0/IO1), 4S-4D-4D (JESD251-1.01; the command is two nibbles, high nibble on the rising
  edge and low nibble on the falling edge of the first cycle, defined here, see the unresolved list of `commands.toml`), 8D-8D-8D Profile 1.0 (command and
  extension byte on the first rising and falling edge, repeat or inverse extension as JESD216H 6.4.21 DWORD 18 declares: the device uses the inverse),
  8D-8D-8D Profile 2.0 (6-byte command + 5-byte modifier, 1x / 2x latency selected by DS).
* **Commands** (generated tables `generated.rs::CMDS`): every row of Tables 3, 4, 5 and the 4S tables decodes (`proto::plan`), the device implements the
  ones its SFDP image declares: Read SFDP, Read Zero Latency (1S), Read Fast, Read Fast Wrapped, Setup Read Wrap (Table 7), WREN / WRDI, Program, Erase 4K / 32K /
  64K / chip, Program/Erase Suspend / Resume, Read Status / Flag Status, Clear Flag Status, Read / Write Volatile Register, Write Status, Deep Power Down enter /
  exit, Reset Enable + Soft Reset and Enter default (66h 99h), Soft Reset (F0h), Enter default protocol mode (FFh). Profile 2.0: Read / Write Register and
  Memory, Linear and Wrapped; the AMD-style sequences of Table 6 (WREN1/2 via 555h/AAh 2AAh/55h, Sector Erase, Chip Erase, Word Program, Status Register Enable /
  Read / Clear, Read SFDP, Enter Default Protocol Mode, Erase Suspend / Resume).
* **Timing** (ps exact, four speed grades xSPI400 / 333 / 266 / 200): `timing.toml` rows -> `timing.rs` -> 22 timing rules (XSPI-K*, S*, D*, B*, O*).
* **SFDP** (JESD216H): header, parameter headers, Basic Flash Parameter Table (23 DWORDs, minor revision 09h; fields listed in `sfdp.toml`), xSPI Profile 1.0
  (6 DWORDs) or Profile 2.0 (3 DWORDs) table, CRC-32 table; 14 structural rules (XSPI-F*); the device's busy times are decoded from its own SFDP image.
  `tools/xspi/gen_sfdp.py` is an independent generator; `crates/xspi/tests/sfdp.rs` requires the two images to be byte identical.

## Defined here (not fixed by the standards)

| Item | Choice |
|---|---|
| Legacy 1S command set beyond Table 3 | 9Fh (JEDEC ID EFh 40h 14h), 05h, 70h, 06h, 04h, 50h, 0Bh (8 wait cycles), 02h, 20h, 52h, D8h, C7h, 72h, B0h, 30h, B9h, ABh, 66h, 99h (JESD251D 6.3: "the same 8-bit command codes as the de-facto legacy SPI protocol"); the standard requires only 5Ah and 03h |
| Protocol switch | WREN then 72h, address 00000000h, data 02h (8D) / 03h (4S): JESD216H 6.4.22 "8S-8S-8S enable x_x1xxb" (BFPT DWORD 19 declares it); back with FFh (Enter default) or 66h 99h |
| Volatile registers (`vregs`) | 0: protocol (0 1S, 2 8D, 3 4S); 1: Read Fast latency in CK cycles (default 16, DWORD 6 of the Profile 1.0 table); 4: Profile 2.0 CR0 (bits 4:0 latency, bits 6:5 wrap length) |
| Status register | bit 0 WIP, bit 1 WEL, others zero; Flag Status: bit 7 ready, bit 6 erase suspended, bit 2 program suspended, bits 5, 4 error flags (cleared by 50h); Profile 2.0 status word: bit 7 ready |
| Latency counting | the first data byte is driven at the Lth rising edge after the last modifier edge (L = configured latency); 1S: bit 0 of the first data byte on the falling edge after the last wait cycle |
| 4S-4D-4D read data | two nibbles per byte, high nibble first, one nibble per CK edge |
| Busy times | typical times of the device's SFDP image (4 KB erase 1 ms, 32 KB 4 ms, 64 KB 16 ms, chip 64 ms, page program 64 us, DPD exit 24 us), applied exactly; suspend latency 20 us |
| Program semantics | NOR: stored byte AND data byte, wraps inside the page, an odd trailing byte of a DDR program is dropped |
| Output delays | `ds_delay_rise/fall`, `io_delay`: default 0 (the standard gives no CK-to-DS delay) |
| DS / IO checker measures | DCD = \|high - low\| / 2 of a cycle, not measured across a stopped clock (a LOW pulse longer than 2 x the grade's tPERIOD, JESD251D 5.3: CK may stop LOW; found by the spixpress run); tDSLCSH = 0.8 x the grade tPERIOD; DS DCD limit = tCKDCD + tDSDCD; tRQ = latest IO transition after a DS edge, tRQH = earliest before the next one (Figure 35); SDR phases use tISUddr / tIHddr |

## Specification inconsistencies and gaps

* JESD251-1.01 text calls the 4S-4D-4D command phase SDR but its figures put both nibbles in one clock cycle (defined here: HNib rising, LNib falling).
* JESD251-1.01 gives "100 to 200 MT/s with a 100 to 200 MHz clock"; no AC table of its own (the grade whose clock it uses applies, defined here).
* JESD251D 6.10.3.4 describes Enter Default Protocol Mode as three Write Register Linear commands; Table 6 lists it as `3Fh` (a memory-space opcode). The model
  accepts the register-space sequence; the Table 6 `3F` row is treated as the same sequence (see `commands.toml`).
* JESD216H 6.9.3 prints bit 24 as "Memory Wrapped" and omits the bit number of Write Register Wrapped: read by position (`sfdp.toml`).
* Table 24 prints tRQ / tRQH under the Max columns only by layout; the model reads both as maxima (Figure 35).
* Not modelled (gaps): CK#, RESET#, WP#, INT#, ECS#, RSTO#, XiP mode, Read Configuration Register (15h), Read / Write Register 65h / 71h and the NV register variants
  (B5h, B1h), Profile 2.0 Write-to-Buffer / Configuration Register Load / Read / Program / Erase,
  the SFDP tables other than BFPT / xSPI / CRC (4-byte address instruction, sector map, SCCR, GRAM, SSE, ECC, ...), read of a suspended / erasing sector returning
  undefined data, program/erase suspend nesting.

## Profile 2.0 write with latency (JESD251D 6.10.3.3 Figures 17 / 18, 6.10.3.5.3)

A target that uses DS as a write mask (`DeviceCfg::p2_write_latency`, `-G P2_WLAT=1`) takes the initial latency in every write: it stops driving DS in the latency and
the controller drives DS during the data (HIGH = the byte is not written). `Script::p2_wl` (`SCRIPT=4`) runs the Profile 2.0 script this way with random byte masks
on the word programs (unit test `tests/scripts.rs::p2_write_latency_script`; E2E configurations `p2wl`, `p2wl_dbl` with the doubled latency). Model fixes found by it:
the device ignored the mask (a masked byte was written), and the controller drove write data in the latency (the data units after a dummy phase were placed `hold`
after the modifier instead of before their own edge). The Rust controller drives DS only for the write data (the mask covers the last data Out phase).

## Clause -> rule -> test map (the compliance-spec map)

| Clause | Rules | Tests |
|---|---|---|
| JESD251D 6.1 (CS# changes while CK LOW) | XSPI-K5 | `tests/rules.rs` |
| JESD251D 8.7.1 Table 23 | XSPI-K1..K4, D1, D2 | `tests/rules.rs` (4 grades, at limit, 1 ps past, far past), `p1_g0..g3` E2E faults |
| JESD251D 8.7.2 Table 24 | XSPI-O1..O5 | `tests/rules.rs`, E2E `XSPI_DEV_FAULT=rq / rqh` |
| JESD251D 8.7.3 Table 25 | XSPI-S1..S8 | `tests/rules.rs`, E2E faults |
| JESD251D 6.2 / 6.10.3.3 (bus ownership) | XSPI-B1, B2 | `tests/rules.rs` |
| JESD251D 6.3, 6.4 (command, extension, modifier) | XSPI-P1, P8 | `tests/protocol.rs`, E2E `ext` fault |
| JESD251D 6.6, 6.9.2 Figure 2, 6.9.4, 6.10.2 | XSPI-P2, P3, P4, P7 | `tests/protocol.rs`, E2E faults |
| JESD251D Table 9 | XSPI-P5, P6 | `tests/protocol.rs` |
| JESD216H 6.2 - 6.4, 6.8, 6.9, 6.19 | XSPI-F1..F14 | `tests/sfdp.rs` |
| JESD251D Tables 3-6, 12; JESD251-1.01 Tables 2, 3 | (decode) | `tests/model.rs::every_table_row_decodes_or_is_a_listed_gap`, `tests/scripts.rs`, E2E |

## Isolation arguments (a fault is caught by exactly its own rule, except where written here)

* **XSPI-K3 + XSPI-K4**: the table values satisfy tCKMPW = tPERIOD/2 - tCKDCD in every grade, so a CK LOW pulse shorter than tCKMPW inside a cycle of at least tPERIOD
  also distorts the duty cycle by more than tCKDCD; K2 (HIGH pulse) is isolated because the last pulse of a transaction has no following rising edge to measure a cycle from.
* **XSPI-S3 / XSPI-S5**: in a READ, DS follows CK with no delay, so one CS# edge that rises earlier than tCKLCSH after the last CK fall also rises earlier than
  0.8 tPERIOD after DS fell (tCKLCSH = tDSLCSH numerically in every grade): one physical edge, two table limits, both correctly reported. The E2E faults
  (`XSPI_FAULT=ckl_csh`, SV controller `+FAULT=4`) therefore shorten the CK-to-CS# gap only in transactions without a data-in phase (command, erase, program,
  Write Enable), where the target drives no DS: S3 alone, run_all.sh requires exactly `ONLY:XSPI-S3` (the `:<also>` cascade syntax was removed from run_all.sh).
  S5 alone needs a target whose DS falls later than CK (`tests/rules.rs`).
* **XSPI-S7 + XSPI-S8**: a target that starts to drive DS one picosecond before CS# falls is still driving at the fall.
* **XSPI-K5 / XSPI-S3**: CS# rising 1 ps before CK falls is K5 only (the tCKLCSH measure needs a falling edge in the transaction).
* The controller's CK-to-CS# margin in the E2E runs is tCKLCSH + 1000 ps so that the zero-delay and delayed-DS models are both legal.

## Running

`tools/xspi/test.sh` (cargo test + clippy for both crates), `tools/xspi/run_all.sh` (builds the Carcilator testbench per configuration and runs every PASS and
fault run, prints `ok` / `FAIL` per run and `RUNS: n`), `tools/xspi/sweep.sh 1 20` (seed sweep against the same `OUT_ROOT`), `tools/oss/xspi_flash.sh` (ZipCPU spixpress,
`docs/ref/oss-xspi-flash.md`), mutation: `tools/xspi/mutate.sh`.
