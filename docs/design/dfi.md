<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->

# DFI 5.x / 6.0: the generic `dfi` crate and how a device PHY attaches

Scope: DDR5, LPDDR5, LPDDR6 (device crates `crates/ddr5`, `crates/lpddr5`, `crates/lpddr6`; their DFI PHYs are `crates/dfi-phy`, below). DDR4 stays in `crates/ddr4-dfi` against DFI 4.0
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

## PHYs (`crates/dfi-phy`) and the Carcilator E2E

| PHY | memory (device crate) | CA mapping | ratios (command / data) | what is "defined here" |
|---|---|---|---|---|
| `ddr5::Ddr5Phy` | DDR5 1N, one rank (`crates/ddr5`) | T18, 14 bit SDR per command clock | 1:2 / 1:2 | `tphy_wrlat = WL - 16`, `trddata_en = RL - 1`, `tphy_rdlat` 3 |
| `lpddr5::Lpddr5Phy` | LPDDR5 x16, BL16 (`crates/lpddr5`) | T15: `[6:0]` CA at the rising edge, `[13:7]` at the falling edge, one command = one command clock | 1:1 / 1:2, 1:1 / 1:4, 1:2 / 1:4 (WCK:CK 2:1, 4:1, 2:1) | `tphy_wrlat = WL * ckr - (Rd + 9)`, `trddata_en = RL * ckr`, `tphy_rdlat = (Rc - 1) * ckr`, bank architecture BG at 4:1 and 16B at 2:1 (Tables 12 / 13) |
| `lpddr6::Lpddr6Phy` | LPDDR6 DDR command mode, one sub-channel, BL24 (`crates/lpddr6`) | T16: `[3:0]` rising, `[7:4]` falling, one command = two command clocks with `dfi_cs` in both, reference clock = CMD2 (T54) | 1:1 / 1:2, 1:2 / 1:4 | the packet (below), `tphy_wrlat = 2 * WL - (Rd + 13)`, `trddata_en = 2 * RL`, `tphy_rdlat = (2 + 2 * RL) mod Rd` at 1:2 / 1:4 |

All of them run the memory power-up and mode register programming themselves (PHY independent boot, s4.2), drive the WCK in the state of `dfi_wck_en` /
`dfi_wck_toggle` of the data phase that covers the WCK cycle (6.0.1 encoding: docs/ref/dfi/versions.md, "WCK toggle encoding"), return read words in the rolling
order of s4.8.4 (up to `Rd` words per DFI clock, the first word on the word of the pointer), and acknowledge the handshakes one clock after they see the request
(`Handshakes`). Each has a Rust E2E (`crates/dfi-phy/tests/*_e2e.rs`): a clean run with both checkers silent and the data back, one-step faults caught by exactly their rule.

**LPDDR6 and DFI 6.0.1.** DFI 6.0.1 does define LPDDR6: the CA bus mapping (s3.1.2.2, T16 / T17), the command timing reference (T54), the 1:1 / 1:2 and 1:2 / 1:4 diagrams
(s4.3.5.2, F31 to F38), WCK control (F88, F89), CK synchronization (s4.20), ECC / EDC errors (the feature list T3). It does NOT define a data packet: `dfi_wrdata` / `dfi_rddata` are
"DFI Data Width" buses with side bands (T28, T31), the only "packet" in the text is the DDR5 data buffer link CRC packet (F3), and no clause maps the 12 DQ x 24 beat packet of
JESD209-6 s2.4.2 onto them. Defined here: the controller forms the packet (`lpddr6::packet`) and a data phase carries two beats in pin order; the PHY does not
interpret it. The 6.0.1 text says "CS is driven high for 2 DFI command cycles" for LPDDR6 (not the first clock only as for DDR5): rule DFI6-CA-1 follows it.

**WCK at the pins (DFI6-WCK-3).** The specification relates the WCK to the command (`tphy_wcklat`, F86 to F89), not to the data enable. A PHY that holds the write data
(the enable runs ahead of the pins by its lead) therefore needs the WCK later than the enable: `Timing::wck_wr_lead` / `wck_rd_lead` say by how many data clocks (0 for DDR5
and by default); the checker requires `dfi_wck_en` in the data clock in which each enabled data clock is at the pins.

## Carcilator E2E

`crates/dfi-phy-carc` (not a workspace member; `Cargo.toml` is generated from `Cargo.toml.in` by `tools/dfi/build.sh`) is a CLOCKED foreign module,
`dfi_phy_carc::DfiPhy`, declared by `rtl/dfi_ref/dfi_phy.sv`: the DFI side of a `dfi-phy` model (`DfiPhyModel` trait) as ports, the device model at the pins inside, the generic
DFI checker on the interface and the device checker at the pins. `rtl/dfi_ref/tb_dfi_{ddr5,lpddr5,lpddr6}.sv` are the independent SV DFI controllers (init handshake, MR write over the
DFI, write / read traffic with a scoreboard, refresh, WCK control, low power control and data, controller update, PHY update, every ratio of the table);
`tools/dfi/run_all.sh <scratch>` is the gate: clean runs on 4 DDR5, 3 LPDDR5 and 2 LPDDR6 configurations with both violation counters 0 and the checker's command / write / read
counts equal to the traffic, one-step DFI faults (+NEG=<id>) caught by exactly their rule set (the second rule of a pair is the same fault seen by the pairing rule), the 5.x WCK
toggle encoding at 2:1 (no DFI rule, the device reports), and a bogus fault id that must not fire.

* Registered view: the foreign module is clocked on the DFI clock, so a PHY response computed from the inputs of clock n is on the wire in clock n + 1. The checker is fed what
  the controller could see: the inputs sampled now and the outputs driven by the previous evaluation. Its link carries `tphy_rdlat` + one DFI clock (defined here: the registered
  output stage). In the Rust-level runs the response is in the same clock.
* `x_phyupd_go` is a test pin (not DFI) that makes the PHY raise one `dfi_phyupd_req`.
* More gaps: `dfi_wck_cs` is driven by the controllers but neither acted on by the PHYs nor checked; the controllers drive only STATIC_LOW (disabled) and FULL_TOGGLE, never the
  HALF_TOGGLE / STATIC_HIGH steps of the F86 sequence; the LPDDR PHYs do not re-initialize their read word pointer on the four s4.8.4 events (their bursts keep it at 0).
* Gaps: MRR over the DFI (the read data of a mode register read is not modelled: MRR is classified `Other`); multi-rank; the DFI error interface; LPDDR6 SDR command mode, the
  non-target write (CS low in the second clock), sub-channel 1 and the LPDDR6 CK synchronization rule (s4.3.5.2 "even cycle"); LPDDR5 write link ECC, BL32, MWR.
