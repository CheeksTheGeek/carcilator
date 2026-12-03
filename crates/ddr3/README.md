<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# ddr3

JESD79-3F (July 2012) DDR3 SDRAM device model at the pins; design in `docs/design/ddr3.md`, data in `docs/ref/ddr3/`. Built like `ddr4` (same structure, no code shared).

## API
`Device::new(Config)`; `Device::eval(t_ps, &PinsIn) -> PinsOut` on every input change (idempotent per (t, pins); the bidirectional DQ/DQS pins are the resolved nets). `violations()`, `take_violations()`,
`fatal()` (CheckMode), `timings()` (pristine), `latency()`, `mode_registers()`, `memory()` / `memory_mut()` (backdoor), `odt_state()`, `wl_state()`, `mpr_state()`, `set_eye(EyeCfg)` (DD9 tDS/tDH with slew derating),
`Config::new(width, density, "DDR3-1600K", tck_ps)`, `Config::new_dll_off` (DLL-off clock, §4.5).

## Rules
`rules.rs`: every check is a named `Rule` with its JESD79-3F citation; `Owner::Core` rules are checked on the controller's pins (CHK suite: a negative test one nCK / ps inside the limit that reports exactly that rule and an at-limit positive that reports nothing, run again under the eval-stress contract), `Owner::Produced` rules are device outputs produced at a nominal inside the printed window (`features::NOMINAL_*`, tested by `produced_rules_nominals_inside_windows`).

### Shadowed rules (listed per case in `tests/chk.rs`)
* tRC always fires with tRP (nRC = nRAS + nRP for every bin and clock: `trc_equals_tras_plus_trp`).
* tDSS / tDSH are implied by tDQSS + tDQSH (0.27 + 0.55 = 1 - 0.18, 0.18 + ... ): they fire only together with tDQSH / tDQSL; the positive test is the tightest legal waveform (1 ps inside).
* tRTW (write overlapping read data) also reports tWPRE because the device drives DQS during the write preamble window; tXSDLL (RD before the DLL is locked after SRX) also reports tDLLK; tMPRR also reports STATE (the burst is still in the postamble).
* tACTPDEN, tPRPDEN, tREFPDEN are 1 nCK: the earlier edge is the command itself, there is no negative test (`chk_positive_only_rules`).

## Gaps (not modelled, listed in the ledger)
* tANPD / the Table 19 synchronous-asynchronous ODT transition windows around power-down entry/exit and after REF: ODT is synchronous except while in slow-exit precharge power down or DLL off, where the tAONPD/tAOFPD minimum (rounded up to clocks) is used.
* tCK(DLL_OFF) is checked at the MR1 write (DLL off needs tCK >= 8 ns); the DLL-off output timing tDQSCK(DLL_off) is vendor specific and produced as 0.
* tVAC (Tables 75/81) cannot be checked on a digital pin; tIS/tIH use the base value at the reference slew (no CA slew input), tDS/tDH use `EyeCfg` slews (defined here).
* A frequency change in precharge power down is accepted when ODT is low; the model keeps the configured tCK for its latency arithmetic.
* The first write / write leveling 512 nCK after SRX (Table 6 note 9) is not separately enforced beyond tXSDLL for RD and ODT.

## Addenda (optional, add-only)
`Options::standard` (JESD79-3-1A.01 DDR3L, JESD79-3-2 DDR3U), `Device::set_supply_mv`, and `stack::Stack3ds` (JESD79-3-3 3D stacked DDR3, 2H/4H/8H) with their own `AddRule` registry; the defaults and the `Rule` catalogue are unchanged. See `docs/ref/ddr3/addenda.md`, `tests/addenda.rs`, `tools/ddr3/gen_addenda.py`.
