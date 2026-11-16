# v9-xarm: clocked arms on a design with no X (lane v9-xarm, 2026-11-16)

Starting point: `docs/spikes/v9-fourstate-gap.md` (Servant qerv dhry, no-X build 116.0 G instructions / 31.9 G cycles at
`+iterations=1500`, `--two-state` 81.9 G / 20.4 G, clocked arms 2.12x).

## What was found

1. **Shadows are the biggest part, not the guards.** The no-X build keeps 32 `nv` shadow fields that two-state does not have. They belong
   to targets of one self-reading unit (`serv_decode`, `u0_185`: `x <= default; ...; x <= f(x)` on a branch). `Fast::plan_dq` refuses to
   store a two-plane NBA target in place when the unit reads it after a store can reach the read, so each stayed a shadow: a copy-in per round,
   a `ccm` commit per target (both planes, `nb|xb` tests, a mispredicted dispatch) and nv writes. `ccm0` cost 4.5 G against 0.34 G.
2. The X-free branch of an arm already snapshots and compares the value plane only (item 2 of the brief was in place); the arm guard was the
   remaining extra, a masked load per 8-byte word of `xb` plus `nb`.
3. Units of more than 150 ops had no X-free arm copy (`CARC_XARM_OPS`), so the 22-target unit above ran its four-state wrapper (per target
   `bg` test + both-plane compare) on every run.

## What was done (all default on, each with a switch; commits on `lane/v9-xarm`)

* **In-place store through a local** (`CARC_NO_DQ_LOCAL=1` off). `plan_dq` splits the removed candidates into *hard* (delayed, concatenated or
  partial writes) and *read-only* ones. A read-only loss becomes `Fast::qloc`: the unit stores the target in place, the schedule sees a
  blocking store (no round shadow, no commit), and inside the unit
  * the fast (`_f`) body keeps `lv<v>`/`lw<v>` locals: stores go to the local, every read still reads the live (old) value, and each return
    writes the value plane and clears the unknown plane (`xb_known_store`) when `lw`;
  * the four-state (`_s`) body copies the live planes into the shadow fields at its entry and commits them at every return (same text as
    the round-level copy/commit, so the gated unknown-plane handling is unchanged).
  The shadow fields of such a target are still declared (`qloc_has`). The existing `ok` conditions (single clocked writer, readers ordered
  before the writer) are untouched.
* **Maintained counter for arm guards** (`CARC_NO_XARM_CX=1` off). The arm-level and per-unit guards and the `ccm` commit guard test
  `s.cx[k]` (kept by `xflip`) instead of masked `xb` words; the counter-table emission moved after the clocked arms so their sets are
  registered (`stat.rs`, block before `any_expr`).
* **X-free arm copies for units up to 400 ops** (default was 150; `CARC_XARM_OPS=<n>`). 400 and 800 give identical code on Servant.

## Numbers (Servant qerv dhry, +iterations=1500, CPU 3, instructions / cycles, deterministic instructions)

| build | instr G | cycles G |
|---|---:|---:|
| `--two-state` | 81.88 | 20.35 |
| no-X, base (89328291) | 116.02 | 31.7 |
| no-X, counters only | 114.00 | 31.1 |
| **no-X, final** | **108.37** | **29.62** |
| LRM, base | 156.23 | 48.2 |
| **LRM, final** | **148.52** | **46.08** |

At 300 iterations, perf samples (1 M-instruction period, so approximate) of `crun0`+`cra*`+`ccm0`, no-X: 6928 before (crun 5175, cra 1507,
ccm 1246) and 7218 after (4382 + 2548 + 288; the units inlined into arms moved from `u_*` into `cra*`), against 4327 for two-state
(`crun0` 4228 + `ccm0` 99). So the clocked arm functions stay at about 1.67x of two-state; including the unit bodies called from them
(`u_s`/`u_f`: 892 before, 540 after for `_s`) the total arm cost fell about 8 %. `ccm0` fell 4.3x. **The target (<= 1.3x) is not reached.**
Whole-run effect: -6.6 % instructions and -7 % cycles (no-X), -4.9 % / -4.8 % (LRM).

Confirmation (base = the same binary with `CARC_NO_XARM_CX=1 CARC_NO_DQ_LOCAL=1 CARC_XARM_OPS=150`, one pair each, CPU 3; the harness
reports `stdout identical from Verilator` for both builds of all three):

| design | instr base -> new | cycles base -> new | branch-misses |
|---|---:|---:|---:|
| VeeR-EL2 default dhry | 518.1 G -> 514.1 G (-0.8 %) | 188.1 -> 182.1 G (-3.2 %) | 332.5 -> 314.5 M |
| XuanTie-E902 cmark | 1726.7 G -> 1687.1 G (-2.3 %) | 619.3 -> 607.9 G (-1.8 %) | 966.7 -> 969.9 M |
| BlackParrot 1x1 cmark | 342.6 G -> 339.7 G (-0.8 %) | 183.6 -> 184.3 G (+0.4 %, noise) | 1104 -> 1170 M (+6 %) |

## Not done / why

* `static_eval`'s round copy-in of the shadows is gone for the in-place targets (2871 -> 2601 samples vs 2255 two-state).
* Remaining arm excess: units that stay on the `_s` body (a few hundred samples), per-target `lv/lw` store-back, the `nb|xb` guard of
  the ten shadows that remain (`plan_dq` hard cases: read after an unconditional store on the same path), and the arm count.
* The remaining gap of the build as a whole is in `dw0` (comb clusters, lane v9-xclus).

## Verification

`tests/xspec.rs::self_reading_nba_targets_are_stored_in_place_through_a_local` (reducer `tests/sv/xarm_self.sv`: counter, shift register,
default-then-hold, partial-select RMW, wide shift, X/Z entering and leaving at a different input bit every cycle): native == interpreter with
`CARC_XB_CHECK=1`, with the rules on and with each of `CARC_NO_DQ_LOCAL`, `CARC_NO_XARM_CX`, `CARC_XARM_OPS=1`. The ten existing x-free /
xarm / delayed-flop / edge reducers pass.
