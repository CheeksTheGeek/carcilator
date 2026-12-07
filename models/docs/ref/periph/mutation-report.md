<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# Peripheral checkers (crates/periph: I2C, SPI, UART, JTAG): mutation report

Method as in `docs/ref/usb2/mutation-report.md` (`tools/mutate/mutate.py`: report statement removed, guard inverted, literals +-1, comparisons moved to their
boundary twin, `&&` / `||` swapped; one build and `cargo test --release -p periph` per mutant). Files: `i2c/checker.rs`, `spi/checker.rs`, `uart/checker.rs`,
`jtag/checker.rs`.

## Result

| run | mutants | not compiled | killed | explained (equivalent) | unexplained |
|---|---|---|---|---|---|
| first run (the per-rule negatives only) | 215 | 1 | 177 | | 37 |
| after the new tests | 215 | 1 | 211 | 3 | **0** |

The first run showed what the one-negative-per-rule suites leave free: every limit was tested only at a coarse distance (a duty cycle at 200 ps from its limit, a
tolerance with the 16x tick and the ppm term indistinguishable). New tests, one file per protocol (`i2c_boundary.rs`, `spi_boundary.rs`, `uart_boundary.rs`,
`jtag_boundary.rs`):

* I2C: the Hs-mode HIGH : LOW ratio is exactly 5/8 inclusive; the acknowledge slot (clock pulse 8 mod 9) decides between tVD;ACK and tVD;DAT at every byte, not only
  the first; clocks on an idle bus decode nothing; a repeated START inside a byte is a byte-length violation.
* SPI: the duty limit and the minimum period at 1 ps (the period is measured between rising edges, not falling ones); the tSHCH window against the
  clock-while-deselected rule; contention on every lane; the /WP set-up check (tWHSL) with zero and non-zero limits.
* UART: the stop-time and break slack (one 16x tick plus `tol_ppm` of the frame, integer arithmetic) to the picosecond for two bit times chosen so that the
  `/ 16` and `/ 1_000_000` constants cannot be mis-written; the bit-boundary tolerance inclusive.
* JTAG: what counts as an observable TDO change while TCK is high (the enable, and the value only while enabled); only the first two IR capture bits are judged.

No checker defect was found.

## Equivalent mutants (3)

| site | mutant | reason |
|---|---|---|
| `i2c/checker.rs:206` | `self.pulses > 0` -> `>= 0` | `scl_fall` runs with `pulses == 0 && !start_in_phase` never: a START sets `start_in_phase`, the first SCL fall after it clears it, and every later fall follows a rise, which counts a pulse. |
| `spi/checker.rs:299` | `cfg.tshch > 0` -> `>= 0` | With `tshch == 0` the condition `t - r < 0` on an unsigned difference is never true, so the guard changes nothing. |
| `uart/checker.rs:128` | `in_frame = t < s + frame_len` -> `<=` | At `t == s + frame_len` the stop bit's sampling point (9.5 bit times) has passed, so `decoded` is already true and `!in_frame \|\| decoded` is true either way. |

One mutant did not compile and is not counted.
