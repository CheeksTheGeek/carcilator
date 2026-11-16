# v9-shsz: a footprint criterion for the shared four-state bodies (sshare)

Problem (v9-dom): `sshare` turned on at 49 000 000 bytes of generated source, a proxy for "the executed `_s` code exceeds the 1 MB L2". EL2 (48.09 MB, pass costs +6.9 %) and Vortex mini (50.15 MB, pass saves 10.4 %) are 1.9 % and 2.8 % from the line; two unrelated changes shrank Vortex to 49.4 / 48.89 MB and silently lost the 10 % (hello +19 %).

## 1. Candidate quantities (gen-only, `CARC_GEN_ONLY=1`, `tools/bench/v9hot/gen.py`, main 16d1fe6e; MB = 1e6 bytes)

`_s` = all `u<d>_<u>_s` bodies; "in classes" = bodies in a class of >= 2 members (what sharing replaces); "kept" = one representative per such class; saved = in classes - kept; `s_unique` = `_s` - saved; ratio = in classes / `_s`.

| design | pass today / measured | source | `_s` | in classes | kept | saved | **s_unique** | classes | ratio |
|---|---|--:|--:|--:|--:|--:|--:|--:|--:|
| E902 | off (+1.9 %) | 33.83 | 10.68 | 7.95 | 0.26 | 7.69 | **2.99** | 220 | 0.74 |
| EH1 asic | off (+5.1 %) | 37.46 | 9.91 | 6.22 | 0.69 | 5.53 | **4.37** | 658 | 0.63 |
| EL2 | off (+6.9 %) | 47.40 | 13.34 | 9.37 | 0.59 | 8.78 | **4.56** | 613 | 0.70 |
| Vortex mini | on (-10.4 %) | 50.37 | 15.37 | 11.31 | 1.11 | 10.20 | **5.17** | 767 | 0.74 |
| BlackParrot 1x1 | on (-3.5 %) | 62.85 | 14.65 | 9.19 | 1.06 | 8.13 | **6.52** | 894 | 0.63 |
| EH2 asic | on (-3..-31 %) | 104.15 | 29.75 | 23.04 | 2.07 | 20.97 | **8.78** | 1578 | 0.77 |
| C906 | on (-3..-31 %) | 117.23 | 33.34 | 22.18 | 1.10 | 21.08 | **12.26** | 1019 | 0.67 |
| (E906, on today) | | 87.99 | 27.52 | 19.80 | 0.69 | 19.11 | 8.41 | 604 | 0.72 |
| (EH1 hiperf, on today) | | 96.74 | 28.16 | 21.92 | 0.80 | 21.12 | 7.03 | 733 | 0.78 |
| (HammerBlade 2x1, off today) | | 44.58 | 9.80 | 6.32 | 0.89 | 5.43 | 4.36 | 763 | 0.65 |

(The source column moved with main since the old measurements: E902 32.1 -> 33.8, EL2 48.09 -> 47.40, EH2 98 -> 104.)

Separation of the off group {E902, EH1 asic, EL2} from the on group {Vortex, BP, EH2, C906}:

* source bytes (the old rule): EL2 47.40 / Vortex 50.37, gap 6 % (1.9 % / 2.8 % of the line at 49 MB on the old numbers).
* `_s` bytes: 13.34 / 14.65, gap 9.8 %.
* bytes in classes (9.37 off vs 9.19 on), bytes saved (8.78 vs 8.13) and the replicated ratio (0.70 off vs 0.63 on): **overlap**, useless.
* bytes kept by classes: 0.69 / 1.06, gap 53 % on the seven, but E906 (0.69) and EH1 hiperf (0.80), both on today at 88-97 MB, fall in the off range (EH1 asic 0.69): it fails on the extra designs, so it is not used.
* **`s_unique`: 4.56 / 5.17, gap 12.6 %, and consistent on the three extra designs** (E906 8.41, EH1 hiperf 7.03 on; HammerBlade 4.36 off).

## 2. Chosen criterion

`s_unique >= 4 860 000` bytes (middle of 4.56 .. 5.17): the bytes of source of the four-state bodies that would remain once identical ones are one. To flip, EL2 would have to grow 6.6 % or Vortex shrink 6.0 % (a uniform text change moves `s_unique` the same %), i.e. about 2x the old margin; EH1 asic (4.37, -10 %) and BP (6.52, +34 %) are further. Design decisions are the same as today for all ten designs above (checked gen-only, nothing flipped, so no confirming harness build was needed). Honest limits: it is still a static proxy (seven measured points, three off), and the measured executed footprint remains the ground truth; the margin is 6 %, not a different order of magnitude.

Implementation (`sshare.rs`): `footprint(src, cfg)` runs the unit scan and the class normalisation (`collect`, factored out of `share`, nothing rewritten); `decide()` returns a `Decision`; `lib.rs` computes it once, before the xslow pass (which now takes the decision: `xslow::enabled(src_len, sshare_on)`) and logs `shared four-state bodies: <quantity> = N >= (threshold T) -> on|off` with `CARC_NATIVE_LOG`. A text shorter than the threshold is off without measuring (`s_unique` <= text size). Cost: gen-only walls 6-26 s per design with the measurement (E902 6 s, C906 22 s), not separately timed.

Knobs: `CARC_SSHARE_FP_MIN=<bytes>` the threshold; `CARC_SSHARE_MIN=<bytes>` still the old rule (generated source bytes; `0` forces the pass, which the xspec reducers use); `CARC_NO_SSHARE=1` off. The xslow cap (56 MB of source, `MAX_BYTES`) is a separate size rule (v9-vtx2) and is unchanged.

## 3. Checks

* `cargo test --release -p carc-codegen-native --lib` 124 pass (`the_footprint_rule_follows_the_measured_designs`, `the_footprint_counts_the_bodies_a_class_keeps` new; the old size-rule test replaced); xspec `CARC_XB_CHECK=1` filtered on shared/slow_sequences/clocked_arms/sshare: 5 pass; fmt; clippy -D warnings on the crate clean.
* No synthetic 5 % shrink was produced (optional): Vortex at -6.0 % is the stated limit.
