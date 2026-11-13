# v9-dlayout: data-cache misses of the model state (EL2, E902, EH2 asic at the LRM default)

Base 041767cd (main 705b51ff + lane/v9-cyc). CPUs 0-1,16-17; counts from `perf stat` on CPU 1 (sibling 17 idle), **min of 11 interleaved runs**, Verilator re-measured
in the same set; load average 20-35, so cycles are labelled noisy (spread 2-9 %); `instructions:u`, `ls_any_fills_from_sys.local_l2:u` (= L1d fills from L2) and
`branch-misses:u` are the metric. Tools: `tools/bench/v9dlayout/` (`gen.py` gen-only run at the harness's flags, `gb.sh` free crate build + an
`SDBASE` print of the state struct's address, `rec.sh` IBS-op record with maps, `layout.py` byte offsets of every field from the generated source, `attr.py`/`dens.py`/`hot.py`
attribution by field and by function, `evalord.py` offline model of alternative field orders, `cmp.sh` interleaved min-of-N incl. Verilator).
EL2 = TRST-fixed testbench `dhry +iterations=1000`; E902 `cmark +iterations=2`; EH2 asic `dhry +iterations=300`.

## 1. Result

Two static rules landed (default on, off switches, reducers), one static family tried and negative (section 4).

| change | EL2 dhry L1d fills | E902 cmark L1d fills | EH2 asic dhry fills | instructions | cycles |
|---|---|---|---|---|---|
| base (v9-cyc models) | 196-225 M | 142 M (124 M in another set) | 172 M | 28.640 G / 31.602 G / 23.065 G | see section 5 |
| 1. X-present counters `cx` narrowed (u32 -> u8; u16/u32 when a set has more than 255/65 535 bits), `CARC_NO_CX_NARROW=1` off | 225 -> 168 M (**-25 %**) | -3 % (124 -> 120 M), -17 % in the aligned set (153 -> 128 M) | n/m | +0.02 % (EL2 28.6398 -> 28.6446 G) | flat within noise |
| 2. unknown planes `qx<i>`/`nx<i>` ordered like the value planes, `CARC_NO_QX_ORDER=1` off | no change (168 M both) | 120 -> 94 M (**-21 %**; -25 % in the aligned set, 128 -> 96 M) | | 0 | flat within noise |
| 1+2 (the generator now) | 196-233 -> 168-171 M (**-14 to -27 %**) | 142 -> 92 M (**-35 %**) | 172 -> 120 M (**-30 %**) | +0.02 % / -0.006 % / +0.0004 % | EH2 -3.2 % (min), EL2 +0.7 %, E902 +3.5 % (lottery, below) |

`--two-state` generated code is byte-identical to the base (EL2 gen-only diff, paths excluded): `cx` and `qx` exist only in a four-state build.

What the numbers say about the user's goal: **L1d fills fall 14-37 % but cycles do not move on EL2 and E902**, because the cost of an L2-hit fill is hidden (EL2 backend-bound slots
are 10.8 % of the total, E902 8.7 %; frontend-bound 43-48 %, v9-cyc section 2). Data layout is not what separates EL2/E902 from Verilator; the front end is.

## 2. Attribution (EL2 dhry, LRM default; IBS-op samples with data addresses, 9 runs merged = 230 k samples of the state; E902 one run, 33 k)

State struct `D0` of EL2: **74 256 bytes** (`qv` value planes 12 919 fields 26 462 B, `qx` unknown planes 26 462 B, `cx` counters 9 160 B (2 290 x u32), `xb` X-present bitmap 1 936 B,
`nb` 1 936 B, wide `v` 3 247 B, rest < 1 KB) plus the rest of `World` (testbench frames, `BitVec` memories, kernel) and the stack, in the simulation thread's 1 GB stack
mapping (`World` is moved into `real_main`'s frame). L1d is 32 KB (512 lines), L2 1 MB. Verilator's `Vsim___024root` is 296 KB (EL2), 1.32 MB (E902), 473 KB
(EH2), but holds the memories by value and one byte per `CData` signal; its hot data is the flat 1-byte-per-signal image (about 13 k signals = 13-20 KB: fits L1d, 0.2 fills per 1 000
instructions against our 6-8).

L1d-miss samples of the base by what is hit (`attr.py`; IBS "L2 hit" = L1 miss; IBS sample noise is about 3 %, the PMC fill count is the arbiter):

| EL2 base | share of D0+World accesses | share of L1d-miss samples | hot lines (>= 1 sample, 9 runs) | hot bytes | lines if the hot bytes were packed |
|---|---:|---:|---:|---:|---:|
| `qv` value planes | 42 % | 39 % | 393 of 413 | 15 303 (5 923 of 12 919 fields) | 239 |
| rest of `World` / call stack | 31 % | 20 % | about 126 (50 % of the accesses on 7 lines) | | |
| `qx` unknown planes | 7 % | 16 % | 183 of 413 | 4 075 (606 fields) | 64 |
| `v` (wide), `xb`, `cx`, `dm`, arrays/heap | | 8 %, 5 %, 1.5 % (IBS), 0.6 %, 8 % | 55, 32, 144 (u32), 4 | 3 199, 1 936, 9 160, 160 | |
| by function: dirty walk `dw` (clusters inlined) 29 %, `dc_x` 21 %, `dc` 9 %, `u_s` 10 %, `u_f` 4 %, `cra` 4.5 %, `static_eval` 4.6 %, runtime 6 % | | | | | |

Reading: the hot set is **about 860 lines (55 KB) against 512**, so the misses are capacity misses spread over every class; a fill saved anywhere frees a line for everyone else.
That is why shrinking `cx` (hot, dense, 9 KB, loaded at every cluster entry) removed 25 % of the fills although IBS puts only 1.5-5 % of the miss samples on it.
Hot fields are **scattered**: only 46 % of the `qv` fields and 4.7 % of the `qx` fields were ever sampled, yet they sit in 95 % / 44 % of the lines.

E902 (state 33 696 B: `qv` 9.9 KB, `qx` 9.9 KB, `cx` 4.2 KB): 44 % of the L1d-miss samples are in the rest of `World` and the call stack (runtime `BitVec`/kernel code of the event-driven
testbench: `rt` functions 34 %), 21 % in the heap (memories), 14 % `qv`, 9 % `qx`; the state struct is a minor part, which is why rule 2 buys fills but the remaining 4 fills per 1 000 instructions stay.

## 3. The rules

1. **`cx` counters** (`stat.rs`, the `cx` field and its initialiser): `s.cx[k]` counts the set bits of the k-th tested set of the X-present bitmap and never exceeds the number of
   bits of that set; the field is `[uN; sets]` with the narrowest N that holds the largest set (EL2, E902, EH2: u8). Entries are read as `s.cx[k] as u64`, so the code is the same
   `movzx` + `test`; the instruction count is unchanged. Reducer `the_xpresent_counters_are_the_narrowest_integer_that_holds_their_set` (`tests/xspec.rs`, `tests/sv/xcx_wide.sv`: one
   step reads 300 separate four-state bits, so its counter needs u16; `CARC_XB_CHECK=1` verifies every counter against the bitmap at each cluster entry): native equals the interpreter
   in all variants; red with `CARC_NO_CX_NARROW=1` ("a small set does not use u8 counters").
2. **`qx` order** (`fieldorder.rs`): `qx<i>`/`nx<i>` joins the sorted scalars as a region of its own behind the value planes (after the `nv<i>` shadow planes), by the same key (clocked-unit variables
   first, widest first, cluster of the writer, `nx` after its `qx`). Before, they sat last in variable order. Unit test `unknown_planes_follow_the_order_of_the_value_planes_in_a_region_of_their_own`;
   reducer `the_unknown_planes_are_ordered_like_the_value_planes` (native == interpreter, the `qx` lines precede `init_done` on and follow it with `CARC_NO_QX_ORDER=1`; red with the switch).
   The struct also shrinks: EL2 `D0` 74 256 -> 64 288 B with both rules (6 870 B of `cx`, 3 098 B of padding between `u64` unknown planes and `u8` neighbours); E902 33 696 -> 29 552 B.

Measurement aids kept: `CARC_LAYOUT_STATS=1` (generation time: mean lines per cluster of the value and unknown planes, from the laid-out struct) and `CARC_LAYOUT_DUMP=<file>` (rank/hot of every variable
and the reads/writes of every cluster, for offline studies).

## 4. Tried and negative

| experiment | result |
|---|---|
| offline model of **static orders of the value planes** (`evalord.py`, the real hot-field set of the 9 IBS runs, exact `repr(C)` packing): current (hot, size class, writer rank); no hot key; declaration order; size class + declaration order; declaration-order blocks of 32 / 128 / 512 / 2 048 variables, with and without the hot key | lines holding a hot field 393-457 (model of the current layout 397: the model reproduces the 393 measured); lines holding 90 % of the accesses 187-208. **Every static order is within +-5 %**; none gets near the 239 lines of a perfect packing. Hot fields are interleaved with cold ones at the grain of one cluster (12 steps, about 70 variables), whatever the order |
| **rank = first reader's cluster** (brief candidate b) and **rank = earlier of reader and writer** (`CARC_LAYOUT_RANK`, removed again), EL2 dhry | fills 170.7 M / 167.9 M against 170.4 M (writer rank, current): no change |
| unweighted metric `CARC_LAYOUT_STATS`: mean lines per cluster of the value planes: current 7.13, declaration order (`CARC_LAYOUT=old`) 6.47; unknown planes 5.81 (variable order) vs 6.43 (rank order) | the metric (every cluster counted once) disagrees with the measurement in both directions (`CARC_LAYOUT=old`: 190 M fills vs 171 M; rank-ordered `qx`: equal on EL2, -22 % on E902): the activity of the clusters decides, which only a profile has |
| (c) dirty/mark bytes of a step contiguous | already so: `dm`/`om`/`cm`/`rn`/`qp` are 160 + 8 + 88 + 88 + 8 bytes (4 lines) |
| (d) narrower storage | `cx` landed; value/unknown planes are already the narrowest integer; bit-packing one-bit planes would put a shift and a mask on every access of the hottest code |

**What would pay and is not static:** a hot-aware order (the 606 hot `qx` fields in 64 lines instead of 183, the 5 923 hot `qv` fields in 239 instead of 393: about 270 lines, 17 KB). The hot set
is a property of the workload (the `CARC_XLIVE` profile of v8-xlive is the existing opt-in route); a static predictor of "this variable is X-live / this cluster is active" does not exist at generation time.
Not done: bit numbering of `xb` by rank (the hot bits are as scattered as the planes), stack footprint of the `dw`/`u_s` frames (about 126 hot lines: code generation, not layout).

## 5. Before / after against Verilator two-state (min of 11 interleaved, cycles noisy)

| | base cycles | new cycles | Verilator cycles (same set) | base / Verilator | new / Verilator | brmiss base -> new | fills base -> new |
|---|---:|---:|---:|---:|---:|---|---|
| EL2 dhry | 11.054 G | 11.136 G | 10.928 G | 1.011 | 1.019 | 25.6 -> 27.0 M | 196 -> 168 M |
| E902 cmark, default code layout | 11.740 G | 12.151 G | 10.740 G | 1.093 | 1.131 | 20.0 -> 25.7 M | 142 -> 92 M |
| E902, same crates with `-C llvm-args=-align-all-functions=6` (code-layout control) | 11.485 G | 11.597 G | 10.740 G | 1.069 | 1.080 | 18.8 -> 19.1 M | 140 -> 103 M |
| EH2 asic dhry | 15.629 G | 15.127 G | 17.619 G | 0.887 | **0.859** | 99.0 -> 94.9 M | 172 -> 120 M |

The E902 default-layout +3.5 % is the branch-miss/front-end lottery that v9-e902 found (18 -> 25 M mispredicts from a trivial code change; top-down: front end 44.9 -> 48.0 % of slots, `bp_de_redirect` 0.10 -> 0.57
per 1 000 instructions, back end 8.7 -> 7.8 %, fills 4.7 -> 3.3 per 1 000): the same generated crates with 64-byte-aligned functions show +1.0 % and -0.5 % in two sets. It is code placement, not data;
it is reported rather than hidden. **The target (default single build below Verilator on EL2 and E902) is not met by data layout: instructions are equal, the model's L1d fills fell by a quarter to a third, and
the cycles did not follow.**

## 6. Verification

`cargo fmt --all --check`; clippy `-D warnings` (workspace excluding carc-passes carc-ast carc-emit carc-sched, all targets, release); `fieldorder` unit tests (5); the two reducers; `CARC_XB_CHECK=1 cargo test --release --no-fail-fast -p carc-codegen-native` in full once (0 failed; xspec 175 passed, 2 ignored; lib 102 passed); stdout md5 of every run equal to the base's and Verilator's (EL2 526586cb, E902 2a2c198b, EH2 e1948134); `--two-state` generated code of EL2 byte-identical. Harness builds: EL2 1, E902 1 (base); every
other number is a free rebuild of a generated crate (gen-only, `gb.sh`).
