# v9-xseq: the cluster slow sequence at a fraction of its cost (lane v9-xseq, 2026-11-16)

Base 688e0dde. Fixture: Servant qerv dhry `+iterations=1500`, LRM default, CPU 7 (23 idle), interleaved, min / median of 5.

## What the slow sequence is made of (step 1)

Cycle profile (`perf record -e cycles:u`, 300 iterations, base): `dw0` 25 %, `crun0` 14.5 %, `static_eval` 6 %, `dc12_x`+`dc6_x`+`dc11_x`+`dc9_x` 11.7 %,
`xflip` **3 %** (2.1 G cycles per 1500 iterations, about 46 cycles per flip: far more than its 2 % of the instructions), `u0_*_s` ~6 %.
`dc12_x` is 973 instructions, almost all straight-line inlined `_f` bodies; what is not work is: 6 pushes + 15 `ox` zero-inits (~25 instr),
one entry guard per unit, the snapshot/compare of the outputs. Entry guards of units reading bits in several 8-byte words of `xb`
were 4-20 instructions each (`xbw & mask | xbw & mask ...`, one `movabs` per word); `xflip`'s cycles sat on the `add %dl, cx(...)` byte
read-modify-writes and on the byte `xor` of the bitmap that every later `u64` guard load (`xbw`) cannot be forwarded from (a wide load over a
just-stored byte stalls store forwarding).

## Changes (all default on, each with a switch)

1. **Counters for unit entry guards** (`CARC_NO_XUNIT_CX=1` off, `CARC_XUNIT_CX_WORDS=<n>`, default 2): the merged bitmap guard of a unit
   (`dual_unit`) and the guard of a run of plane-closed units (`xq_guard`) over bits in >= 2 words of `xb` use the maintained counter `s.cx[k]`
   of the set (one load, a compare) instead of the masked loads. One word keeps the single masked load (a counter there only adds `xflip` work).
2. **`xflip` without loops and without a narrow store** (`CARC_NO_XFLIP_WORD=1`, `CARC_XFLIP_FAN=<k>`, default 4): the bit is flipped by one
   8-byte read-modify-write of its word (`quad::xb_flip_word`), the first `k` counters of the bit sit in a padded row `XF4` (the extra counter
   `cx[n]` is the sink), added with `wrapping_add(+1 | -1)` for both directions; only a longer list goes through the `XFL` loop.
   (The counter table has one more element; the `[0]` form is kept when no set exists.)

## Servant qerv dhry LRM +iterations=1500 (instructions exact; cycles min / median of 5, G)

| build | instr G | cycles min | cycles med |
|---|---:|---:|---:|
| base 688e0dde | 148.52 | 45.84 | 46.02 |
| + unit counters (a1) | 144.79 | 45.41 | 45.58 |
| + fan-4 rows only (f4, byte store kept) | 143.26 | 45.96 | 46.18 |
| fan loop + word flip (w0) | 145.14 | 46.17 | 46.45 |
| **+ fan-4 rows + word flip (final)** | **143.46** | **45.09-45.12** | **45.46-45.85** |

Instructions -3.4 %, cycles -1.6 % (min). Instructions alone do not buy cycles here: the fan rows without the word store were +0.3 % cycles
for -1 % instructions; the word store is what removes the stall. Run-to-run spread of cycles on this host is ~0.5 G (other lanes' builds),
branch misses bimodal 64-75 M, so only the min and the deterministic instruction counts are quoted.

## Confirmation (one base/new pair each, CPU 7; base = same binary with `CARC_NO_XUNIT_CX=1 CARC_NO_XFLIP_WORD=1 CARC_XFLIP_FAN=0`; the harness reports `stdout identical from Verilator` for all six builds, and the perf-run stdout md5 is equal base/new)

| design | instr base -> new | cycles base -> new | branch misses |
|---|---:|---:|---:|
| VeeR-EL2 default dhry | 514.06 -> 513.03 G | 180.64 -> 175.52 G (-2.8 %) | 305.6 -> 269.8 M |
| XuanTie-E902 cmark | 1690.9 -> 1655.2 G | 630.2 -> 604.7 G (-4.0 %) | 1354 -> 1042 M |
| BlackParrot 1x1 cmark | 333.56 -> 331.13 G | 180.85 -> 174.68 G (-3.4 %) | 1165 -> 1109 M |

## Verification

`CARC_XB_CHECK=1 cargo test --release -p carc-codegen-native --test xspec`: 240 passed, 2 failed
(`flops_stored_in_place_keep_their_fast_body_and_have_no_shadow`, `readers_of_four_state_copies_read_the_source_and_the_copies_leave_the_schedule`);
both fail identically with every switch of this lane off (generator-level: shadow count / schedule assertions), so they predate this lane.
`xb_verify_set` checks every counter, including the new unit sets, against the bitmap at the check points: the 240 reducers (X/Z arriving and
leaving at every input, outputs whose X plane changes with and without the value) pass with the counters on. lib tests of `carc-codegen-native`
and `carcilator-rt` pass; clippy -D warnings clean.

## Not done / why

* The 29 % X slow sequence is still the largest block: `dc_x` bodies are the units' own `_f` code plus per-unit guards; what remains of the
  machinery (frame, `ox` zero-init, snapshot/compare of the output X planes, ~15 % of `dc_x`) is each < 1 % of the run. A cluster that is slow
  because of a persistent X bit (mcause, mstatus, add_cy_r) still re-runs every unit; skipping unchanged units there is the xdom/xclus lanes' area
  (unit marks measured negative in v9-xdcx).
* Skipping the `xne` compare for outputs written only by fast bodies was not tried: a fast body clears the unknown plane, so the compare is
  needed whenever the entry bit was set.
