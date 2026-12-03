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
| 4 | SD Host Controller (SDHCI 3.00 register interface, PIO / SDMA / ADMA2, driver program) | done except ADMA3 (blocked: 4.20 PDF empty) and the open RTL run (see below) | `tests/sdhci_rules.rs`, `sdhci_bounds.rs`, catalogue + `sdhc-audit.md`, run_all (`sdx_hc`), mutation `mutation-results/full-run.tsv` |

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
* SPI mode of an SDIO card is not modelled (documented gap); `SdioRev` (1.00 .. 3.00) gates the one rule that is newer than 1.00 (SDX-S4).
* The physical layer card and the SDIO card are separate models (no combo card).

## UHS-II (item 3)

`uhs2.rs` (symbols, framing, packets, device, host script, `bench`), `uhs2_chk.rs` (checker), audit in `uhs2-audit.md`, Carcilator modules `sdx-carc/src/uhsm.rs`, testbench `rtl/sdx_ref/tb_uhs2.sv`.

* The interface is the **link symbol interface**: one Lane per direction carrying decoded symbols (K flag + byte), one symbol per 25 ns slot. **The Simplified Addendum 1.02 carries no text for the link symbol set (Tables 5-1 / 5-2 are captions), the framing figures, the
  8b/10b coding or the CRC16 polynomial**: the K code points (EIDL, STB.L, STB.H, SYN, LIDL, SOP, EOP), the CRC16 (CCITT, as the SD bus) and the base addresses of the I/O space registers (CFG_BASE 000h, CMD_BASE 100h) are defined here; 8b/10b and the electrical layer are not modelled.
  What the text gives is checked: header fields (5.2.3), MSG format and duplication (5.2.4), CCMD / DCMD / RES / DATA formats (6.2.2), the ECODE table (6.2.2.6), the CMD_REG commands and their PLEN (Table 6-20), the EIDL
  times of the PHY test timing (Time A), the node ID rules (15 after power up, ENUMERATE assigns), dormant entry through STB.H.
* The device answers broadcast CCMDs with a RES (point to point; the ring forwarding is not modelled); a write burst is DCMD, RES, FCRDY MSG, DATA packets, STAT MSG; a read burst is DCMD, RES, FCREQ MSG, host FCRDY MSG, DATA packets, STAT MSG.
* The host program is open loop (timed script) with a scoreboard on the frames the device sent; the long EIDL (100 ms after power up) is a time jump (`jump_ps`).
* SD-TRAN encapsulation, hub / ring, DATA burst retry, register field semantics and the card interface selection on the legacy pins are not modelled (`uhs2-audit.md`).

## SD Host Controller (item 4)

`sdhci.rs` (controller model, driver program, synchronous bench), Carcilator module `sdx-carc/src/hcm.rs` (controller + driver thread + host memory), testbench `rtl/sdx_ref/tb_hc.sv`, audit `sdhc-audit.md`.

* **The SD Host Controller Simplified Specification 4.20 could not be read**: `/root/hw-specs/sd-card/PartA2_SD_Host_Controller_Simplified_Specification_Ver4.20.pdf` is a 0-byte file (`pdftotext -layout`, `-raw` and rendering all fail
  with "Document stream is empty") and the sdcard.org download URL returns the licence form, not the PDF. The newest readable revision is **3.00** (archive, extracted with `pdftotext -layout`, 8709 lines); the model and the rules cite it.
  **ADMA3 and the Version 4 mode (64-bit addressing, Host Version 4 Enable) exist only in 4.00 / 4.20 and are therefore not implemented: no layout was invented.** ADMA2 (32-bit descriptor lines) is.
* The controller has the standard register interface (Table 2-1 offsets); PIO reads through the Buffer Data Port, SDMA, ADMA2 with Nop / Tran / Link, Valid / End / Int, ADMA Error, Auto CMD12, interrupt status / enable / signal, software reset, clock control (Internal Clock Stable
  follows Internal Clock Enable after 20 us, defined here) and the Present State inhibits are modelled; PIO writes through the Buffer Data Port and Auto CMD23 are not (writes use SDMA / ADMA2). It drives the SD bus through `HostEng` against the card model
  (`phys::PhysDev`, SDHC), initialises the card with the driver (CMD0, CMD8, ACMD41, CMD2, CMD3, CMD7), writes two blocks with ADMA2 (CMD25), reads them back with SDMA (CMD18, Auto CMD12) and PIO (CMD17), and drives an ADMA2 table with an invalid line.
* The rules `SDX-H1 .. H8` are checked inside the model (the register interface and the descriptor tables are visible to it): H1 / H3 / H4 / H7 are host rules (what the driver wrote), H2 / H5 / H6 / H8 controller rules.
* **Open SDHCI RTL**: searched on GitHub (queries `sdhci+verilog`, `sd+host+controller+sdhci+ADMA2`, `sdhci+systemverilog`, `sd+host+controller+verilog`, `sdhci`, `sdio+host+controller+rtl`). Candidates and verdicts: `nbdd0121/sdhci` (SystemVerilog, Apache-2.0, pinned
  commit `e0587c599594906828b6f862259627343fcbe760`, cloned under `/mnt/bulk/carc-scratch-models/oss/sdhci_nbdd`, nothing committed; `sd_host_intf` has the SDHCI register set, PIO only: no SDMA / ADMA, BRAM style register port, needs lowRISC prim cells from `vendor/lowrisc_ip`;
  its build files are FuseSoC `.core` lint targets only, nothing executable was run); `s100box/hh-sdcard`, `Freakness109/sdhci`, `Tape-Out/sdhci`, `matalbec/sdhci-cosim` (not inspected: not listed as a register-compatible SDHCI in the description or no RTL language match);
  `lasseUrban/sdhci` (SystemC TLM virtual model, not RTL); `pacius95/sdio_controller_verilog` (Wishbone SDIO, not SDHCI); `mczerski/SD-card-controller` (the Wishbone controller of `tools/oss/sdc.sh`: its register map is not the SDHCI map).
  **The nbdd0121 RTL is not integrated in this session** (see the status table).

## Specification revisions

`rev.rs` lists the 11 Physical Layer revisions (1.01 .. 9.10) and `docs/ref/sdx/phys-audit.md` the audit of the 9.10 feature list against the models. A checker is told the
revision it holds the bus to (`+SDX_REV=<rev>`, default 9.10); a rule introduced in a later revision is not applied (`tools/sdx/run_all.sh` runs two such `NONE:` negatives).
The newest SD Host Controller specification (4.20) could not be read: see item 4.

## Running

* `tools/sdx/test.sh` cargo test + clippy for `sdx` and `sdx-carc`; `tools/sdx/run_all.sh` builds the testbenches under Carcilator and runs every scenario and fault run
  (exit 1 when a run fails or none ran); `tools/sdx/mutate.sh <out.tsv>` the mutation run.
* Environment: `CARGO_TARGET_DIR=/mnt/bulk/carc-target/sdx`, Carcilator target dirs `/mnt/bulk/carc-target/sdx-*`, scratch `/mnt/bulk/carc-scratch-models/sdx`.

## Gate record of the final tree

* `cargo test --workspace --release`: 4755 tests, 0 failed; `cargo clippy --workspace --release --all-targets -- -D warnings`: clean; `tools/sdx/test.sh` (sdx + sdx-carc clippy): clean.
* `tools/periph/test.sh`: pass; existing `tools/periph/run_all.sh` (run in 3 shards): 195 ok in the shards plus `spi_flash_ext.62` / `.61` ok unsharded (phase 2 reads the image of phase 1, so the pair must share an output dir): expectations unchanged, `crates/periph`, `tools/periph`, `tools/oss`, `tools/sd` untouched.
* `tools/oss/sdc.sh`: PASS (`[SD-T6 SD-X2]`); `tools/oss/sdspi.sh`: PASS.
* `tools/sdx/run_all.sh`: 91/91 runs ok (PASS runs of every scenario, 2 revision negatives, one `ONLY:<rule>` fault run for each of the 102 faults of `tools/sdx/negs.txt`); exits 1 when no run was selected.
* `tools/sdx/mutate.sh`: 122 mutants over every limit and rule of the sdx checkers: 89 killed by the negatives, 33 by the exact-limit tests, 0 survived, 0 not applied (`mutation-results/full-run.tsv`).
