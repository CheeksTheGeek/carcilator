<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# lpddr5

The JESD209-5C LPDDR5 / LPDDR5X SDRAM device model at the pins (`docs/design/lpddr5.md`, decisions LD1-LD9): a pure Rust crate, no simulator and no
dependencies. One `Device` is one component (x16, or x8 byte mode; 2-32 Gb; LPDDR5 5500 / 6400, LPDDR5X 7500 / 8533; WCK:CK 2:1 and 4:1; BG, 8B and 16B
bank architectures). It is driven by an event-driven pin interface, decodes every command of Table 201, keeps the bank, WCK2CK synchronization and power
state, the mode registers with their three frequency set point copies, the data path and a sparse memory, and checks every timing rule, reporting each
violation with its JESD209-5C citation.

Sources: `docs/ref/lpddr5/*.toml` (machine-readable extraction of JESD209-5C) compiled into `src/generated.rs` by `tools/lpddr5/gen_tables.py`; the link
ECC matrices of Tables 331 / 332 into `src/ecc_tables.rs` by `tools/lpddr5/gen_ecc.py`. The specification itself is never in the repository.

```rust
use lpddr5::{Config, Device, Kind, PinsIn, Width};
let cfg = Config::new(Kind::L5, Width::X16, 16, 1250, 6400)?;   // kind, width, density Gb, tCK ps, speed grade Mbps
let mut dev = Device::new(cfg);
let mut pins = PinsIn::default();            // power-on: RESET_n low
// on every input change at time t (ps):
let out = dev.eval(t, &pins);                // DQ / DMI / RDQS values + output enables
for v in dev.take_violations() { eprintln!("{v}"); }
```

## Modules

| Module | What |
|---|---|
| `command`, `encode` | Table 201 / 202 decode and its inverse. |
| `timing` | `Config`, `Options` (check mode, uninitialised-cell value, `init_div`, RFM figures), `Mode`, `Timings::resolve` (every timing.toml limit in nCK of the current clock), `bl_n` (Table 339). |
| `mr` | Mode registers with the three FSP copies (Table 254), field accessors, WL / RL / nWR decoding (Tables 63, 65, 66), the Tables 12 / 13 combinations, `codes_for_rate`. |
| `device`, `exec`, `power`, `modereg`, `burst`, `train` | The device: clock and command sampling, ACT / PRE / RD / WR / MWR / CAS / MPC, refresh and RFM, power states and initialization, MRW / MRR / FSP, DBI / DMI / link ECC / data path, CBT / WCK2CK leveling / RDC / FIFO. |
| `rules` | The 88 named `Rule`s with their JESD209-5C source and `classify_param` (every `timing.toml` name). |
| `ecc` | Link ECC encode / decode (Tables 331 / 332). |
| `memory` | Sparse four-state memory. |
| `mutation` (feature) | Test-only: `LPDDR5_MUTATE=param|rule|lit:<name>:+-1` offsets one limit of the checker (`tools/lpddr5/mutate.sh`). |

## Tests

`tests/kat_decode.rs` (Table 201 rows, Table 202, encode / decode), `tests/kat_tables.rs` (catalogue gate, link ECC, Table 339, tables), `tests/scenario.rs` and
`tests/features.rs` (pin-level scenarios with the bench of `tests/common`), `tests/chk.rs` + `tests/chkb` (CHK gate: every rule has a scenario that violates it
by one step and one that sits at the limit; fails when a rule has neither).
