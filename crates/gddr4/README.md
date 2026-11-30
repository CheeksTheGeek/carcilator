<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# gddr4

The JEDEC 3.11.5.8 R16.01 GDDR4 SGRAM device model at the pins (`docs/design/gddr4.md`, decisions GD1-GD9): a pure Rust crate, no simulator and
no dependencies. One `Device` is one x32 component (256 Mb / 512 Mb / 1 Gb, 2 KB or 4 KB page, GDDR4-2000..3200). It is driven by an
event-driven pin interface, decodes every command of Table 5, keeps the bank and device state, the four mode registers, the data path
(read bursts with RDQS, write bursts on WDQS, DM, AC / DC data bus inversion in both directions), a sparse four-state memory, the vendor ID and
parity functions, the termination state, the mirror function and the boundary scan, and checks every timing and protocol rule, reporting each
violation with its citation.

```rust
let cfg = Config::new(Density::Gb1, Page::Kb2, "GDDR4-3200", 625)?;
let mut dev = Device::new(cfg);
let out: PinsOut = dev.eval(t_ps, &pins);      // on every input change
for v in dev.take_violations() { println!("{v}"); }
```

* `eval` contract: `t_ps` never decreases. Commands are sampled at CK rising edges (CK crossing CK#), two cycles per command (Table 3 address
  multiplexing); write data at both edges of each lane's WDQS; the outputs (DQ, DM = read DBI flag, RDQS, PERR#, the SOUT scan output and the
  informational termination state) change at CK edges (rising and falling: one read beat per half clock) and are held between evaluations.
  Read skew (tAC, tDQSCK, tDQSQ) is nominal zero: the shell delays outputs.
* Pins are named by their function with MF low (Table 26); with MF high the device reads the mirrored ball.
* Four-state: X on a sampled pin is a reported violation and the access's data becomes X; unwritten cells read X (`Options::uninit`).
* `Options`: `check` (report / strict), `uninit`, `vendor_id` / `revision`, shortened power-up waits (`fast_init`), `rq_ohm`, `power_up_dqterm`,
  `tac_off_ps`, `tfaw`.
* The standard has no AC numbers: `kind = "defined"` rows of `docs/ref/gddr4/timing.toml` are defined here; the speed bins too. See
  `docs/ref/gddr4/README.md`. Tables are generated: `python3 tools/gddr4/gen_timing.py` (timing.toml) and `tools/gddr4/gen_tables.py`
  (`src/generated.rs`); the `generated_matches_sources` test fails when a TOML changed without regeneration.

## Layout

| File | Contents |
|---|---|
| `src/device.rs` | the device: clock, initialization, command sampling, bank FSM, data path, DBI, parity, vendor ID, termination, scan, checks |
| `src/rules.rs` | the rule registry (`Rule`, basis Spec / Formula / Defined, citation) and `classify_param` (the catalogue gate) |
| `src/timing.rs` | `Timings::resolve`: parameters at a clock period in nCK (round up, s6.6) |
| `src/mr.rs` | MR / EMR / EMR2 / EMR3 decode and encode helpers |
| `src/command.rs` | Table 5 decode, Table 3 address cycles |
| `src/config.rs`, `pins.rs`, `memory.rs` | configuration (Table 4 geometry), pin sets, sparse memory |
| `src/mutation.rs` | the test-only mutation hook (cargo feature `mutation`, `tools/gddr4/mutate.sh`) |

## Tests (`cargo test -p gddr4`)

* `kat.rs` KAT: generated tables vs the TOML sources, timing resolution per bin vs `timing.toml`, MR codes, command decode, Table 4 geometry,
  the catalogue gate (every timing parameter classified, every rule referenced by a test).
* `chk.rs`, `chk_data.rs`, `chk_power.rs`, `scan.rs` CHK: per rule, one clock / ps under the limit reports exactly that rule, at the limit nothing.
* `scenario.rs`, `matrix.rs`: read / write data, strobes, DBI, DLL off, power-down / self refresh, vendor ID, parity, termination, mirror;
  every bin x density / page option at the extreme addresses.
