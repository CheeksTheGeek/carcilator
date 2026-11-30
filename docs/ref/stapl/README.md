<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# Jam player (`crates/stapl`): sources and "defined here" choices

`crates/stapl` plays Jam programs over the `periph` JTAG driver. The PDFs are kept outside git in `/mnt/ssd/carc-models-specs/stapl/` (text copies
made with `pdftotext -layout` from `/root/hw-specs/jtag-stapl/`).

## Sources

| Document | Used for |
|----------|----------|
| "Jam Programming & Test Language Specification", version 0.9 (8 Jul 1997, Altera, preliminary) | the whole language: statements, data formats (BIN, HEX, RLC, ACA), expressions, the 16 JTAG state names, Table 14 state paths, NOTE / init-list / EXPORT conventions, appendix A examples, appendix B CRC |
| "Altera Jam Player User Guide" | the entry points (`jam_execute`, `jam_check_crc`, `jam_get_note`), the callbacks (`jam_jtag_io`, `jam_delay`, `jam_message`, `jam_export`), the init list `name=value` |
| Altera AN 425 | only context: the byte-code `.jbc` format is **not documented** in it |

## Not supported (gaps)

* **`.jbc` byte code**: no file available documents the format, so no player was written (AN 425 only describes running it).
* **STAPL (JESD71 / Jam STAPL 1.x/2.0)**: the `ACTION` / `PROCEDURE` / `DATA` language of current Quartus `.jam` files is a different language from the one
  in the 0.9 specification; none of its documents were provided.
* `VECTOR` / `VMAP` (non-JTAG signals): the Altera player does not support them either.

## Entry points

`stapl::execute(src, init_list, &mut jtag) -> Outcome` (exit code, error and line, PRINT messages, EXPORTs, clock and delay counts),
`check_crc(src) -> (expected, actual)`, `get_notes(src)`, `get_note(src, key)`. The hardware is the trait `JamJtag { clocks, delay_us }`
(`RigJtag` over `periph::jtag::Rig`; the Carcilator host `crates/stapl-carc::JamHost` over pins). `Outcome::error` is a `JamError`
(codes defined here: the Altera header `jamexprt.h` is not available).

## "Defined here" choices (where the 0.9 text is silent or ambiguous)

* **Array data.** BIN: first character is element 0 (the specification's IDCODE example is written LSB first on the left). HEX: the string is a number, the last
  digit holds elements 0 to 3. RLC and ACA decoding follow the described layouts; the RLC example `J2gR1My@x_Vl@NpvTs@h2` decodes to the 256 elements it declares
  (170 constant ones + an 86-bit random block). ACA: the six-bit characters are packed least significant bit first into bytes, the stream is a 4-byte little-endian
  length followed by sections read LSB first (literal: `0` + 3 bytes; repeat: `1` + N offset bits, N = bit length of the bytes produced so far, at most 13, + a length
  byte); this reproduces the byte table 3 of the specification (`abcdefabcdefghijkldefabc`). The ACA example string `hd30000t@ztV` of the specification does not decode
  to 128 bits under any packing tried (its text has other typos), so it is not used as a test.
* **Ranges.** `a[x..y]` is the inclusive index range between the two bounds, shifted in increasing index order whichever bound is written first (`add[14..0]` and
  `add[0..14]` are the same 15 bits). The range length must equal the scan length (an error otherwise, as for a literal array of the wrong size). A hexadecimal
  literal (`0FF`) may have up to seven more bits than the scan length when they are all zero.
* **Expressions.** The literals 0 and 1 are Integer or Boolean by context; no other conversion. `&`, `^`, `|`, `<<`, `>>` are integer only, `&&`, `||`, `!` Boolean only,
  `==` / `!=` either (same type). Integers wrap at 32 bits; division truncates toward zero; a shift count outside 0..31 is an error. `CEIL` / `FLOOR` of a division,
  `SQRT` or `LOG2` round that operation (the specification says `CEIL` rounds a division result up); of anything else they are the identity. `LOG2` rounds up,
  `SQRT` down.
* **FOR / NEXT.** The body runs once before the first test (the test is made at NEXT, "the terminating condition is evaluated" there); the terminal value and the
  STEP are evaluated again at every NEXT. A step of 0 is an error. `-2147483648` is a literal.
* **Program flow.** GOTO / CALL labels are looked up in the whole program (the "search ahead" of the text gives the same result); a duplicate label is an error before
  the program starts. A missing EXIT is an error (`NoExit`); executing a `CRC` statement is an error. An init-list entry overrides a scalar's initial value; an entry
  that names nothing is ignored.
* **TAP state.** The state at the start of a program is unknown: the first use of the TAP forces Test-Logic-Reset with five TMS-high clocks (a first `STATE RESET`
  is just those). After that every move follows Table 14 (the shortest path; a stable state to itself is one clock, TMS 0, or 1 in Test-Logic-Reset). `STATE a b c...`
  moves to `a` along the shortest path and then one clock per further state, which must be adjacent. A scan from Pause or Exit2 re-enters Shift without Capture
  (the shortest path), so `DRSTOP DRPAUSE` lets a long scan be split in pieces; `IDLE` (default) re-captures every time. `IRSTOP` / `DRSTOP` accept IDLE, RESET,
  DRPAUSE, IRPAUSE. `WAIT`: the wait state must be stable (default IDLE), cycles clock in it, the end state defaults to IDLE (`WAIT DRSELECT` style ends are accepted).
* **Padding.** `PADDING` ones are shifted before (first, so they end in the device next to TDO) and after the data; captured data excludes them; COMPARE sees only the data.
* **TDO sampling.** `clocks()` returns the TDO level at the rising edge of each clock (before the clock's effect), the convention of `periph::jtag::Driver`; with it a
  scan returns the captured register LSB first.
* **COMPARE.** TRUE iff every bit whose mask bit is 1 equals the compare bit; CAPTURE needs a writable (not initialised) array.
* **WAIT USEC.** `JamJtag::delay_us`: the Carcilator host waits for that much simulated time without clocking TCK.

## Tests

`cargo test -p stapl`: `tests/lang.rs` (language, every instruction / operator / format / error, TMS sequences), `tests/hw.rs` (programs against the `periph` TAP model
and its pin checker, including the end-to-end programs of `rtl/stapl_ref/jam`), unit tests of the data formats and CRC. Carcilator: `tools/stapl/run_all.sh`
(see the header for the outcome kinds): the same programs against `rtl/periph_ref/jtag_tap.sv` (and a model TAP behind it).
