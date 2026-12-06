# v11-ctime: can the default four-state `--binary` build beat Verilator's compile? (arithmetic + the decision it needs)

2026-12-05, main 083a1107. User goal: beat Verilator two-state on run speed AND compile time, four-state, LRM-exact.

## 1. Baseline (RTLMeter `compile-0/{_verilate,_cppbuild}/time.json`, Verilator, `g++ -Os`, `make -j12`, no PGO, one build)

| design | Verilator wall | Verilator CPU-s | its C++ (MB) | our Rust (MB) |
|---|---:|---:|---:|---:|
| Servant qerv | 4.3 | 18.3 | 0.1 | 0.4 |
| VeeR-EH1 | 11.9 | 38.0 | 11 | 36 |
| BlackParrot 1x1 | 20.7 | 60.4 | 33 | 68 |
| Vortex mini | 13.8 | 55.9 | 32 | 49 |
| NVDLA | 604 | 3425 | 986 | 1672 |

Verilator's CPU-s barely move under load (Servant rebuilt at load 58: 16.6 CPU-s), so these are fair even against loaded runs of ours.

## 2. Where ours goes (EH1; v10-build/v10-build2 plus this lane)

* Total default build about 420 CPU-s, 11x Verilator. 92-97 % is two rustc builds of the same source (instrumented, profile-use).
* rustc costs about as much per byte as g++ -Os (EH1 `n_top`: 23.6 MB, 98 CPU-s, -Z time-passes: front end ~45 %, LLVM ~55 %;
  Verilator about 3.5 CPU-s/MB). **The gap is volume (x3) times builds (x2), not rustc being slow.**
* Volume: every unit exists up to four times (cluster fast path, `_f`, `_qn`/`_qx`, four-state `_s`), plus wrappers, slow sequences.
* This lane fixed the runtime pool key (`seed` keyed on the lock cargo rewrites: Servant 56 -> 35 s cold, 13 s warm).
* Wall (8 loaded CPUs, warm pool): Servant 18 s default / **5 s without self-profile** (Verilator 4.3); EH1 201 s / 67 s (Verilator 11.9).

## 3. Why the levers inside today's architecture cannot close it

* Dropping PGO: one build, but run speed loses 7-36 % (v10-build: profile lost = BP +36 %, Vortex +31 %, Servant +16.6 %), and those
  are the designs where we already lose. Still ~5.5x Verilator's CPU on EH1.
* Cheap instrumented build (O1, fast-isel), sampled PGO, cold crates compiled once: all measured, all lose run speed or save nothing (v10-build, v10-build2).
* Function-level hints from a training profile instead of PGO (tried here on Servant): of ~30 k generated functions only 292 survive to be
  instrumented (the rest are inlined first); the gain PGO buys is block layout inside the inlined cluster functions, which source attributes cannot express.
* Reusing the instrumented build's front end for the profile-use build (saved pre-opt bitcode, LLVM run outside rustc): at most -33 % of today's CPU. Not a win.
* Volume: even at Verilator's byte count and one build, rustc's front end (no C++ equivalent cost of borrow check/type check over 1 500-field structs) leaves ~1.5x.

**Verdict: with model code going SV -> Rust -> rustc and PGO for run speed, beating Verilator's compile CPU is out of reach by ~5-11x, and wall by ~3x.**

## 4. What could reach it (each collides with a standing decision, so the user decides)

1. **Cold four-state code not compiled by rustc at all.** The `_s` bodies, slow sequences and reset-only code (60-70 % of the bytes) run from a compact
   table/bytecode in the runtime; only the fast path is Rust. Cuts volume ~3x and makes PGO cheap (the instrumented build is a third the size).
   Collides with "the shipped sim is generated Rust; no interpreter linked".
2. **Emit LLVM IR (or C) for the model instead of Rust**, built with clang/llc: no rustc front end (45 % of CPU), one optimiser run on the profile.
   Collides with "SV -> generated Rust -> rustc".
3. **Two flows:** a fast compile (no PGO, cold crates at O0, one build: Servant already ties Verilator's wall) for edit-compile-run, and the PGO
   flow for long runs. Collides with "one default flow for both columns".

Without one of these, the compile column stays lost; the work inside today's rules is worth ~20-35 % (fewer copies per unit, flat crate split for wall).

## 5. User decision (2026-12-05)

None of 1-3: "I cannot sacrifice any amount of runtime speed for compile time speed". Compile-time work is limited to changes that leave the
final binary's run speed unchanged (paired cycles/instructions, identical output): the runtime pool fix of this lane, front-end reuse for the profile-use
build, faster generation, source rustc never needed. PGO stays.
