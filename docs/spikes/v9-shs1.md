# v9-shs1: shared-body call overhead on BlackParrot 1x1: small classes stay unshared, the X-present epilogue scans only when the plane changed (cycles -2.5 % cmark, -2.1 % dhry; instructions -4.4 % / -4.6 %)

Lane v9-shs1 (2026-11-16), branch `lane/v9-shs1` from main 917e9707. CPUs 8-11,24-27 (measurements on CPU 11, 27 idle), scratch `/mnt/ssd/carc-lanes/v9-shs1` (deleted at hand-back).
Workload as v9-xplane / v9-bp1: RTLMeter BlackParrot 1x1 `cmark +iterations=1` and `dhry +iterations=400`, `+verilator+quiet +init_mem=prog.mem`, LRM default (four-state), the harness command line (`rtlmeter_carc.py BlackParrot:1x1`,
`NATIVE_ONLY=1 RTLMETER_COMPAT=0`, `COMB_NBA_BLOCKING=blackparrot`). `perf stat` `cycles:u` / `instructions:u`, min / median of N interleaved runs on CPU 11. Stdout (lines starting `- ` and the `$finish` line dropped)
is **identical to RTLMeter's Verilator `Vsim`** (cmark md5 1e8cf167, dhry 671e44bf) and identical between base and every variant.
Harness builds of BlackParrot 1x1: **4 of 4** (base 917e9707; K=100 + epilogue; K=400 + epilogue; K=1600 + epilogue), each 159 s. E902 / EL2: gen-only, text compared (section 4).

## 0. Result

| | base 917e9707 | this lane (K=400) | change |
|---|---:|---:|---:|
| cmark 1: cycles G, min / median of 11 | 33.837 / 34.032 | **32.985 / 33.263** | **-2.5 % / -2.3 %** |
| cmark 1: instructions G | 60.148 | 57.523 | -4.4 % |
| dhry 400: cycles G, min / median of 7 | 19.462 / 19.626 | **19.056 / 19.176** | **-2.1 % / -2.3 %** |
| dhry 400: instructions G | 30.476 | 29.082 | -4.6 % |
| E902 cmark, EL2 dhry | the pass is off on both (`s_unique` 2.99 / 4.56 MB < 4.86 MB): generated source identical to base (only the crate-name hash in `Cargo.toml` differs), so cycles and instructions are the base's by construction |

Run-to-run noise of the loaded host is about +-0.5 % in cycles (the base alone measured 33.77, 33.81, 33.84 and 34.61 G min in four sets), instructions are exact. Two changes, both default on:

1. **Classes of shared four-state bodies whose sharing saves little stay unshared** (`sshare::share`, `UNSHARE_K` = 400; `CARC_SHS_UNSHARE_K=<n>` sets it, `CARC_NO_SHS_UNSHARE=1` or `=0` turns it off; a run that forces the pass with `CARC_SSHARE_MIN` shares everything unless K is given, so the existing reducers keep their shared bodies).
2. **The X-present epilogue of a part store rescans the unknown plane only when the store changed it** (`xepi_text`, `CARC_NO_XEPI=1`): `qput_prc` (the window form that already reports a change) replaces `qput_pr` in the shared bodies, and `else if <bit set> { plane_nz(..) }` becomes `else if chg && <bit set> {..}`.

## 1. Re-profile (base, cmark 1)

`perf record -e instructions:u -c 200003` of the harness binary (`CARC_NO_HUGE_TEXT=1` so that perf names the text; function symbols exist without line tables), classes by symbol name (a sample is charged to its function: no inline split this time):

| class | % of instructions, base | with K=100 + epilogue |
|---|---:|---:|
| `dw` (dirty walk, clusters inlined) | 41.4 | 41.5 |
| `shs<K>` (shared four-state bodies) | 15.2 | 14.6 |
| `dc<N>_x` | 8.6 | 8.2 |
| `crun` | 7.7 | 8.1 |
| `dc<N>` | 6.9 | 6.9 |
| `u_s` (unshared four-state bodies) | 3.5 | 4.1 |

Numbering: the class numbers of the harness build and of `gen.py` differ (different `shs` numbering for the same text); only the harness binary's names mean anything for a profile.

Why the encoder family is shared, and what its calls pass: `bsg_encode_one_hot` of BlackParrot is a tree of 226 unit bodies (stages of 1 to 7 bits) of one shape: `or put2 qput_pl qsel_pl2 sel` over a 448-bit split variable. The units differ only in the offsets of the two windows and of the store
(`sh_k` entries 68, 70, 132, ...) and in the variable's fields (`sh_t` offsets of the planes): 8 `shs` classes of 105, 56, 28, 14, 14, 8, 7 and 4 members, 17 table entries each (`static T: [u32; 8]`, `static K: [u64; 9]`), 8.3 % of all instructions after the xplane lane. They are shared because the 226 copies of the
same 1.3 KB body are what sharing exists to remove (the executed `_s` footprint 250 -> 137 KB, v9-sshare). Per call, the disassembly of one body (`shs302` of the K=100 build): about 15 instructions of prologue and epilogue (six pushes, six pops), 12 table loads, three part selects of 25-30 instructions each (range test, limb index and clamp, two aligned loads and a funnel shift per plane), a store of about 35 (window masks built at run time, two read-modify-writes
per plane), the X-present bit update about 25. The table loads and prologue are the 5.8 % of v9-xplane; the selects and the store are what the shared form cannot fold.

The other large single class, `shs459` (2 members, a 68 KB body, 563 table entries, 2.2 % of instructions), is not table-load bound: its hot 256 bytes (37 % of its samples) copy 48-byte values through the stack with 16-byte loads that straddle two 8-byte stores (a store-forwarding stall); that is a code-shape problem of `Qn` values of 65-128 bits, not of sharing, and was left alone (section 5).

## 2. The experiments (BlackParrot 1x1 cmark 1, harness builds)

| variant | classes left unshared | instructions G | cycles G min / median (n) |
|---|---:|---:|---|
| base | 0 of 906 | 60.148 | 33.837 / 34.032 (11) |
| K=100 + epilogue | 217 | 59.365 (-1.3 %) | 33.827 / 34.109 (11): neutral in cycles (33.597 / 33.956 and 34.614 / 34.889 in two earlier sets) |
| **K=400 + epilogue (landed)** | **566** | **57.523 (-4.4 %)** | **32.985 / 33.263 (11, -2.5 % / -2.3 %)**; 33.258 / 33.402 and 33.612 / 34.067 in two more sets |
| K=1600 + epilogue | 794 | 55.932 (-7.0 %) | 33.894 / 34.124 (7): no better than K=400 (the footprint of the extra copies takes back what the instructions give) |

The rule: a class of four-state unit bodies (`shs`; arms, dual and instance-replicated kinds keep their own rules) stays unshared when `(members - 1) * body_bytes <= K * table_entries`, i.e. when the text that sharing saves is at most K bytes of source per table entry the shared
body loads at the head of every call (about one instruction per entry): the class pays for sharing in instructions on every call and gets back only the text of the duplicates. It is a size / instance heuristic on the class, not a list: a two-member class with a 1.3 KB body and 17 entries (1.3 KB
saved, 76 bytes per entry) is unshared at every K above 76; the encoder classes of 105 and 56 members (7.8 and 4.1 KB per entry) are shared at every K tried. The text of the unshared units is their own `_s` bodies, in the cold section like the shared ones, so a class that never runs costs nothing at run time.
K=100 (217 classes) mostly shows that the epilogue change alone does not move cycles; the gain is the unsharing, and it saturates at a few hundred bytes per entry.

(a) "registers instead of tables" for the encoder family was not tried: `CARC_SSHARE_ARGS=1` (values as arguments of a tail call) was measured not better before this lane (v9-sshare), 17 values do not fit the six argument registers, and the unit wrappers of the hot classes are large (105 / 56 members) so a constant-folding specialisation is exactly the footprint the pass removes.
(b) the fused "or of two windows stored at a third" helper was not built: the loads, shifts and masks that make the 25-30 instructions per access are the same in a fused form; the saving would be the range tests and the Qn intermediates that LLVM already folds (estimate 20 of about 140 instructions per call, 1 % of the run), below the +-0.5 % noise of the cycle measurement and with a text-pattern match on generated bodies to maintain.

## 3. Tests

* `xspec.rs::the_x_present_epilogue_of_a_part_store_in_a_shared_body_scans_only_when_the_plane_changed` (`tests/sv/xspec_shs1.sv`: five instances of one module fill a 192-bit variable with three 64-bit stores at instance-specific offsets, 216 combinations of known / X / Z inputs, then known-over-known with one part X, then the last unknown part cleared and set again): native equals the interpreter with `CARC_XB_CHECK=1` (the xb bit is verified against the plane after every body) with the change and with `CARC_NO_XEPI=1`; the source holds `else if chg && ` and `qput_prc(` only with the change.
* `xspec.rs::a_small_class_of_four_state_bodies_is_left_unshared_by_the_size_rule` (the v9-xplane reducer): K=0 holds `pub fn shs`, K=1000000 none; native equals the interpreter both ways.
* `part_selects_and_stores_of_a_wide_variable_in_a_shared_body_take_the_window_forms` (v9-xplane) accepts `qput_prc`.

## 4. E902 and VeeR-EL2

Both are below the footprint threshold of the pass (`s_unique` 2.99 and 4.56 MB against 4.86 MB), so no shared body exists and neither new rule runs. Generated sources of base and this lane: identical `n_top`, `n_c*` text (a recursive diff of the generated crates differs in the hash in the crate name of one `Cargo.toml` only); E902 and EL2 are therefore the same binary
modulo that name. No harness build was spent on them.

## 5. What is left

1. The encoder family is still about 8 % of the instructions after K=400 (it stays shared: 105 / 56 members): per-call window arithmetic (descriptor tables with the limb index, the clamped next limb, the shift and the masks precomputed by the unit's own `static` would save about 8 instructions per access) is the next step, worth about 1 % and needing a normaliser that knows which literal is an offset.
2. `Qn` values of 65-128 bits move through the stack with 16-byte loads over two 8-byte stores (`shs459`, 2.2 %): a store-forwarding stall inside the plane bodies, in `Qn::put` / copies, not in sharing.
3. K is a text-size ratio; a hotness input (the schedule knows which clusters are guarded by X-present bits) would let the rule unshare exactly the executed classes.

## 6. Gates

`cargo fmt --all` clean; `cargo clippy --release -p carc-codegen-native -p carcilator-rt --all-targets -- -D warnings` clean; `CARC_XB_CHECK=1 cargo test --release --no-fail-fast -p carc-codegen-native`: every test binary ran, 0 failed (xspec 238 passed incl. the two new tests). Not run (speed override): regressions, the scheduling filter.
