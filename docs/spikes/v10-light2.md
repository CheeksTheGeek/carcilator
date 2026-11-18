# v10-light2: the ceiling shape from 26.1 G to 23.7 G cycles (target 23 G NOT reached): four-state loop counters, hot variables limited to the recorded X region, value-only stores, demotion of hot units that touch no hot variable

Lane v10-light2 (2026-11-18), branch `lane/v10-light2` from d7d171ab (v10-light merged). Vortex mini, saxpy `+iterations=1`, harness flow `tools/bench/rtlmeter_carc.py Vortex:mini`
(`SELF_PROFILE_TRAIN=hello`, `CARC_CEIL=<hot.units of v10-ceil> CARC_NO_SSHARE=1`), measured on CPU 5 (21 idle), `perf stat`, min of 3 interleaved. Every build prints
`TEST PASSED` and its stdout is byte-identical to the baseline's (md5 b05176d0). Scratch `/mnt/ssd/carc-lanes/v10-light2`.
References on this machine: Verilator 26.5 G, our two-state 18.25 G, v10-light DEMIX+FOLD 26.14 G (27.0 G in the line-tables build used for the profiles: the baseline `c0` below).

## 1. `u0_3476` (3.6 % of every build): an array shift-register loop, not an event defect

* The SV: `VX_shift_register` of the ALU's `muldiv_unit.mul_shift_reg` (DATAW 51, DEPTH 4, `entries` = 204 bits): `always @(posedge clk) for (integer i..) if (reset && i >= DATAW-RESETW)
  for (integer j..) entries[j][i] <= 0; else if (enable) begin for (integer j = 1..) entries[j][i] <= entries[j-1][i]; entries[0][i] <= data_in[i]; end`. The earlier report called it an
  "all_x array initialisation": the `all_x` seen in the source is only the X initial value of the four-state `integer` counters (`l0: Qn<u32,32> = all_x()`).
* It runs at every posedge of its clock (it is a clocked arm, `crun` arm 36): **no scheduling defect**; ~400 single-bit stores of a 204-bit array per edge.
* Why it had no two-state body (`XBIRTH u0_3476 part select of a four-state value that may lie outside it`): the counters are four-state `integer`s, and `loopr.rs` (the constant-bound loop
  range analysis of v8-xgap) only accepted two-state locals, so `data_in[i]` and `entries[..][i]` were not proved inside the vector.
* Fix (default-on, generic, `loopr.rs`): a four-state local qualifies when a write block dominates every read (so the X start is never read) and, as before, every write is a constant or a
  guarded step. Same machinery, so the negative cases still fail: a read after the loop (one past the bound), a read before any write, a conditional write.
  Tests (`tests/xspec.rs`, `CARC_XB_CHECK=1`, native equals the interpreter): `four_state_integer_loop_counters_in_range` (shift register, `integer k` loops, `integer j` in the loop header);
  negative control `four_state_integer_loop_counters_that_can_be_unknown_or_out_of_range` (`a[j]` with `j` never written, `a[k]` after `for (k=0;k<4;k++)`, a conditionally written index:
  the output must stay `xxxx`). Both new `.sv` files are in `tests/sv/xgap_loop_integer*.sv`.
* Effect (Vortex ceiling shape): **27.04 -> 26.5 G cycles, 60.2 -> 57.6 G instructions** (-0.55 G; the unit dropped from 1.17 G to ~0.7 G: what is left is the bit-by-bit
  `w_put` read-modify-write chain on four limbs, a store-forwarding chain, not instructions: a one-bit `w_put` fast path changed instructions by 5 M and was reverted).
* Census of the other four-state-only units (c5 profile, 117 units without `_f`, `XSN` reasons joined with cycles): **0.45 G in total**, flat (largest 0.056 G): `$time` in a unit that cannot
  leave its fast body (62 units, 0.32 G; `CARC_XCONST_SYS=1` takes them: -0.2 G here, but +0.96 % instructions on BlackParrot at the LRM default, v9-xconst, so it stays a knob),
  part selects (19 units, 0.07 G), X constants / divisions (0.03 G). No second `u0_3476`.

## 2. Hot-unit cost: three generation-time passes in `ceil.rs` (all off by default, unit tests in `ceil::tests`)

Profile of the DEMIX+FOLD build, hot units (4.7 G): `to_planes`/`qput_pl` stores of both planes 1.0 G (268 units, flat), `qsel_limb` 0.7 G, limb `shl`/`or`/`and`/`mux` 1.0 G. FOLD already
makes the *reads* of cold variables constant, and LLVM folds the operators over them; what stayed was **hot units writing variables that are cold** and **hot units that touch no hot variable**.

| knob | what | unit test |
|---|---|---|
| `CARC_CEIL_HOTX=1` (+`CARC_XRES_IN`) | hot variables of a unit-list build = (what hot units and clocked arms store) **intersected with the recorded X region** (`x.vortex.hello.e8.txt`): 1864 -> 572; a variable `hello` never saw unknown stays cold even when a hot unit writes it (the design's checked hot -> cold store) | via `xres` thread-local, covered by the build log counters |
| `CARC_CEIL_STORE=1` | in plane bodies, the store of the unknown plane of a cold variable is dropped: `s.qx<N> = q.u;` removed, `to_planes(&mut qv, &mut qx)` -> `to_planes_v(&mut qv)`, `qput_pl(&mut qv, &mut qx, ..)` -> `qput_v(&mut qv, ..)` (new in `qp.rs`: value-only limb stores, no unknown limbs computed, stored or compared; 4157 stores dropped) | `stores_of_cold_unknown_planes_are_value_only` |
| `CARC_CEIL_DEMOTE=1` | a hot-list unit whose four-state bodies neither read the unknown plane of nor write a hot variable (fixpoint: demoting a writer can make its readers untouched) runs as a cold unit: **1173 of 2092** hot-list units, hot clusters 522 -> 257 | `hot_units_that_touch_no_hot_variable_are_demoted` |

## 3. Numbers (min of 3, instructions are deterministic; stdout identical in every row, `TEST PASSED`)

Line-tables builds (the ones that are profiled), measured in four sessions (a build is only compared with its predecessor in one session; noise between sessions is up to +-0.2 G):

| build | cycles G | instr G | note |
|---|---:|---:|---|
| c0 DEMIX+FOLD (v10-light, re-made) | 27.04-27.25 | 60.20 | baseline (26.14 G without line tables in v10-light) |
| c1 + four-state loop counters (default-on) | 26.49-26.63 | 57.57 | -0.55 G |
| c2 + HOTX | 25.21-25.52 | 53.61 | -1.35 G |
| c3 + STORE | 24.62-24.73 | 51.08 | -0.8 G |
| c5 + DEMOTE | 23.88-23.99 | 49.49 | -1.0 G (vs c4 = c3 + a neutral `w_put`, 24.8-25.0) |
| c6 + `CARC_CEIL_ARM=nb` (v10-arm's knob) | 23.68-23.79 | 48.98 | -0.25 G |
| c9 + `CARC_XCONST_SYS=1` (final recipe, line tables) | 23.98-24.03 | 48.79 | |
| non-line-tables builds of the recipe (c7 = c6 knobs, c8 = + XCONST_SYS) | 23.87-24.04, 23.72-23.88 | 49.00, 48.79 | the line tables cost nothing measurable |

Last session, 4 interleaved runs each, the machine shared with another job (min / max cycles G): c0 27.57 / 28.52, c1 26.90 / 28.07, c3 25.10 / 26.05, c5 24.26 / 26.81, c8 24.47 / 24.86,
**c9 23.98 / 25.76**; the quiet-machine minima of the same builds are the table above (**final recipe 23.7-24.0 G cycles, 48.8 G instructions, branch misses 0.136 G, ic fills 0.05 G**).
Against the references: Verilator 26.5 G / 76.3 G instructions (**0.90x on cycles, 0.64x on instructions**), v10-light 26.14 G (**-9 %**), the ceiling 29.74 G (-20 %), two-state 18.25 G (1.30x).

Final recipe: `CARC_CEIL=hot.units CARC_NO_SSHARE=1 CARC_CEIL_DEMIX=1 CARC_CEIL_FOLD=1 CARC_CEIL_HOTX=1 CARC_CEIL_STORE=1 CARC_CEIL_DEMOTE=1 CARC_CEIL_ARM=nb CARC_XCONST_SYS=1
CARC_XRES_IN=x.vortex.hello.e8.txt` (the recording of v10-xres, `hello`, second-half window).

## 4. Where the cycles are now (perf `cycles:u`, line-tables builds, G cycles; the baseline is c0 above, the final c9)

| class | c0 | c9 | two-state (v10-ceil) |
|---|---:|---:|---:|
| clocked arms (`crun`, `cra`, `ccm`) | 7.89 | 6.98 | 5.6 |
| cluster value-plane compare/snapshot | 5.17 | 4.86 | |
| `dw`/`dc` other (dirty walk, marks) | 3.79 | 4.38 | (comb total 9.9) |
| hot units, plane bodies (`_s`) | 4.46 | **2.78** | |
| `static_eval` + runtime/other | 3.73 | 3.32 | 2.6 |
| cold units (`_f`, `_s`, `_qn`) | 1.20 | 1.00 | |
| cluster unknown-plane snapshot/compare | 0.98 | **0.39** | |
| hot units run as `_f` (demoted, in hot clusters) | -- | 0.14 | |
| total (sampled) | 27.2 | 24.3 | 18.3 |

Executed bytes (LBR `-b`, `codeden.py`): **728 KB (c0) -> 645 KB (c9)** (v10-ceil's ceiling 933 KB, two-state 443 KB, Verilator 260 KB).

## 5. Not reached, and why

* **23 G is 0.7 G away (23.7 G).** The remaining excess over two-state (18.25 G): clocked arms +1.4 G (the arm *form*, v10-tiers' area; `cra` out-of-line, NBA `qpack_into` of every wide shadow at each edge: `static_eval` 1.1 G
  against 0.7 G in two-state), hot plane bodies 2.8 G (wide `L<K>` plane copies of hot variables: they are real two-plane work, 85 % of the unknown bits of wide region variables are in the
  recorded mask, so limb-level folding of hot variables would save only 433 of 4247 limbs), the cluster machinery of the plane-compare shape.
* The recording is the **second-half window**: HOTX is exactly as inexact as FOLD (an X reaching a variable `hello` never made unknown is not noticed); the exact design checks that store (design 3).
* Not done: per-unit tier flag inside the remaining 257 hot clusters beyond demotion; value-only `qsel`/`from_planes` forms (LLVM folds the `ZEROS` loads already: instructions did not move when
  the profile was read); `ceil_arm` NBA shadows as value limbs (v10-arm's residual, ~0.3 G).
* Checks: `cargo test --release -p carc-codegen-native --test xspec` (every reducer sets `CARC_XB_CHECK=1`): 252 passed, 0 failed, 2 ignored; `--lib` of carc-codegen-native 155 and carcilator-rt 81 passed; fmt, `clippy -D warnings` (carc-codegen-native, carcilator-rt, all targets) clean. The only default-on change is the loop-counter range (`loopr.rs`).


**Correction (integrator, 2026-11-18):** this build is not faithful four-state (unknown planes start at 0 / FOLD zeroes the planes of genuinely-X region variables; the base's X-assertion lines are missing), so its cycles do not bound the exact model. The exact tier model measures ~38 G on Vortex saxpy (docs/spikes/v10-tiers2.md).
