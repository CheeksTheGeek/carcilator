<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# sdx: the SD full specification set

`crates/sdx` (pure Rust, workspace member) and `crates/sdx-carc` (Carcilator foreign modules, out of workspace) extend the SD support of `crates/periph` (`periph::sd`,
the layer 1.01 card of the SanDisk Product Manual rev. 1.9 plus the "defined here" 2.00 additions) to the Physical Layer 9.10 deltas, SDIO 3.00, the UHS-II link and
the SD Host Controller. **`periph` is not modified**: default behaviour and every existing run expectation are unchanged (`git diff main -- crates/periph tools/periph tools/oss
tools/sd docs/ref/sd` is empty).

## Status

| Item | Scope | Commit state | Gates |
|------|-------|--------------|-------|
| 1 | Physical Layer 9.10 deltas: SDUC, extension registers, command queue, cache, speed classes, SD Express | done | unit negatives + at-limit (`tests/phys_rules.rs`, `phys_bounds.rs`, `sx.rs`), catalogue, run_all, mutation `mutation-results/phys.tsv` |
| 2 | SDIO 3.00: CCCR / FBR / CIS, CMD5 / CMD52 / CMD53, interrupts, suspend, abort | done | `tests/sdio_rules.rs`, `sdio_bounds.rs`, `cis` unit tests, catalogue + `sdio-audit.md`, run_all (`+SDX_SC=sdio`), mutation `mutation-results/full-run.tsv` |
| 3 | UHS-II link: packets, MSG flow control, init, dormant | done | `tests/uhs2_rules.rs`, `uhs2_bounds.rs`, catalogue + `uhs2-audit.md`, run_all (`sdx_uhs2`), mutation `mutation-results/full-run.tsv` |
| 4 | SD Host Controller (SDHCI 3.00 register interface, PIO reads and writes, SDMA / ADMA2, Auto CMD12 / Auto CMD23, driver program) and, **round 3, Version 4 mode and ADMA3 of 4.00 / 4.10 / 4.20** (`sdhci4.rs`) | done | `tests/sdhci_rules.rs`, `sdhci_bounds.rs`, `sdhci_auto.rs`, **`sdhci_v4.rs`**, catalogue + `sdhc-audit.md` + `hc-versions.md`, run_all (`sdx_hc`: scenarios `sdhci`, `sdhci4`), mutation, sweep |
| 5 | SDIO in SPI mode (round 2 byte level, **round 3 bit level + Carcilator E2E**) | done: byte level card / checker / program, **bit level engines (`spi_bit.rs`), Carcilator modules (`sdx-carc/src/spim.rs`), SV testbench `rtl/sdx_ref/tb_spi.sv`** | `tests/sdio_spi.rs`, **`tests/spi_bit.rs`**, catalogue + `sdio-audit.md`, run_all (`sdx_spi`), mutation, sweep |
| 6 | UHS-II tables from the Addendum's tables / figures (round 2) | done: `uhs2-figures.md` | `tests/uhs2_tables.rs`, `uhs2_rules.rs`, run_all (`sdx_uhs2`) |
| 7 | Open RTL: nbdd0121/sdhci unmodified against the card model (round 2); **round 3: the 18 failing seeds root-caused (finding F1, a lost pointer increment in the controller RTL) and the sweep made a gate** | done: `tools/oss/sdhci_nbdd.sh`, `docs/ref/oss-sdhci-nbdd.md` | see that document |

## Why a new crate and not `periph::sd::Rule`

`docs/ref/sd/rules.md`, `tools/periph/sd_negs.txt` (the RUNS of `tools/periph/run_all.sh`) and `tools/sd/mutation-targets.txt` are generated from the base enums; adding
variants would change them and the existing expectations. The base checker also reports SD-R9 for a card that answers a command it does not define (CMD22, CMD43 .. CMD49,
CMD5, CMD52), so it cannot watch the new traffic. The sdx decoder therefore reports what it saw (events with the clock-edge timestamp in ps) and the sdx rule sets check
only the new rules; framing, CRC7 / CRC16, NCR / NAC and tISU remain the business of `periph::sd::Checker`.

## Layers

* `wire.rs` frames and blocks, `dec.rs` the bus decoder (`Ev`), `eng.rs` the pin-level engines `HostEng` and `CardEng<Dev>`, `link.rs` the host program interface `Link`
  (a program is straight-line Rust; `SyncLink` runs it on a 1 ns bench, `sdx-carc` on a thread resumed by the Carcilator host module).
* `phys.rs` + `chk.rs` + `scen.rs` + `fault.rs` Physical Layer 9.10: card model, checker, host program, one-step faults; `sx.rs` SD Express sideband; `rev.rs` revisions and audit.
* `rules.rs` the catalogue (`docs/ref/sdx/rules.md` is generated from it), `reg.rs` the scenario registry.

## Conventions (defined here)

* Sampling: a receiver samples at the rising edge the value the line had at the evaluation before the edge was seen; drivers change at least 2 ns after the edge they answer
  (host 3 ns, card 6 ns). A frame bit driven after edge k is sampled at edge k+1; a response starts `ncr` (2 .. 64) edges after the edge that sampled the end bit of the command;
  read data starts after the end bit of the response; write data `nwr` (>= 2) edges after the end bit of the response; the CRC status token starts 2 edges after the end bit of a
  block; busy follows the CRC status at once. These counts are the pin-level engines' own and are not rules of this crate.
* Times are exact in ps at the rule level: tests feed decoded events with arbitrary ps timestamps. On the pins a time is the edge that sampled the event, so a busy period is
  measured from the first low sample to the first high sample and a data access time from the end bit of the command to the sample of the start bit.
* Long waits (1 s access times, 250 ms task readiness) are simulated with the host stopping the clock (`HostEng::stop_clock`, `ff_ps`) while the testbench advances time by `jump_ps`;
  the card's timers run on simulation time.
* One-step faults are injected once; a fault is "caught" only when exactly its own rule appears in the run (`ONLY:` in `tools/sdx/run_all.sh`), never through the watchdog.
  Host-side rules exist only where the specification states a host requirement with no defined card reaction; where it defines the card's reaction (no response, ILLEGAL_COMMAND)
  the rule is on the card, so a card fault run needs no host violation.
* SDUC: the card model keeps 38-bit block addresses in a sparse map; CMD22's value is consumed by the next memory command; R3 `CCS` / `CO2T` are read when the busy bit is set
  (PD 4.2.3).
* Command queue: CMD55 is added to the legal list of Table 4-74 (ACMD53 / ACMD54 cannot be issued without it); the tasks become ready `task_ready_ps` after CMD45; sequential mode
  checks the task order only.
* Performance Enhancement function: located by the General Information page of function 0 (simplified: revision, one extension, standard function code 0002h, function number 1,
  page 0); the checker learns the queue depth and cache support from a CMD48 read of the first 16 bytes and assumes depth 32 before that. Data port access is not modelled.
* SD Status (ACMD13) carries DAT_BUS_WIDTH and SPEED_CLASS only; SCR advertises CMD23 support and SD_SPEC3.
* SD Express: only the SD-side sideband of Figure 3-25 / Table 3-13 and the SD pin rules in PCIe mode; TPVPGL is "recommended only" and is not a rule. The R7 content of the SD
  Express specific CMD8 bits is "removed in the simplified specification" (Table 4.3.13-1), so only the echo of bits 11:0 and the reserved bits 31:14 are checked.
* Mutation: every limit read through `lim(key, v)` and every rule through `rule_off(id)` (`tools/sdx/gen_mutation_targets.py`); `na` counts as unexplained.

## SDIO 3.00 (item 2)

`sdio.rs` (card), `sdio_chk.rs` (checker), `cis.rs` (tuple builders and the bounded validator), `sdio_scen.rs` (host program); audit in `sdio-audit.md`.

* The simplified specification omits sections the task names: **the Interrupt Period definition (8.1.3 - 8.1.6, 8.2 asynchronous interrupt), the interrupt clear timing numbers (8.1.7: "the rest of this section is not included"),
  the resume sequence (9) and read wait (10)**. What the text does say is checked: level sensitive hold and enable (6.3), no timing constraint in SPI / 1-bit mode (8.1.1), interrupts recognised
  only in the Interrupt Period in 4-bit mode (8.1.2). Defined here: the period is the clock edges outside a data transfer (the card has S4MI = 0); the card releases DAT1 within **16 clocks** of the INTx bit
  reading 0 (SDX-S7); a bus release request is honoured at the next block boundary; resume and read wait are not modelled.
* The model's function register map (status / acknowledge / trigger / FIFO port / RAM) is defined here; CMD53 reads of function 0 return the CIS space; the CIS of the model is a valid chain of common and two function
  CIS areas (pointers 1000h, 1100h, 1200h).
* The checker learns TPLFE_ENABLE_TIMEOUT_VAL, the CIS pointers, SMB, the block sizes and the number of functions from what the host read or wrote; a rule whose input was never observed does not fire.
* SPI mode of an SDIO card: round 2, see "SDIO in SPI mode" below; `SdioRev` (1.00 .. 3.00) gates the one rule that is newer than 1.00 (SDX-S4).
* The physical layer card and the SDIO card are separate models (no combo card).

## UHS-II (item 3)

`uhs2.rs` (symbols, framing, packets, device, host script, `bench`), `uhs2_chk.rs` (checker), audit in `uhs2-audit.md`, Carcilator modules `sdx-carc/src/uhsm.rs`, testbench `rtl/sdx_ref/tb_uhs2.sv`.

* The interface is the **link symbol interface**: one Lane per direction carrying decoded symbols (K flag + byte), one symbol per 25 ns slot. **The Simplified Addendum 1.02 carries no text for the link symbol set (Tables 5-1 / 5-2 are captions), the framing figures, the
  8b/10b coding or the CRC16 polynomial**: the K code points (EIDL, STB.L, STB.H, SYN, LIDL, SOP, EOP) and the CRC16 (CCITT, as the SD bus) are defined here (**round 2: the Addendum itself is blank there, checked on the rendered pages: `uhs2-figures.md`**); the register map is NOT defined here: Table 6-1 gives CFG_BASE 000h and CMD_BASE **200h** (round 1 had 100h: a model bug, fixed), Table 6-6 the CFG_REG map and Table 6-20 the native commands (`crates/sdx/src/uhs2_tab.rs`); 8b/10b and the electrical layer are not modelled.
  What the text gives is checked: header fields (5.2.3), MSG format and duplication (5.2.4), CCMD / DCMD / RES / DATA formats (6.2.2), the ECODE table (6.2.2.6), the CMD_REG commands and their PLEN (Table 6-20), the EIDL
  times of the PHY test timing (Time A), the node ID rules (15 after power up, ENUMERATE assigns), dormant entry through STB.H.
* The device answers broadcast CCMDs with a RES (point to point; the ring forwarding is not modelled); a write burst is DCMD, RES, FCRDY MSG, DATA packets, STAT MSG; a read burst is DCMD, RES, FCREQ MSG, host FCRDY MSG, DATA packets, STAT MSG.
* The host program is open loop (timed script) with a scoreboard on the frames the device sent; the long EIDL (100 ms after power up) is a time jump (`jump_ps`).
* SD-TRAN encapsulation, hub / ring, DATA burst retry, register field semantics and the card interface selection on the legacy pins are not modelled (`uhs2-audit.md`).

## SD Host Controller (item 4)

`sdhci.rs` (controller model, driver program, synchronous bench), Carcilator module `sdx-carc/src/hcm.rs` (controller + driver thread + host memory), testbench `rtl/sdx_ref/tb_hc.sv`, audit `sdhc-audit.md`.

* **Round 3: the SD Host Controller Simplified Specification 4.20 (the PDF, 13,454 lines of text, `/mnt/ssd/carc-models-specs/sd-full`) is implemented in Version 4 mode and ADMA3** (`sdhci4.rs`, a child module of `sdhci.rs`): the controller is configured as a 3.00 (default, unchanged behaviour), 4.00, 4.10 or 4.20 controller (`Sdhci::with_version`, `+SDX_HCVER=`), the Host Controller Version register reads 02h .. 05h. Version history 3.00 -> 4.00 -> 4.10 -> 4.20 of every feature and rule: `hc-versions.md` (Table 1-1, the version register and each "from Version 4.xx" sentence of the 4.20 text) and the `HC since` column of `rules.md`. **Implemented**: Host Control 2 (Host Version 4 Enable, 64-bit Addressing, CMD23 Enable, ADMA2 Length Mode; the 4.00 / 4.10 differences of which bits exist), the Capabilities bits (64-bit System Address Support for V3 bit 28 / V4 bit 27, ADMA3 Support bit 59), DMA Select in Version 4 mode, the 32-bit Block Count at offset 000h and the 16-bit / 32-bit selection of 1.15.1, SDMA through the 64-bit ADMA System Address register, 64-bit descriptor lines (32-bit addressing) and 128-bit lines (64-bit addressing, address in bits 95:32), 16-bit and 26-bit ADMA2 lengths, Auto CMD Auto Select (11b) with CMD23 Enable, Auto CMD12 / CMD23 with the 32-bit count, **ADMA3** (the ADMA3 Integrated Descriptor Address register with its trigger byte 07Bh / 07Fh, Integrated Descriptors, Command Descriptors of SD mode, the state machine ST3_FDS / ST3_SREG / ST3_ADMA2 / ST3_STOP of Figure 1-14, one Transfer Complete at ST3_STOP, the 4.20 CDEnd rule, ADMA Errors in ST_FDS, the descriptor programming requirements of 1.13.4.2 and the response check bits of 1.13.4.4), the response error check (Response Interrupt Disable, Response Error Check Enable, R1 / R5, Response Error D11), the 4.10 hold of Command Inhibit (CMD) until Software Reset For CMD Line, Sub Command Flag / Status, Command Not Issued By Error. **Rules `SDX-H19 .. SDX-H44` (26)**: 10 host rules (H19 .. H28: what a driver wrote) and 16 controller rules (H29 .. H44); each has a one-step fault (`HFault`, 26) caught by exactly its rule. **Not modelled, audited with reasons (`sdhc-audit.md`)**: commands without the DAT line during a data transfer (4.20: the host engine carries one SD transaction at a time), UHS-II Command Descriptors / registers, PLL Enable, Host Regulator Voltage Stable, FX Event, Suspend / Resume (removed in 4.00).
* **Defined here (Version 4)**: the ADMA3 choices of the header of `sdhci4.rs` and `hc-versions.md` (a Command Descriptor is four lines of 64 bits with CDEnd on the fourth; wrong Act fields are an ADMA Error in ST_FDS; single block commands use Auto Command Disabled; a no-data pair waits for its response; the test card `ErrDev` of the `sdhci4` scenario answers a CMD13 whose argument ends in E5h with OUT_OF_RANGE, which is the deterministic response error of the response check); the model's host memory is sparse over 64 bits (addresses above 4 GiB are used by the program).
* **The driver program of Version 4 (`Driver::run_v4`, scenario `sdhci4`)**: init, the version register check, Host Control 2, ADMA2 with 128-bit descriptors above 4 GiB with 26-bit lengths and a Link line (CMD25, 3 blocks, Auto CMD Auto Select), SDMA through the ADMA System Address register with the 32-bit Block Count (CMD18, Auto CMD23 and, with CMD23 Enable = 0, Auto CMD12), Sub Command Flag / Status, ADMA3 with three descriptor pairs (CMD25 of two blocks, CMD24, CMD18 read back) and, from 4.20, a last pair without data (CMD13), then a response error in an ADMA3 list (ADMA3 stops, Response Error, Command Inhibit (CMD) held on 4.10 and later, Software Reset For CMD Line); every data block is compared.
* The controller has the standard register interface (Table 2-1 offsets); PIO reads through the Buffer Data Port, SDMA, ADMA2 with Nop / Tran / Link, Valid / End / Int, ADMA Error, Auto CMD12, interrupt status / enable / signal, software reset, clock control (Internal Clock Stable
  follows Internal Clock Enable after 20 us, defined here) and the Present State inhibits are modelled; **round 2 added PIO writes through the Buffer Data Port (Buffer Write Enable / Buffer Write Ready, block fill, excess of the last write ignored; the engine reports the response before the data phase and takes the blocks while the clock runs: `Dd::WrPio`) and Auto CMD23 with Argument 2, the response in REP[127:96] and the Auto CMD Error Status register (0x3C)**. It drives the SD bus through `HostEng` against the card model
  (`phys::PhysDev`, SDHC), initialises the card with the driver (CMD0, CMD8, ACMD41, CMD2, CMD3, CMD7), writes two blocks with ADMA2 (CMD25), reads them back with SDMA (CMD18, Auto CMD12) and PIO (CMD17), writes two blocks through the Buffer Data Port (CMD25 + Auto CMD12), reads them back by PIO, writes and reads two blocks with Auto CMD23 and ADMA2 (the read without Block Count Enable, Table 1-14), makes the CMD23 of an Auto CMD23 time out (the card is deselected: Auto CMD Error, no second command), and drives an ADMA2 table with an invalid line.
* The rules `SDX-H1 .. H18` are checked inside the model (the register interface and the descriptor tables are visible to it): H1 / H3 / H4 / H7 are host rules (what the driver wrote), H2 / H5 / H6 / H8 controller rules.
* **Open SDHCI RTL**: `nbdd0121/sdhci` (SystemVerilog, Apache-2.0, pinned `e0587c599594906828b6f862259627343fcbe760`, cloned outside the repository) runs unmodified against the card model, driven by the same driver program as the behavioural model: `tools/oss/sdhci_nbdd.sh`, findings in `docs/ref/oss-sdhci-nbdd.md`. The other candidates found in round 1 (`s100box/hh-sdcard`, `Freakness109/sdhci`, `Tape-Out/sdhci`, `matalbec/sdhci-cosim`, `lasseUrban/sdhci` (SystemC), `pacius95/sdio_controller_verilog`, `mczerski/SD-card-controller` (`tools/oss/sdc.sh`)) were not SDHCI-register compatible or not RTL.

## SDIO in SPI mode (item 5, round 2)

`sdio_spi.rs`: `SpiSdioCard` (the I/O functions are the `SdioDev` of the SD bus mode behind a byte level SPI command / response / token layer), `SpiChecker` (`SDX-I1 .. I10`), `SpiProg` (host program) and `SpiBench`; tests `tests/sdio_spi.rs`.

* Every SPI sentence of the SDIO Simplified Specification 3.00 was listed with `grep -i spi` (SDIO 2.2.1, 3.1 Figure 3-3, 3.3 Figures 3-6 / 3-7, 3.4, 3.4.5, 4.2.1, 4.10.2 - 4.10.8, 5.2, 5.2.2 Figure 5-3, 6.4, 6.5, 6.6, 6.9 06h / 07h, 8.1.1, Table C-2) with the token formats of Physical Layer 9.10 chapter 7 (7.2.1 - 7.2.4, 7.3.1 - 7.3.3).
  Rules: SPI entry (CMD0 + CS), the modified R1 (Figure 3-7), NCR, R4 and R5 in SPI format, the illegal command response of an I/O only card, function number error, tokens and CRC16, the interrupt pin with ECSI / SCSI, CMD59 and CRC.
* **Not included in the Simplified Specification** (so not modelled, listed in `sdio-audit.md`): the SPI timing diagrams (PD 7.5, "removed in the Simplified Specification": NCR is 8 bytes by `periph::sd` SDP-R2, defined here), Appendix D; and by the specification's own words suspend / resume and read wait do not apply to SPI (SDIO 6.4, 6.5) and the I/O abort "does not work for SPI write operations" (6.9 ASx).
* Defined here: the byte time of the bench (8 clocks of 25 MHz), the start token of a CMD53 block write (FEh single / FCh multiple, the count of CMD53 ends the transfer, no Stop Tran token), the CMD53 read block gap (none), the SPI card answers commands only after CMD0 with CS low.
* **Round 3: the bit level and the Carcilator end to end run** (`spi_bit.rs`, `sdx-carc/src/spim.rs`, `rtl/sdx_ref/tb_spi.sv`, `tests/spi_bit.rs`). Pins: SCLK, MOSI, MISO, CS (active low), the interrupt pin (pin 8). SPI mode 0 (SCLK idles low, the receiver samples at the rising edge, outputs change after the falling edge, MSB first). **Defined here**: SCLK 40 ns (25 MHz, the byte time of the bench `BYTE_PS` = 8 bit times), the host changes MOSI and CS 3 ns after the falling edge, the card changes MISO 6 ns after it (as the SD bus engines), a slot starts when the program hands it over and follows the previous one without a gap unless the seed adds 0 .. 4 idle bit times with SCLK low. `SpiHostEng` clocks the bytes of the same `SpiProg` out of the pins, `SpiCardEng` puts `SpiSdioCard` (split into `begin_byte` / `end_byte`: the card's byte of a slot does not depend on the host's byte of the same slot) behind the pins, `SpiMonEng` assembles the slots and hands them to `SpiChecker` (`SDX-I1 .. I10`) at the falling edge after the 8th rising edge. `BitBench` runs the three in Rust at 1 ns steps; the tests check that the verdicts equal the byte bench for every fault and every NCR 0 .. 8, the edge times, the MOSI / CS delay (3000 ps, and not 2999 ps) and the MISO delay (6000 ps, and not 5999 ps) to the picosecond, the NCR limit on the bits (8 bytes clean, 9 = SDX-I3), and that seeds change the timing and not the verdict. The 11 SPI faults run under Carcilator (`tools/sdx/run_all.sh sdx_spi`, `+SDX_FAULT=<spi fault>`), each caught by exactly its rule; the seeds of `sweep.sh` vary the host's idle bit times and the card's NCR (0 .. 8 bytes). `periph` is untouched: its SPI checker reports SD-R9 for CMD5 / CMD52, which is why the SPI SDIO rules live in sdx.

## Seeds and sweeps (round 2)

`+SDX_SEED=<n>` (0 / absent: nothing changes) perturbs what the specifications leave free, inside the specified ranges (`sdx::seed`): the card's NCR (2 .. 64 edges, mostly short), the gap before read data, the busy time of a write; the host's idle edges before a command (NCC >= 8) and before write data (NWR >= 2); the pacing of a driver program and of the register bridge.
`tools/sdx/sweep.sh [N=20] [config|run ...]` repeats every PASS run of `run_all.sh` for seeds 1 .. N on the binaries run_all.sh built (same `OUT_ROOT`), fails when a seed does not PASS and when all seeds end at the same time (a sweep of identical runs), `SWEEP_FAULTS=1` repeats the fault runs too (each must still be caught by exactly its rule).

## Version history per rule (round 2 additions)

| Rules | Introduced in | Note |
|-------|---------------|------|
| SDX-H9 .. H11 (PIO write) | SD Host Controller 1.00 (Buffer Data Port, Buffer Write Enable / Ready) | present in 3.00 text used here |
| SDX-H12, H14 .. H18 (Auto CMD23) | SD Host Controller **3.00** (Auto CMD23 Enable, Argument 2, REP[127:96], Auto CMD Error Status D01 .. D04) | 4.10 / 4.20 add Auto CMD Auto Select and the 32-bit block count of Version 4 mode: not modelled |
| SDX-H13 (11b of Auto CMD Enable) | reserved in 1.00 - 3.00; **changed in 4.10** to Auto CMD Auto Select (4.20 Table 2-x, text lines 2762 - 2815 of the extract) | the rule applies to a 3.00 controller (Host Controller Version 0002h) |
| SDX-I1 .. I10 (SDIO SPI) | SDIO 1.00 (SPI mode mandatory, R4 / R5 in SPI format); ECSI / SCSI (SDX-I9) from 1.10 | the SDIO revision gate `SdioRev` is not applied to the SPI rules |
| SDX-L14 .. L17 | UHS-II 1.00 (Tables 6-6, 6-20, Figure 5-15) | the Simplified Addendum 1.02 is the only revision in the set |
| **SDX-H19 .. H44 (round 3)** | SD Host Controller **4.00 / 4.10 / 4.20**: per rule in the `HC since` column of `rules.md` and in `hc-versions.md` (4.00: H19, H20, H29, H31, H41, H42; 4.10: H21 .. H28, H30, H32 .. H39, H43, H44; 4.20: H40) | the 3.00 rules H1 .. H18 are unchanged; **H13 (11b of Auto CMD Enable) holds for 3.00 and 4.00 controllers and is replaced by Auto CMD Auto Select (H33) from 4.10** |

## Specification revisions

`rev.rs` lists the 11 Physical Layer revisions (1.01 .. 9.10) and `docs/ref/sdx/phys-audit.md` the audit of the 9.10 feature list against the models. A checker is told the
revision it holds the bus to (`+SDX_REV=<rev>`, default 9.10); a rule introduced in a later revision is not applied (`tools/sdx/run_all.sh` runs two such `NONE:` negatives).
The newest SD Host Controller specification (4.20) is implemented since round 3 (Version 4 mode, ADMA3); the version of each rule and feature is in `hc-versions.md`: see item 4.

## Running

* `tools/sdx/test.sh` cargo test + clippy for `sdx` and `sdx-carc`; `tools/sdx/run_all.sh` builds the testbenches under Carcilator and runs every scenario and fault run
  (exit 1 when a run fails or none ran); `tools/sdx/mutate.sh <out.tsv>` the mutation run.
* Environment: `CARGO_TARGET_DIR=/mnt/bulk/carc-target/sdx`, Carcilator target dirs `/mnt/bulk/carc-target/sdx-*`, scratch `/mnt/bulk/carc-scratch-models/sdx`.

## Gate record

**Round 1 (historic, before round 2):** `cargo test --workspace --release` 4755 tests; `tools/sdx/run_all.sh` 91/91; `tools/sdx/mutate.sh` 122 mutants, 0 survived; `tools/oss/sdc.sh`, `tools/oss/sdspi.sh` PASS.

**Round 2 (final tree of lane sd2, commands run on it):**

* `cargo test --release -p sdx`: 77 tests passed, 0 failed (lib 11, `catalogue` 6, `phys_bounds` 10, `phys_rules` 2, `sdhci_auto` 8, `sdhci_bounds` 5, `sdhci_rules` 5, `sdio_bounds` 8, `sdio_rules` 2, `sdio_spi` 4, `sx` 4, `uhs2_bounds` 4, `uhs2_rules` 3, `uhs2_tables` 5); `cargo clippy --release -p sdx --all-targets -- -D warnings`: clean; `tools/sdx/test.sh` (cargo test + clippy of `sdx` and `sdx-carc`): exit 0.
* Rules: **106** (`rules.md`: U 13, E 6, Q 11, V 3, X 6, P 2, S 20, **I 10** (SDIO SPI), L 17 (+4), H 18 (+10)); faults: **109** in `tools/sdx/negs.txt` (hc 18, phys 37, sdio 21, **sdio_spi 11**, sx 4, uhs2 18).
* `tools/sdx/run_all.sh` (rebuilt with `SDX_REBUILD=1`): **106/106 runs ok** (8 PASS / revision runs and 98 fault runs, each `ONLY:<rule>`: the injected fault is caught by exactly its rule, no watchdog); exit 1 when no run was selected. The 11 SPI faults run in `tests/sdio_spi.rs` (there is no SPI testbench, see above): all 11 caught by exactly their rule.
* `tools/sdx/sweep.sh 20 sdx_hc sdx_uhs2 sdx_bus`: 5 PASS runs x 20 seeds, all PASS, 20 distinct end times for every hc and bus run and 19 for the UHS-II run (the seeds differ); `SWEEP_FAULTS=1 tools/sdx/sweep.sh 3 sdx_hc sdx_uhs2`: 38 runs (PASS + every fault run) x 3 seeds, every fault caught by exactly its rule under every seed. The SD Express testbench (`sdx_sx`) has no seed.
* `tools/oss/sdhci_nbdd.sh` (`NBDD_SEEDS=20`): `OSS sdhci_nbdd: PASS` (unseeded: 6714 register accesses, 0 checker violations, all data compared; the negative control `+NBDD_FAST_ID` is rejected with SD-T6 / SD-C6). **The 20-seed sweep of the RTL FAILS: 2 of 20 seeds pass** (12 Data CRC errors with `SD-D3`, 6 read-back mismatches); not isolated beyond "timing of the host writes relative to the SD clock": `docs/ref/oss-sdhci-nbdd.md`. The sweep is reported by the script, not gated.
* `tools/sdx/mutate.sh`: 150 mutants over every limit and rule of the sdx checkers (129 targets): 116 killed by the negatives, 34 by the exact-limit tests, **0 survived, 0 not applied** (`mutation-results/round2-run.tsv`; the run was made on the tree of commit 83c17978; the later commits changed the driver, the seeds and the bridge, no limit or rule). New targets: `hc_auto_to` (the 64 clock Auto CMD timeout), `spi_ncr` (8 bytes), `SDX-H9 .. H18`, `SDX-I1 .. I10`, `SDX-L14 .. L17`.
  No equivalent mutant: every survivor of the old runs was killed; there is nothing to argue.

**Round 3 (lane sd3, commands run on the final tree; scratch `/mnt/bulk/carc-scratch-models/sd3`):**

* `cargo test --release -p sdx`: **99 tests passed**, 0 failed (lib 11, `catalogue` 6, `phys_bounds` 10, `phys_rules` 2, `sdhci_auto` 8, `sdhci_bounds` 5, `sdhci_rules` 5, **`sdhci_v4` 12**, `sdio_bounds` 8, `sdio_rules` 2, `sdio_spi` 4, **`spi_bit` 10**, `sx` 4, `uhs2_bounds` 4, `uhs2_rules` 3, `uhs2_tables` 5); `cargo clippy --release -p sdx --all-targets -- -D warnings` and the same for `sdx-carc`: clean.
* Rules: **132** (`rules.md`: U 13, E 6, Q 11, V 3, X 6, P 2, S 20, I 10, L 17, **H 44** (+26: SDX-H19 .. H44, the Version 4 mode and ADMA3 rules, 10 host and 16 controller rules)); faults: **135** in `tools/sdx/negs.txt` (hc 18, **hc4 26**, phys 37, sdio 21, **sdio_spi 11 (now run under Carcilator)**, sx 4, uhs2 18).
* `tools/sdx/run_all.sh` (every configuration rebuilt, `SDX_REBUILD=1`): **147/147 runs ok** (round 2: 106): 12 PASS / revision runs (**+ `sdhci4` on 4.00, 4.10 and 4.20, + `sdx_spi`**) and 135 fault runs, each `ONLY:<rule>`: the injected fault is caught by exactly its rule, no watchdog. The 26 Version 4 faults run on the controller version they need (`+SDX_HCVER=`: 4.00 for a 4.10 field on a 4.00 controller, 4.10 for the no-data last Command Descriptor, 4.20 otherwise) and the 11 SPI faults at bit level on the pins.
* `tools/sdx/sweep.sh 20 sdx_hc sdx_spi sdx_uhs2 sdx_bus`: **9 PASS runs x 20 seeds, all PASS** (`sdhci`, `sdhci4` 4.00 / 4.10 / 4.20, `sdx_spi`, the UHS-II run and the three bus runs), 18 .. 20 distinct end times per run; `SWEEP_FAULTS=1 tools/sdx/sweep.sh 3 sdx_hc sdx_spi`: **60 runs (PASS + every fault run) x 3 seeds, every fault caught by exactly its rule under every seed**.
* `tools/sdx/mutate.sh`: **200 mutants over 167 targets** (every limit read through `lim()` and every rule): **165 killed by the negatives, 34 by the exact-limit tests, 1 equivalent, 0 unexplained** (`mutation-results/round3-run.tsv`; STAGE1 now includes `sdhci_v4` and `spi_bit`). New targets: the 26 rules H19 .. H44, `v4_len26_hi`, `v4_len26_zero`, `v4_len16_zero`, `v4_desc64`, `v4_desc128`, `a3_trigger32`, `a3_trigger64`, `a3_cd_lines`, `a3_cd_end`, `spi_bit_ps`, `spi_host_dly`, `spi_card_dly`. The first run left two survivors: `v4_desc64:+1` (no test read a multi line table of 64-bit descriptors in Version 4 mode: killed by the new `v4_32bit_addressing_walks_64bit_descriptor_lines`) and `a3_cd_lines:+1` (**equivalent**: the limit bounds `.take(n)` over the fixed array `[u32; 4]`, `take(5)` yields the same four items; the -1 mutant is killed).
* `tools/oss/sdhci_nbdd.sh`: **`OSS sdhci_nbdd: PASS`** with the 20-seed sweep as a gate: original RTL **2 clean + 18 seeds that fail with exactly the documented finding F1, 0 unexplained**; the same RTL with F1 removed (a copy, `tools/oss/nbdd_fix.py`): **20 of 20 clean**; `docs/ref/oss-sdhci-nbdd.md`.
