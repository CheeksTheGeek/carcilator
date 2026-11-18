# v10-arm: the clocked side of the ceiling build -- NBA flags and crun arms in tier-S shape: -0.6 % to -1.0 % cycles only (29.64 -> 29.36 G); the clocked gap is code form, not NBA X-machinery

Lane v10-arm (2026-11-17), branch `lane/v10-arm` from 041179de. Vortex mini, saxpy `+iterations=1`, trained on `hello`, `CARC_CEIL` hot set of v10-ceil (2103 units) + `CARC_NO_SSHARE=1`.
Measured on CPU 9 (25 idle), `perf stat`, interleaved. v10-ceil's base/ceiling/two-state models were reused unchanged (`/mnt/ssd/carc-lanes/v10-ceil/b`, deleted by their owner later; the numbers below are this lane's own re-measurement). Self-profile lines of the new builds: `nb`: `instrumented build 148.1s, training 0.3s (5 profile file(s)), merge+profile build 137.7s`; `arm`: `138.2s, 0.3s (5), 128.7s`. All builds print `TEST PASSED`.

## 1. The clocked side of the ceiling build against two-state (step 1)

`perf record -e cycles:u -F 2000`, classes by symbol; cycles are share x measured cycles of the same build (ceiling 29.64 G, two-state 18.22 G, min of 4 interleaved).

| class | ceiling (v10-ceil) | two-state |
|---|---:|---:|
| `crun` (hot loop arms inline in it) | 13.65 % = 4.05 G | 27.58 % = 5.03 G (arms inline, no `cra`) |
| `cra*` (381 out-of-line arms) | 9.83 % = 2.91 G | - |
| `ccm*` (NBA commit) | 1.92 % = 0.57 G | 1.71 % = 0.31 G |
| **clocked total** | **25.4 % = 7.53 G** | **29.3 % = 5.34 G** |

Clocked side = **+2.2 G cycles** of the 11.4 G gap to two-state (19 %); instructions +5.8 G of +31.2 G (`perf record -e instructions:u` shares: ceiling arms 22.8 % of 69.9 G, two-state 26.0 % of 38.7 G).

What four-state code actually runs there (static census of the finished ceiling source, then instruction mix of the executed samples):
* Cold arms (`xl(0u8)` guards, 623 dead four-state branches) are already two-state shape: LLVM removes the dead branches. Only **4 of 381 `cra` and 11 `crun` match arms name a hot unit**, and **none of them stores an NBA unknown-bit flag** (`nb_put` appears in no hot arm: 0 hot NBA bits).
* What `ceil.rs` left live in every cold arm is the NBA unknown-bit machinery: **1974 `nb_put(&mut s.nb, ..)` statements, 1889 `/*XN<id>*/ if xl(s.nb[w] & m != 0) { clear the shadow's unknown bits; nb_put } /*XNE*/` blocks and ~1100 further `s.nb[..]` guards** (a load + test + branch per NBA store and per commit entry, plus the `nx` plane compare in `ccm`). `ceil.rs` only substituted `s.xb[..]`/`s.cx[..]`.
* The executed samples of the `cra` functions are 40 % SSE compare/snapshot (`pxor`/`por`/`movdqa`/`movdqu`, the `ne_all` change detection of 24-byte outputs; the same code is in the two-state arms), 15 % `mov`; calls/prologues 5 %.
* `crun0` is one 2 KB loop (85 % of its 20.7 k samples, ~5 G instructions) that exists in both builds (19.4 k samples in two-state): not X machinery.

## 2. The change (`crates/carc-codegen-native/src/ceil_arm.rs`, `CARC_CEIL_ARM=1|nb` on top of `CARC_CEIL`, generation time, off by default)

Runs BEFORE `ceil::rewrite` (hook in `lib.rs` inside the `CARC_CEIL` block; `ceil.rs` only got `pub(crate)` on six helpers). It does not touch the cluster/unit transforms of lane v10-light.

* **Hot NBA bits** = the `nb_put` bit indices written by hot arms (`cra*` naming a hot unit, and hot match arms of `crun`). Every other `nb` bit is **cold**: its reads (`s.nb[w]`, `xbw(&s.nb, k)`) become `0` (masked by the hot bits of that byte/word when it holds some), and its `nb_put` statements are removed. The unknown-bit tests of the NBA stores and of the commit then fold away: a cold arm stores the value plane only, a cold commit compares and copies the value plane. For a variable written by a hot arm everything stays (a cold writer of the same variable still clears the shadow plane under the flag).
* `CARC_CEIL_ARM=1` additionally gives the hot match arms of `crun` the "unknown bits present" constants (`ceil::HOT`), i.e. their four-state form is live (ceil left them in the cold constants: inexact, but cheaper). `CARC_CEIL_ARM=nb` skips that.
* Log line: `carc-native: CARC_CEIL_ARM: 4 hot cra arms, 11 hot crun match arms, 0 hot NBA bits, 4321 of 4321 nb_put dropped, 4808 nb reads masked`.
* Unit tests (`ceil_arm::tests`, 6): hot bits come from hot arms only; cold reads constant 0 and hot ones masked (byte and word forms); hot crun match arm takes the hot constants only there; match-arm parser on nested arms; no hot unit = every bit cold.
* Inexact like `ceil.rs`: a hot arm committing an unknown value into a cold variable is not detected (the exact version checks it, section 4).

## 3. Numbers (saxpy `+iterations=1`, CPU 9, min of 4 clean interleaved runs; run 5 was disturbed on all builds and is dropped)

| build | cycles G (min of 4) | all 4 | instr G | ic_fill_miss G |
|---|---:|---|---:|---:|
| ceiling (v10-ceil) | 29.638 | 29.64-29.84 | 70.345 | 0.17-0.20 |
| **`CARC_CEIL_ARM=nb`** | **29.356** (-0.95 %) | 29.36-29.88 | 69.831 (-0.7 %) | 0.14-0.18 |
| `CARC_CEIL_ARM=1` | 29.473 (-0.56 %) | 29.47-29.84 | 69.878 | 0.13-0.15 |
| two-state | 18.223 | 18.22-18.46 | 38.709 | 0.008 |
| Verilator (design doc) | 26.5 | | 76.3 | |

* Clocked classes after `nb` (`perf record`): `crun` 13.05 %, `cra` 9.71 %, `ccm` 2.26 % = 25.0 % x 29.36 = **7.35 G** (ceiling 7.53 G): **-0.18 G**. The remaining clocked gap to two-state is **2.0 G**.
* The ceiling-shape goal (<= 24 G) is not approached: this change is worth about 1 % of the cycles. Making the 11 hot `crun` arms live four-state (`=1`) costs 0.1 G against `nb` (it is the exactness `ceil.rs` skipped there).
* NBA flags were not the cost of the clocked side: removing 4321 `nb_put` statements and 4808 `nb` reads saves 0.5 G instructions of a 5.8 G excess. The excess is the form of the LRM fast arm against the `--two-state` arm (different generator output: the two-state arm is a chain of small `#[inline]` unit calls, the LRM cold arm is one monolithic CFG-labelled body with range-checked stores, `Some(..).and_then(..)` index forms and per-output compares), which a text pass cannot change; it needs the generator to emit the cold arm in the two-state shape (M3).

## 4. The deopt-check count for arms (step 2)

Instrument `CARC_ARM_CNT=1` (generation time, off by default; `ceil_arm::instrument`): every `ccm*` commit whose unknown plane is non-zero bumps a counter per X-present bit (603 commit sites), dumped at exit to `$CARC_ARM_CNT_OUT`. It runs on the LRM (real X) build, not the ceiling (whose planes start known). X-region proxy = bits that commit an unknown value during `hello`.

| run | distinct X-present bits committed with unknown value | events |
|---|---:|---:|
| `hello` | 428 | 20 903 |
| saxpy `+iterations=1` | 428 | 1 245 690 |
| **saxpy events on bits that `hello` never committed (would fire the exact tier-S commit check = deopt)** | **0** | **0** |

So the exact version's NBA commit check would **never fire in saxpy**; the number of checks it executes is at most the 1.25 M unknown-valued commits (0.002 % of the 70 G instructions; the check runs only on stores of hot code into cold variables, a subset of these). Not counted: blocking stores of unknown values by clocked arms and array NBA queues (they go through the four-state arm bodies); NBA commits that leave the value unchanged are counted on the narrow form and not on the `ne_pl` wide form. The proxy over-counts fires (a variable that is X at the end of `hello` through its initial value and never written is outside it).

## 5. BlackParrot 1x1 cmark: does the clocked side matter more there? (one build pair: LRM, `--two-state`, both trained on `hello`)

| | LRM | two-state |
|---|---:|---:|
| cycles G (min of 3, CPU 9) | 18.48 | 11.42 |
| instructions G | 44.92 | 31.08 |
| clocked classes (`crun`+`cra`+`ccm`, share of cycles) | 13.7 % = 2.54 G | 15.0 % = 1.71 G |

stdout of both builds is identical (md5 9d8249c6). **The clocked side matters less on BlackParrot**: +0.83 G of the 7.06 G gap (12 %), against 19 % on Vortex. No ceiling build of BlackParrot (no hot-unit census in this lane); the comb side (`dw`+`dc_x`+`u_s`+`shs`+`xflip` = 63 % of the LRM cycles) is the target there too.

## 6. Verdict and what the arms need

* Negative as a speed lever: -1 % cycles. Hand-back after the measured cause was identified (3 experiments: `=1`, `nb`, and the profile/mix analysis; no further text-level lever exists on the arm side).
* The exact design's arm story holds: only 4 + 11 of ~390 arms are hot, they write no NBA flags, and the commit check would not fire in saxpy. The 2.0 G residual (7 % of the ceiling) is the generator's arm form (see section 3); in the exact version (M3) cold arms must be emitted in the `--two-state` unit-chain shape, which is the same 2 G at best. The 5.8 G cycles gap of the ceiling to the 24 G goal is therefore comb (v10-light), not arms.
* Residual cheap items, not done (each <= 0.3 G): wide NBA shadows of cold variables as value-plane limbs (`ccm` 0.57 -> 0.31 G, arms' `n[k..].fill(0)`), `cra` `#[inline(always)]` into `crun` (call/prologue 5 % of `cra`).

Reproduce: `CARC_CEIL=<hot.units> CARC_NO_SSHARE=1 CARC_CEIL_ARM=nb` (or `=1`) in the environment of the harness build (`tools/bench/rtlmeter_carc.py Vortex:mini`, `SELF_PROFILE_TRAIN=hello`); counter: `CARC_ARM_CNT=1` on a plain LRM build, then `CARC_ARM_CNT_OUT=<file> ./Vsim +verilator+quiet +iterations=1`.
