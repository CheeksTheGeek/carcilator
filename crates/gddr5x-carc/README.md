<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# gddr5x-carc

The `gddr5x` device model as a Carcilator foreign module, `gddr5x_carc::Gddr5xDevice` (same structure as `gddr5-carc`; no CS_n, ten address pins, `WCK01_q` / `WCK23_q`
simulation pins for the QDR quarter phase, tied low in DDR mode).

* `tools/gddr5x/gen_shell.py`, `tools/gddr5x/build.sh`, `tools/gddr5x/run_all.sh`, reference controller `rtl/gddr5x_ref_ctrl/tb_gddr5x.sv`, params tool `src/bin/gddr5x_params.rs`.
* Parameters: `WIDTH`, `MF`, `DENS_IDX` (0..4 = 4, 6, 8, 12, 16 Gb), `GRADE_IDX` (Q10..Q14, defined here), `TCK_PS`, `TIME_UNIT_FS`, `FAST_INIT_PS`, `REQUIRE_TRAINING`.
* Plusargs: `+GDDR5X_STRICT`, `+GDDR5X_QUIET`, `+GDDR5X_UNINIT=x|zero|<hex>`. Output lines: `GDDR5X VIOLATION`, `GDDR5X RULE-COUNT`, `GDDR5X VIOLATIONS: <n>`.
* DDR and QDR operating modes (MR8 A9); in QDR mode the controller drives the `WCK01_q` / `WCK23_q` simulation pins (WCK delayed by tCK / 8); see `docs/ref/gddr5x/README.md`, "Gaps".
