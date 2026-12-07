# HBM3 DRAM channel model at the pins

Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.

Source of truth: JEDEC JESD238B.01 (April 2025, owner-supplied, kept outside git at /mnt/ssd/carc-models-specs/hbm3/; never committed).
JESD238 (2022) was compared; differences are recorded in docs/ref/hbm3 (`rev_a`). Extracted, cited data: docs/ref/hbm3
(timing.toml per data rate 4.8-8.0 Gb/s, commands.toml with separate row and column truth tables, mode_registers.toml, vendor_profile.toml,
features.md, pinout.md, ieee1500.md, README.md with Resolved / UNRESOLVED). Everything is written from the specification; no vendor model is used.

## What it is for

A user's HBM3 memory controller (the channel side of an HBM3 PHY or the logic behind a pseudo-channel interface) drives one HBM3 channel at
the pins. This model is the DRAM side: one `Channel` is one of the up to 16 independent channels of a stack, with its two pseudo channels,
the separate row bus R[9:0] and column bus C[7:0], banks and stack IDs, refresh (all-bank, per-bank, RFM/ARFM), on-die ECC with severity
reporting and ECS, DBI, CA and data parity, WDQS/RDQS, training hooks, temperature reporting, power-down and self refresh.

## Decisions

**HD1. Crates.** `hbm3` (pure Rust: `Channel::eval(t_ps, &PinsIn) -> PinsOut`, no simulator dependency) and `hbm3-carc` (the Carcilator
foreign module, plusargs). One module instance = one channel; a stack is up to 16 instances.

**HD2. Event-driven pin model.** The foreign module is combinational (evaluated on every input change, `io.time()` supplies the time). The
device detects CK crossings itself, samples R and C on BOTH CK edges (DDR command buses; every command is a sequence of half-cycle beats:
ACT = R F R, column commands = R F), and detects WDQS crossings, sampling write DQ/DBI/ECC/DPAR at them and producing read RDQS/DQ at them
(§6.3.3.2: RDQS is generated from WDQS). All sequencing limits are counted in half cycles (`hc`, one per CK edge) and resolved once per
configuration and mode-register state (`timing.rs`, the single source of every gap limit; the tests derive their boundaries from
`Channel::limit_hc`).

**HD3. Strobe grid.** The strobe is a clock with one edge per UI (tCK/4). Every burst owns a grid of slots `anchor + s x UI`: write
anchor = WRITE rising beat + (WL-1) tCK, 16 slots (4 preamble, 8 data, 4 postamble); read anchor = READ + (RL-2) tCK, 20 slots (8 WDQS
preamble, 8 data, 4 postamble; RDQS = slots 4..20, the first data bit at slot 8). With parity (WPAR/RPAR) a second copy of the grid shifted
by PL tCK carries the DPAR bits. Preamble, data and postamble are all toggles, so back-to-back bursts merge into one continuous grid. An
edge is matched to the grid of every burst; residual off the nominal grid beyond +-Min(200 ps, 0.2 tCK) is `tDQSS`; a missing edge inside a
grid is `tWPRE1/2`, `tWPST1/2` or `WDQS(edge)` by region; an edge before/after a grid is a preamble/postamble that is too long; an edge
with no grid is `WDQS(edge)`. The WDQS-DQ unmatched path is modelled as centred: DQ must not change within +-0.15 UI of a sampling edge
(`tDIVW` 0.30 UI, mapping DEFINED HERE) and no data pin pulse may be shorter than 0.55 UI (`tDIPW`).

**HD4. Four-state.** X/Z on a sampled R/C/APAR/ARFU pin, on DQ/DBI/ECC/DPAR inside a write burst, or on CK/RESET_n is a reported error.
Unwritten cells read X (configurable to zero or a pattern); a write with unknown bits stores unknown bits; an incomplete write burst stores
X in the missing UIs.

**HD5. Vendor profile.** JESD238B.01 Table 93 prints tRC, tRAS, tRCDRD, tRCDWR, tRRDL, tRRDS, tFAW, tRTP, tRP, tWR, tCCDR, tWTRL, tWTRS,
tMOD, tMRD, tVREFD, tPARAC, tPARDQ, tXSMRSF ... empty (vendor datasheet). `hbm3::Vendor` carries them; its defaults
(docs/ref/hbm3/vendor_profile.toml) are DEFINED HERE, legal against every relation the standard prints (tRAS 30 ns fits MR4 <= 63 nCK at
8 Gb/s) and are not any vendor's. Rules built on one are flagged `vendor` in the catalogue. Operating tCK is a configuration value >= the
bin's tCK(min), a multiple of 4 ps (UI integral).

**HD6. ECC.** Symbol size, H matrix and codeword count are implementation specific (§6.9.2). DEFINED HERE: a 272-bit word per column access
(256 data + 16 meta data), 16-bit symbols; a fault pattern (fault-injection API) is classified NE / CEs (one bit) / CEm (several bits in one
symbol) / UE; reads correct NE/CEs/CEm and pass UE through, severity on SEV[1:0] UI 4-7 (Table 59) when SEVR, CEs only when ERRCNT > ERRTH;
ECS (REFab with MR9 OP4, self refresh with OP5) scrubs a configured number of stored codewords per step and logs per class.

**HD7. Rules.** Every check is a named `Rule` with a JESD238B.01 citation (`rules.rs`); 98 rules (96 core, 2 device-detected errors:
`CA_PARITY(error)`, `DATA_PARITY(error)` reported on AERR/DERR and counted apart from violations). Violations are reported (default) or
fatal (`CheckMode::Strict`).

## Gates

* KAT-HBM3 (tests/kat.rs): every timing.toml parameter is classified, rate rows and density tables match the TOML, command truth tables
  decode (every table row, symbolic bits filled pseudo-randomly), reserved encodings are rejected, rounding per data rate, DBI Table 29,
  ECC severities, CA parity, mode register accessors.
* CHK-HBM3 (tests/chk_a.rs, chk_b.rs, catalogue.rs): each rule has a negative run one lattice step inside its limit and a positive run at
  the limit; rules the half-cycle lattice cannot undershoot are listed with the reason.
* E2E-HBM3 (tools/hbm3/run_all.sh): the SV reference controller (rtl/hbm3_ref_ctrl) drives the model under Carcilator: initialization, MR
  setup, random traffic on both pseudo channels with refresh, power-down; scoreboard; 0 violations at several data rates; a one-step
  negative run per controller rule caught by exactly that rule.
* Mutation (tools/hbm3/mutate.sh): every limit of the checker offset by one half cycle / one ps step; 0 unexplained survivors.
