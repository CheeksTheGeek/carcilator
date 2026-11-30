<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->

# DFI 5.x / 6.0: the generic `dfi` crate and how a device PHY attaches

Scope: DDR5, LPDDR5, LPDDR6 (other agents build those device crates; no PHY is built here). DDR4 stays in `crates/ddr4-dfi` against DFI 4.0
(docs/ref/dfi/rules.md). The generic layer is `crates/dfi`, specified by DFI 6.0.1 (docs/ref/dfi/rules-dfi6.md, 55 rules, each with a negative run, and the DFI revisions each rule holds in: docs/ref/dfi/versions.md).

## What `crates/dfi` contains

| module | content |
|---|---|
| `signals` | the interface definitions of Tables 25, 28, 31, 34, 36, 39, 42, 44 (PHY managed), 47 (MC to PHY message), 49 (PHY error): name, direction, group, phasing (command / data / none), width term, table, memory types the signal exists for (the `dfi_wck_*` group exists for LPDDR5 / LPDDR6 only) |
| `mem` | `MemType` (DDR5 with / without RCD, LPDDR5, LPDDR6 DDR / SDR command mode): command length in clocks (T54), the timing reference clock of a command, `dfi_cmdaddr` width |
| `ratio` | the 3-bit ratio encoding of T36 (1:1, 1:2, 1:4, 1:8, 1:3, 1:6), phases per DFI clock, `lcm` |
| `types` | one `McCycle` / `PhyCycle` per DFI clock (the `_pN` / `_wN` signals are arrays), `Timing`, `LinkCfg` |
| `check` | `Checker`: protocol checker generic over the memory type, `Classifier` trait |
| `rules` | registry of the 55 rule IDs (`DFI6-<group>-<n>`), each with the DFI revisions that carry it (`vers`, docs/ref/dfi/versions.md) |

Separate command and data ratios (DFI 5.2 and later) are the base case: the checker places command phase `p` of cycle `n` at tick `n*L + p*L/Rc` and
data phase `q` at `n*L + q*L/Rd` with `L = lcm(Rc, Rd)`; a data-clock parameter is `L/Rd` ticks. LPDDR5 1:4 data with a 1:1 command ratio, DDR5 1:2 and
LPDDR6 1:2 command / 1:4 data are all the same code path (`mixed_ratio_grid_uses_the_common_tick` runs a 1:3 / 1:4 grid).

DDR5- and LPDDR-specific signals: `dfi_wck_cs`, `dfi_wck_en`, `dfi_wck_toggle` (rules DFI6-WCK-1..3); the two-clock CA of DDR5 (and the
2- / 4-clock LPDDR6 commands) are command-length rules DFI6-CA-1..3 with `dfi_cs` active on the first clock only (DDR5) or on every clock of the command (LPDDR6, s4.3.5.2: corrected in the LPDDR6 PHY work, the first catalogue version applied the DDR5 form to LPDDR6) and the T54 reference point at the
last word, so `tphy_wrlat` / `trddata_en` are measured from the clock of CMD2 (CMD4), not CMD1 (DFI6-WR-1, DFI6-RD-1). The low power interface is the
5.1 / 5.2 pair (control and data independent, rules LPC-1..8 and LPD-1..8 from one state machine).

## Attach plan for a device crate (DDR5 / LPDDR5 / LPDDR6 PHY)

1. **Link configuration.** Build a `LinkCfg::new(mem, cmd_ratio, data_ratio)`, set `two_n` for DDR5 2N, and fill `Timing` from the PHY: `tphy_wrlat`,
   `trddata_en`, `tphy_rdlat` (data clocks), `dfirw_length` (BL/2 plus CRC clocks of the protocol), the status / low power / update windows. `Checker::new`
   rejects `tphy_wrlat == 0` or `trddata_en == 0`.
2. **Classifier.** Implement `Classifier::classify(mem, words) -> CmdKind` for the memory's command encoding (JESD79-5 / JESD209-5 / JESD209-6), given
   the `dfi_cmdaddr` words of one command in clock order (`cmd_phases` words). The crate carries no opcode tables: they belong to the device crate.
3. **Per-clock hook.** In the PHY's DFI `step`, fill `McCycle` from the inputs it received (chip selects normalised to active high) and `PhyCycle`
   from what it drives, then `checker.step(&mc, &phy)`. At the end of a test assert `checker.violations().is_empty()`; a fault run is accepted only when
   its own rule ID is in `violations()`.
4. **Device rules.** Rules that need the memory's definition (CA parity, write / read CRC, ECC, alert windows, DBI, PRAC / ALERT, training, the
   rolling read word order, the update types) are added by the device crate to its own registry with the `DFI6-<group>-<n>` pattern, the DFI 6.0.1 section
   in the catalogue and a negative run; the generic registry is not edited by them.
5. **Composed vs fast.** As in `ddr4-dfi`: the PHY has a composed path (DFI cycles to pin events) and a DFI-level fast memory; both run under the same
   checker, and the differential test compares their results. The checker only sees DFI, so it is shared.
6. **Gaps** (listed in rules-dfi6.md): HBM4 and MRDIMM mux mode, CS geardown, the error interface rules, multi-channel replication of the interfaces (s3.14), WCK timing parameters.

## Relation to the DDR4 layer

`ddr4-dfi` implements DFI 4.0 (single `dfi_freq_ratio`, one `dfi_lp_ack`, `dfi_ctrlupd` / `dfi_phyupd`, leveling interface) with its own registry
`DFI-*`; the two catalogues do not share rule IDs. The differences that matter to a PHY author are listed in docs/ref/dfi/README.md ("Differences of
DFI 5.x"). Nothing in `crates/ddr4-dfi` depends on `crates/dfi`.

## Carcilator E2E (DDR5)

`crates/dfi-phy-carc` (not a workspace member; `Cargo.toml` is generated from `Cargo.toml.in` by `tools/dfi/build.sh`) is a CLOCKED foreign module,
`dfi_phy_carc::DfiPhy`, declared by `rtl/dfi_ref/dfi_phy.sv`: the DFI side of a `dfi-phy` model (`Ddr5Phy`, `DfiPhyModel` trait) as ports, the device model
at the pins inside, the generic DFI checker on the interface and the device checker at the pins. `rtl/dfi_ref/tb_dfi_ddr5.sv` is the independent SV DFI
controller (init handshake, MR write over the DFI, write / read traffic with a scoreboard, refresh, low power control and data, controller update, PHY
update, command and data ratio 1:2); `tools/dfi/run_all.sh <scratch>` is the gate (clean runs on four DDR5 configurations, 16 one-step DFI faults caught by
exactly their rule set, a bogus fault id that must not fire).

* Registered view: the foreign module is clocked on the DFI clock, so a PHY response computed from the inputs of clock n is on the wire in clock n + 1. The
  checker is fed what the controller could see: the inputs sampled now and the outputs driven by the previous evaluation. Its link carries `tphy_rdlat` + one
  DFI clock (defined here: the registered output stage). In the Rust-level runs (`crates/dfi-phy/tests`) the response is in the same clock.
* `x_phyupd_go` is a test pin (not DFI) that makes the PHY raise one `dfi_phyupd_req`.
* Gaps: MRR over the DFI (the read data path of a mode register read is not modelled: MRR is classified `Other`); multi-rank; the DFI error interface.
