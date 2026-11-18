# v10-ceil: M1 of the tiered four-state design -- the ceiling build. NO-GO as measured: 29.8 G cycles on Vortex saxpy (kill line 26 G)

Lane v10-ceil (2026-11-17), branch `lane/v10-ceil` from 398e3c4e. Vortex mini, saxpy `+iterations=1`, CPU 4 (20 idle), `perf stat`, 4 interleaved runs, min
cycles. Every build is the harness flow (`tools/bench/rtlmeter_carc.py Vortex:mini`, `SELF_PROFILE_TRAIN=hello`) with the same compiler binary:

| build | self-profile line |
|---|---|
| base LRM | `instrumented build 83.9s, training 0.4s (5 profile file(s)), merge+profile build 78.9s` |
| ceiling (`CARC_CEIL`) | `instrumented build 123.5s, training 0.4s (5 profile file(s)), merge+profile build 117.1s` |
| `--two-state` | `instrumented build 32.1s, training 0.2s (5 profile file(s)), merge+profile build 34.5s` |

## 1. What was built (`crates/carc-codegen-native/src/ceil.rs`, `CARC_CEIL=<hot-unit file>`, generation time, off by default)

A text pass on the finished source (where `plane.rs` of v9 ran), per function:

* **Hot cluster** (its slow sequence `dc<N>_x`, or for a cluster whose slow sequence is inline its guarded branch / its whole body when it has no guard, names a hot
  unit): `if xl(guard) { slow } else { fast }` becomes the slow branch alone (no guard, no fast copy). `dc<N>_x` is `#[inline(always)]`; the unit wrappers in it become direct
  calls of the unit's four-state body `u<d>_<n>_s`, which is `#[inline(always)]` and out of the cold section (run with `CARC_NO_SSHARE=1` so every body is the unit's
  own, no `shs` table indirection). Guards left in it (`s.xb[..]`, `xbw(&s.xb, ..)`, `s.cx[..]`) are "unknown bits present" (plane forms `_qn/_qx/_qc` always). Change
  detection on both planes stays (the slow sequence's own compares).
* **Everything else** (cold clusters, cold units, `dw`, arms, kernel): guards are "no X" constants; a cold cluster keeps only its fast branch (no `dc_x` call, no snapshot, no compare).
* `xflip`/`xbp` do nothing, `xbc` is false: `xb` is not maintained.
* Hot clocked arms (`cra*` naming a hot unit) take the same hot treatment (4 of 389; 11 hot units sit inline in `crun*` and were not touched).
* Unit tests (`ceil::tests`): hot cluster slow-only + inline + direct `_s`; cold cluster fast-only without guards; maintenance neutered; guard parser; zero start planes.

**Hot set used** (as the coordinator asked): units with a `hello` slow rate >= 10 % (2078 units; the integrator's census says 2076) OR any slow run in the saxpy steady state
(`cen.sax2.err` minus `cen.sax1.err`: 664 units, 25 of them outside the hello set) = **2103 units**; 2092 of them occur in the source of this build, which has the same
unit numbering as the census (664 steady-state units, as v9-vx4). Clusters: **522 of 1204 hot**, 5422 four-state bodies inlined.

**Inexactness the build has, on purpose** (the brief allows it): (a) every unknown plane starts at 0 instead of all-ones (`zero_x_init`): a fast body never clears an unknown
plane, so with the real X start a cold writer leaves a stale unknown bit and the hot readers see X forever (measured on the first revision of the pass, 497 hot clusters: the X-start build fails saxpy, `TEST FAILED`, 0.07 G instructions;
tier S's G->S entry test is what makes this impossible in the exact design). The code and the plan are those of the X-start design (1204 clusters, same unit numbers); only the data
are X-free, which the hot-cluster plane code does not depend on (branch-free plane ops). `--x-initial 0` was tried first and is NOT equivalent: it changes the plan (618 clusters, much of the X-region
vanishes statically), so the hot set no longer fits (that build: 32.4 G cycles). (b) an X reaching a cold variable is not detected. (c) The base prints 646 lines of LRM X-assertion errors
(`[5] %Error ... missed mshr replay` etc.); the ceiling build prints none (planes start known); both end `TEST PASSED`.

## 2. Numbers (saxpy `+iterations=1`, CPU 4, min of 4 interleaved; instructions are deterministic)

| build | cycles G | instr G | ic_fill_miss G | branch-miss G | executed bytes (LBR, `codeden.py`) |
|---|---:|---:|---:|---:|---:|
| Verilator (`v9-fourstate-gap` / design doc, CPU 5) | 26.5 | 76.3 | 0.00-0.02 | 0.04 | 260 KB |
| base LRM, trained on hello | **38.72** (39.3-40.7) | 81.67 | 0.71-0.91 | 0.243 | 1050 KB |
| **ceiling (variant)** | **29.83** (29.83-30.51) | **70.35** | **0.19-0.22** | **0.142** | **933 KB** |
| two-state, trained on hello | 18.25 (18.25-19.38) | 38.71 | 0.007-0.023 | 0.107 | 443 KB |

The variant is -23 % cycles against the LRM base, **but 1.13x Verilator, 1.63x our two-state**. The kill criterion (<= 26 G) is NOT met: **no-go**, sgemm not run.
What the architecture did achieve: the front end (ic fills -72 %, branch misses -42 %, bytes -11 %). What it did not: instructions (-14 % only).

## 3. Where the cycles are (`perf record cycles:u` / `instructions:u`, inlining merges `dc`, `dc_x`, `u_s`, `shs` into `dw` in the variant)

| class | base cycles % (G) | ceiling cycles % (G) | two-state cycles % (G) |
|---|---:|---:|---:|
| comb: `dw`+`dc`+`dc_x`+`u_s`+`shs`+`xflip` | 66.1 % (25.6) | **62.3 % (18.6)** | 54.3 % (9.9) |
| clocked arms `crun`+`cra`+`ccm` | 23.5 % (9.1) | 24.4 % (7.3) | 30.5 % (5.6) |
| `static_eval` | 4.1 % (1.6) | 4.9 % (1.5) | 3.7 % (0.7) |
| runtime / other | ~6 % | ~6 % | ~10 % |

Instructions (G): comb ceiling 44.8 against two-state 21.2 (+23.6); arms 14.8 against 9.5 (+5.3).

**The class that still costs is the plane-form comb body: 8.7 G cycles / 23.6 G instructions above two-state's comb, for 299 M plane-form unit runs.** That is **~29 cycles and ~79
instructions per plane run**, 2x the design's budget (<= 15 cycles, <= 40 instructions per hot run). Reaching 26 G needs about 15 cycles per run AND no clean-run tax (next section).
The existing `Qn` unit bodies (`_s`) are not the light shape the design assumed (v9-vx4: ~120 instructions to compute one bit; inlining removes the call frame and the table loads but
not the plane arithmetic: every read loads two planes, every store writes two, every 1-bit op is 4-6 instructions, and every output is compared on both planes). The clocked-arm
side is +1.7 G over two-state because the arms keep their NBA unknown-bit (`nb`) tests and four-state commit shape (`ccm`), which this text pass leaves alone.

## 4. Clean runs of hot clusters and cluster-level mixing (saxpy `+iterations=1`, census `cen.sax1.err`, the 522 hot clusters)

| unit set | units | clean runs | slow runs |
|---|---:|---:|---:|
| hot units in hot clusters | 2087 | 39.1 M | 169.0 M |
| **cold units inside hot clusters** (forced to plane form) | 3324 | **90.5 M** | 0.01 M |
| units outside hot clusters (two-state form) | 1280 | 47.5 M | 3.9 M |

* **Plane form taxes 130 M clean runs**: 39 M clean runs of hot units (the slow rate of a hot unit is not 100 %) and **90 M runs of cold units that share a cluster with a hot unit**. That is
  60 % of the 299 M plane runs. 24 hot clusters hold cold units with >= 1 M runs each (75 M runs together); 179 cold units inside hot clusters have >= 100 k runs. The cluster is the
  tier granularity of this build; per-unit tiers inside a cluster (the cold unit keeps its `_f` body and the cluster's compare covers both planes only for its hot outputs) would remove
  most of the 90 M.
* **3.9 M slow runs happen outside the hot clusters** in the whole run (start-up, units never slow in `hello`). In the exact design each is a tier-S miss and a deopt; here they are cold
  two-state runs that read a possibly-unknown plane without noticing (the inexactness (b) above).

## 5. Bound for the better variants (arithmetic from the table, not measured)

* Mixing removed (the 90 M cold-in-hot runs run fast again): 90 M x ~29 cycles = -2.6 G: **~27.2 G**, still above 26 G.
* Mixing removed and the plane runs at the design's 15 cycles: 208 M x 15 = 3.1 G over two-state's comb + arms at two-state cost + 0.5 G rest: **~21-24 G**, the design's estimate. So the
  architecture is not refuted; **the per-run cost of the existing plane bodies is what breaks the budget**, and the unit-level split inside clusters is the second lever.
* Exact version (design section 3): the deopt store check hot -> cold is one test of the unknown plane per store of a hot unit into a cold variable (~2 instructions, cold branch): at most
  +0.3-0.5 G instructions, +0.1-0.2 G cycles; the G -> S test is a few hundred word ops per attempt in tier G only; clocked arms writing X-region variables keep plane form (the
  inexact build already prices 4 such arms; the real count follows the profile). Total expected addition **+0.5 % to +1.5 %** on top of the ceiling, not enough to matter next to the 3.8 G miss.

## 6. Verdict and what to do next

No-go on the design's cost model, go on its direction: tiering removed the front-end problem (fills, branch misses, bytes) and bought -23 % cycles, but the hot part is 2x too heavy.
Before M3, (1) a lane that makes the plane body of a unit light on the measured shapes: single-plane known-bit short-cut inside `_s` (most 1-bit ops of Vortex's MSHR/valid logic have one
known operand: `0 & x`, `1 | x`), compare-on-both-planes only for outputs that can be unknown, no per-output snapshot when the unit's outputs are never read by a cold cluster; (2) per-unit
tiers inside a hot cluster (mixing); (3) the NBA arm shape. Each is checkable with this knob (`CARC_CEIL=<file>`, the unit list is the `hello` set plus the steady-state saxpy units).

Reproduce: `CARC_CEIL=hot.units CARC_NO_SSHARE=1` in the environment of the harness build (`tools/bench/rtlmeter_carc.py Vortex:mini`, `SELF_PROFILE_TRAIN=hello`); `CARC_CEIL_KEEP_XINIT=1` keeps the X start (fails). Scratch `/mnt/ssd/carc-lanes/v10-ceil`.


**Correction (integrator, 2026-11-18):** this build is not faithful four-state (unknown planes start at 0 / FOLD zeroes the planes of genuinely-X region variables; the base's X-assertion lines are missing), so its cycles do not bound the exact model. The exact tier model measures ~38 G on Vortex saxpy (docs/spikes/v10-tiers2.md).
