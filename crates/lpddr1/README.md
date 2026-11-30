<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# lpddr1

The JESD209B LPDDR (mobile DDR, "LPDDR1") SDRAM device model at the pins (`docs/design/lpddr1.md`, decisions LP1-LP8): a pure Rust crate with no
dependencies. One `Device` is one component (x16 or x32, 64 Mb - 2 Gb, LPDDR200 - LPDDR400, speed bin 3-3-3 or 3-4-4). It is driven by an
event-driven pin interface, decodes every command of the truth tables, keeps the bank state, the mode registers, the data path and a sparse
four-state memory, and checks every timing parameter of Table 14 plus the protocol rules of the text, reporting each violation with its
JESD209B citation. Sources: `docs/ref/lpddr1/*.toml` compiled into `src/generated.rs` by `tools/lpddr1/gen_tables.py`; the specification itself is
never in the repository (licensed, `docs/ref/lpddr1/README.md`). No vendor model is used and there is no dependency on the `ddr4` crate.

## Using it

```rust
use lpddr1::{Config, Density, Device, PinsIn, Width};
let cfg = Config::new(Width::X32, Density::Mb512, "LPDDR400", 5000)?;   // grade as printed, operating tCK in ps
let mut dev = Device::new(cfg);
let mut pins = PinsIn::default();           // power-up: clock low, CKE low
// ... on every input change at time t (ps, never decreasing):
let out = dev.eval(t, &pins);               // DQ / DQS / TQ values + output enables
for v in dev.take_violations() { eprintln!("{v}"); }
```

`tests/common/mod.rs` is a complete minimal controller at the pins (power-up, initialization, every command, write DQS/DQ/DM waveforms, read
capture); use it as the reference for driving the model.

## Public API

| Item | What |
|---|---|
| `Config::new(width, density, "LPDDR400", tck_ps)` / `with_options` | errors: unknown grade, tCK below the grade's CL = 3 minimum or above 100 ns, 3-4-4 for LPDDR200, organisation b outside 1 Gb x32; `geometry()` (rows, columns, tREFI of Table 2), `cl_legal(cl)`, `bin_row()` |
| `Options` | `check: CheckMode` (`Report`, `Strict` = `Device::fatal()`, `Panic`), `uninit`, `bin` (3-3-3 / 3-4-4), `org_b`, `slow_slew`, `io_1v2` (JESD209A-1 drive-strength codes), `init_wait_ps` (200 us; `Options::fast_init`), the optional features `opt_cl2 opt_cl4 opt_bl16 opt_pasr opt_pasr_fine opt_tcsr internal_tcsr opt_srr opt_tq opt_ds_small opt_ds_34`, `ap_access_check`, `srr_manufacturer`, `srr_revision`, `temperature_c`, `out_delay_ps` |
| `Device` | `new(cfg)`, `eval(t_ps, &PinsIn) -> PinsOut`, `outputs()`, `violations()`, `take_violations()`, `fatal()`, `bank_state(ba)`, `open_row(ba)`, `life()`, `initialized()`, `mode_registers()`, `timings()`, `config()`, `memory()` / `memory_mut()` (backdoor), `set_temperature_c`, `flush()`, `cycles()`, `enable_trace()` |
| `PinsIn` / `PinsOut` / `Bits` | four-state pin groups (`Bits { val, unk }`, unk = X or Z). `PinsIn`: `ck, ck_n, cke, cs_n, ras_n, cas_n, we_n, ba, a (A13..A0), dq, dqs (one bit per byte lane), dm`. `PinsOut`: `dq` + `dq_oe`, `dqs` + `dqs_oe`, `tq` |
| `command` | `CaFrame`, `decode(&frame, &AddrMasks) -> Command` (Table 5; `Command::name()` = the names of `commands.toml`) |
| `mr` | `bl_code`, `cl_code`, `pasr_code`, `tcsr_code`, `ds_code(code, io_1v2)`, `ModeRegisters`, `srr_word`, `srr_rate_code` |
| `burst` | `order(bl, start, interleave)` (Table 4) |
| `Timings` | `Timings::resolve(&cfg)`: every Table 14 row for the grade/bin/slew/density/width (ps; milli-tCK for tCK-relative rows) |
| `rules` | `Rule` (62 rules, each with `name()` and `src()`), `Violation`, `classify_param(name)` (every `timing.toml` parameter -> checked rule / device output / retention) |

## The `eval` contract

* Call it on every input change with the simulation time in ps. CK and CK# may arrive in separate calls: the clock state changes when CK != CK#
  (both known). Repeated calls with identical time and pins are idempotent; time never decreases.
* Command/address/control are registered at the CK rising crossing with the values passed in that call; a pin that changes less than tIS before or
  tIH after the crossing is a violation. Write DQ/DM are registered at each edge of the byte lane's single-ended DQS (rising edges: the pair `p` near
  the clock edge n + 1 + p of the WRITE at n; falling edges: the second beat of the pair).
* CKE is sampled at each rising edge; self refresh exit is detected at the CKE pin change (asynchronous). A clock gap above 100 ns is a clock stop.
* Outputs change only at CK crossings: read DQS/DQ are produced at nominal timing (tAC = tDQSCK = 0); the SV shell adds an in-window skew and sets
  `Options::out_delay_ps` so that the device ignores the delayed reflection of its own outputs on the nets.
* No timers: durations (tRFC, the refresh interval, tRAS(max), the 200 us wait) are checked lazily at the next edge or command.

## Rules and the CHK catalogue

Every rule has a named, cited check (`rules.rs`) and a case in `tests/chk.rs` (negative one clock / ps inside the limit, positive exactly at the limit; the
test `chk_covers_every_rule` fails when a rule has none). Rules that cannot fire alone are listed in the case with the rules that necessarily fire with them
("shadowed"): `tRC` (= tRAS + tRP: fires with `tRP`), `tWPRES` (fires with `tWPRE`, implied by tDQSS max + tWPRE), `tXSR(clocks)` (fires with `tXSR`), `tSRR`
(fires with `tMRD`, the SRR is a mode register set), `tCH`/`tCL` (the period is fixed, so both fire). Clock-count limits (tMRD, tWTR, tSRR, tSRC, the
two pulses of tXSR) count rising edges; ns limits are picoseconds on the real edges.

## Tests

`kat_tables` (13: the TOML files against the compiled tables and decoders, hand-typed Table 14 / Table 4), `chk` (62 rule cases), `exact` (picosecond-exact boundaries of 15 limits plus the clock stop, BST and tTQ limits: see below), `features` (burst orders, CL/BL/type matrix, DM, truncation, auto precharge, SRR, PASR, deep power-down, clock stop, temperature,
optional features, strict/panic modes), `api` (smoke).

## Picosecond-exact limits and mutation

`tests/exact.rs` separates the two events of a limit L by exactly L ps (legal) and by L - 1 ps (bad; L + 1 for a maximum) by spreading the clock periods between them
(`Harness::squeeze`: every period stays a legal clock, so only the limit under test can fire). `tools/lpddr1/mutate.sh` offsets every limit the checker enforces
(names passed to `lps` / `lclk` in `device.rs`, listed in `tools/lpddr1/mutation-targets.txt`) by +-1 ps or +-1 clock under the `mutation` cargo feature and runs the
suites; the result is `docs/ref/lpddr1/mutation-report.md`.
