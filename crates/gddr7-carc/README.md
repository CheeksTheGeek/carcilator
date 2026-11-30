<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# gddr7-carc

The `gddr7` device model (`docs/design/gddr7.md`) as Carcilator foreign modules, in the way `ddr4-carc` wraps `ddr4`.

* `Gddr7Channel` (`gddr7_carc::Gddr7Channel`): one channel, COMBINATIONAL (no `carc_clock`); `io.time()` is the simulation time in ps, so the design must be
  `timescale 1ps/1ps`. Inputs `reset_n`, `wck_t`, `wck_c`, `ca[4:0]`, `dq[21:0]` (the resolved DQ0-9 + DQE net, 2 bits per pin); output `po[38:0]`
  (driven level per pin, output enable per pin, ERR level + enable, RCK_t / RCK_c + enable). Every output is set on every evaluation.
* **PAM3 pins in SV (defined here):** a PAM3 pin is a 2-bit level code: `11` = +1, `01` = 0, `00` = -1 (the binary column of JESD239F Table 4), `10` (the
  invalid code) = unknown. A z / x net bit reads as unknown. NRZ pins use `11` / `00`. The shell (`tools/gddr7/gen_shell.py`) exposes `inout [19:0] DQ_LV`,
  `inout [1:0] DQE_LV`, `output [1:0] ERR_LV`, plus `RESET_n`, `WCK_t`, `WCK_c`, `CA[4:0]`, `RCK_t`, `RCK_c`.
* `Gddr7Codec`: a combinational testbench helper (PAM3 burst encoder / decoder with CRC, command frame composer with CABI / CAPAR) so that an SV controller does not
  re-implement the 11b7S table, CRC-9 or Table 75.
* `src/bin/gddr7_params.rs`: the controller's parameter include (resolved limits in nCK4 of the defined-here profile, latencies, MR opcodes).

Parameters of the channel: `TWCK_PS`, `DENSITY_GB`, `FAST_INIT_PS` (shortened tINIT1 / tINIT2, 0 = 200 us / 4 ms). Plusargs: `+GDDR7_STRICT`, `+GDDR7_QUIET`,
`+GDDR7_UNINIT=x|zero|<hex>`, `+GDDR7_PRINT_PER_RULE=<n>`. Violations print as `GDDR7 VIOLATION [<instance>] GDDR7 <rule> violated at ...`; at the end
`GDDR7 DEVICE-DETECTED: CRC(error) <a> PARITY(error) <b>` (the errors a test injects on purpose, not counted as violations), `GDDR7 ECC: ...` and `GDDR7 VIOLATIONS: <n>`.

## E2E-GDDR7 (`tools/gddr7/run_all.sh <scratch dir>`)

`rtl/gddr7_ref_ctrl/tb_gddr7.sv`: power-up per §3.1 (RESET_n + straps, WCK at 1 GHz, CA training, CATX, CSP), MR1-4 / MR12 / MR15 (CAPAR) / MR0 (PAM3, read and write CRC), WCK at the
operating rate, FIFO data training (LDFF x 32, RDTR), 16 limit sequences (one per controller rule, every wait at exactly the rule's limit; `+NEG=<id>` shortens that one by one nCK4),
random traffic with a scoreboard (write / read, auto precharge, REFab / REFpb sets, power-down and self refresh excursions, one injected write CRC error and one injected CA parity
error, both checked on ERR). Default matrix: 16 Gb tWCK 143 ps, 12 Gb 167 ps, 8 Gb 200 ps, 32 Gb 250 ps.

Foreign-module facts (as for ddr4-carc): every output must be set on every evaluation; `inout` connections must be whole nets; `Drop` runs at `$finish` (the summary lines rely on it).
