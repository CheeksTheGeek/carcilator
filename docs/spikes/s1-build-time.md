# S1: can generated Rust build as fast as Verilator's C++?

Spike S1 of Carcilator design v2. Question: for large designs, can generated Rust build as fast as
or faster than Verilator's generated C++ with g++, which crate layout wins, and where rustc loses,
by how much and why.

Short answer: **yes, with the right layout.** Build against build, at the OpenTitan-scale
bytes-matched size: one crate per group of module definitions plus a top crate (layout b) cleans in
about 16 s wall (default -j32), against 40 s wall for Verilator's `make -j16`. Like for like at -j16
the CPU cost is 332 CPU-s vs 389-463, i.e. 70-85% of g++ (veer3 27.7 vs 37.1; ibex3 3.7 vs 12.4).
A single crate (layout a) loses badly (223 s wall; contended, about 150-220 s) because the rustc front end is serial and
takes about 90% of the wall time; LLVM opt level, codegen-unit count and optimisation backend
barely matter. After a one-definition change, layout (b) rebuilds in 1-3 s / 5 CPU-s against 35 s
wall / 396 CPU-s for Verilator's make step. Verilator additionally pays a verilate step (74 s
clean, 70 s again after any edit) which is a front-end cost Carcilator pays in its own form (not
measured here); with it Verilator is 114 s clean and 104 s per edit.

All raw data: `docs/spikes/s1-matrix.jsonl` (one JSON line per run), rendered in full in
`docs/spikes/s1-tables.md`. Tool sources: `tools/s1/`.

## Method

Machine: pve host, 32 threads, **shared and loaded** (loadavg 3-30 during runs). Wall times are
noisy; CPU-seconds (RUSAGE_CHILDREN user+sys) are the robust metric. Every row records the 1-minute
load at the start of the clean build (`load` column in the tables). Rows whose wall time is far
above CPU/parallelism are contended and are marked "(contended)" below; where I re-ran, I quote the
re-run. Toolchains: rustc 1.97.1 stable, 1.100.0 nightly (with the cranelift preview), g++ 14.2,
Verilator 5.053. ccache/sccache off everywhere. `CARGO_TARGET_DIR` and `TMPDIR` are per-variant.

### Verilator baselines (real designs, `tools/s1/verilator/`)

- ibex_top (lowRISC ibex), VeeR EL2 wrapper (with a patched memory model and wrapper, see threats),
  OpenTitan top_earlgrey (all pre-generated sources, `--no-timing`, `gen_ot.py` builds the file list).
- `verilator --cc --exe -Wno-fatal ...` then `make -j16 OPT_FAST=-Os|-O2 OBJCACHE=`. Binary
  `size` text for the model objects only (runtime excluded) is the code-size metric.
- Incremental: change one RTL line, re-verilate, `make -j16`, count changed .cpp and rebuilt objects
  (`vincr.sh`). The edited file is restored from a copy afterwards; the clones are clean.

### Synthetic Rust generator (`tools/s1/gen.py`)

A seeded generator that emits a cargo workspace shaped like a design hierarchy. Per module
Definition: a state struct `S` (f0..fN, f0-f3 inputs, f4-f7 outputs), `#[inline(never)]
chunkN(s)` straight-line functions of K ops each (default 1000), `#[cold]` init chunks, an `eval`
that interleaves chunk calls and child eval calls, and a `checksum`. Wide (>64-bit) values go
through a prebuilt `s1rt` rlib. Ops are `let`-per-op expression DAGs with known-bits tracking so
LLVM cannot constant-fold the program away (this took several iterations; checksums are identical
across opt level, CGU count, LTO, and layouts, which confirms the code is real and the variants are
the same program).

Layouts:
- **U** (a): one crate, per-Definition state structs, all Definitions as modules.
- **UC** (b): crate per group of Definitions (`g0..gN`) plus a `top` crate plus `bench`. With
  `lto=thin` this is layout (c).
- **F**: one crate, one flat `S` struct with `iN_fM` fields for every instance (what a naive
  "flatten everything" codegen would produce). Included to quantify the cost.
- **R8 / R8C**: as U / UC but 8 instances share each Definition (one function body, 8 state
  structs), so the code is 5-8x smaller. This models "one eval function per module Definition,
  not per instance".

Scales (hot ops = the "fast" ops of Verilator's `--stats`-like count from `cppstats.py`; cold ops
are init/slow-path):

| name | ops (hot) | cold | groups | stands for |
|---|---:|---:|---:|---|
| ibex, ibex3 | 8.3k, x3 | 3.2k | 4 | ibex_top |
| veer, veer3, veer5 | 56.8k, x3, x5 | 32.7k | 16 | VeeR EL2 |
| ot, ot3 | 669k, x3 | 467k | 64 | OpenTitan earlgrey |

**Op-matched vs bytes-matched.** The plain scales (ibex, veer, ot) match Verilator's op count, but
a Rust op compiles to much less machine code than a Verilator C++ op (Verilator expression trees
carry more work per op), so the plain scales under-size the Rust code. The "3" scales were
chosen so that model object text matches Verilator's (table below). **Use the bytes-matched rows
for the Verilator comparison; the op-matched rows are the lower bound.** `veer5` was a first
overestimate (see the correction under "Calibration").

Calibration, model text in KB (Rust `nm`-measured text of the generated crates, UC variant; Verilator
model-object `size` text, i.e. fast + slow objects, excluding the runtime):

| design | Verilator | op-matched Rust | ratio | bytes-matched Rust | ratio |
|---|---:|---:|---:|---:|---:|
| ibex | 132 | 41 (ibex-UC) | 3.2x | 133 (ibex3-UC) | 1.0 |
| VeeR | 1,038 | 366 (veer-UC) | 2.8x | 1,127 (veer3-UC) | 1.09 |
| OpenTitan | 13,394 (binary: 12.7 MB text) | 4,616 (ot-UC) | 2.9x | 14,070 (ot3-UC) | 1.05 |

Correction: an early VeeR figure of 2.05 MB double counted `Vel2*.o` and `V*root*.o`; the correct
number is 1.04 MB (binary text 1.11 MB). `veer5-*` (1,927 KB) is therefore 1.9x denser than
Verilator's VeeR and is kept only as an upper-bound stress row. The headline VeeR rows are `veer3`.

### Build matrix (`run_cfg.py`, `run_matrix.py`)

Per variant and config: clean `cargo build --release` (wall, CPU, peak RSS, load), no-op rebuild,
incremental build after flipping one operator in `chunk0` of one definition (restored afterwards),
generated-model text bytes, and a run of the `bench` bin (ns per eval cycle, state checksum).
Config tag `o2-c16-off` = opt-level 2, 16 codegen units, no LTO. Dimensions: opt 0/1/2/3, CGU
16/32/256, `lto = off|thin`, rustc `-C incremental` ("incr"), nightly LLVM, Cranelift
(`cl-`, nightly, `-Zcodegen-backend`), `-j` limits.

## Results

### 1. Verilator baselines

Wall s / user+sys CPU s, `make -j16`.

| design | verilate (wall, RSS) | C++ lines (files) | -Os build | -O2 build | model text | ops: fast / slow / signals |
|---|---|---|---|---|---|---|
| ibex_top | 0.55 s, 64 MB | 17.7k (9) | 3.3 / 12.3 | 3.5 / 12.4 | 132 KB | 8.3k / 3.2k / 380 |
| VeeR EL2 | 4.7 s, 212 MB | 120k (17) | 7.4 / 33.3 | 8.0 / 37.1 | 1.04 MB | 56.8k / 32.7k / 4.6k |
| OpenTitan | 74.0 s, 2.98 GB | 1.57M (123, 193 MB) | 39.9 / 389 | 40.5 / 463 | 12.7-13.4 MB | 669k / 467k / 52k |

OpenTitan per-function ops: median 116, p90 5,150, max 26.5k (457 hot functions). VeeR p90 is 3.5k.

Incremental, one-line RTL change (re-verilate + `make -j16 OPT_FAST=-O2`):

| design | edit | re-verilate wall / CPU | .cpp changed | rebuild wall / CPU | objects rebuilt | total wall |
|---|---|---|---|---|---|---|
| ibex | alu `+` to `-` | 1.8 / 0.5 | 9 / 9 | 3.6 / 12.5 | 13 / 13 | 5.4 s |
| VeeR | `ap.sub` to `1'b0` | 9.0 / 4.8 | 17 / 17 | 6.9 / 33.4 | 20 / 20 | 15.8 s |
| OpenTitan | uart_core const | 69.7 / 68.8 | 123 / 123 (185 MB) | 34.7 / 396 | 127 / 127 | 104 s |

Verilator's generated files are renumbered and reshuffled on every verilate, so any RTL change
is effectively a full rebuild. Verilator runtime: ibex 0.79 s per 2M cycles; VeeR 1.35 s per 200k
cycles. OpenTitan does not simulate (`DIDNOTCONVERGE` from AST oscillators with `--no-timing`), so
only its build was measured.

### 2. Headline: bytes-matched Rust vs Verilator

`o2-c16-off` (opt 2, 16 CGU, no LTO) stable rustc. Rust "clean" excludes any time to produce the
Rust source; Verilator "total" includes verilate, which is a front-end cost Carcilator also pays in
a different form (parse/elaborate/lower, not measured here).

| scale | variant | clean wall s | clean CPU s | incr wall / CPU (one def) | note |
|---|---|---:|---:|---:|---|
| ibex | Verilator -O2 | 0.55 + 3.5 | 12.4 | 5.4 / 13 | |
| ibex3 | UC (b), -j16 | 0.8 | 3.7 | 0.5 / 1.0 | |
| ibex3 | UC (b), -j32 | 0.9 | 4.3 | 0.6 / 1.1 | |
| ibex3 | U (a) | 1.9 | 3.8 | 2.0 / 3.7 | |
| ibex3 | F | 2.0 | 3.9 | 1.9 / 3.7 | |
| VeeR | Verilator -O2 | 4.7 + 8.0 | 37.1 | 15.8 / 38 | |
| veer3 | UC (b), -j32 | 1.8 | 32.8 | 0.9 / 1.9 | |
| veer3 | UC (b), -j16 | 1.9 | 27.7 | 0.9 / 1.9 | |
| veer3 | U (a) | 14.4 | 31.2 | 14.2 / 31.2 | |
| veer3 | F | 24.3 | 41.0 | 21.9 / 35.1 | |
| veer3 | R8C | 0.6 | 7.2 | 0.4 / 0.6 | shared definitions |
| OpenTitan | Verilator -O2 | 74.0 + 40.5 | 463 | 104 / 465 | |
| ot3 | UC (b), -j32 default | 15.7 | 461 | 2.6-3.0 / 5.4 | two reruns 15.9 and 15.6 s; first run 69.8 s was contended (load 15-30) |
| ot3 | UC -j16 (like for like with `make -j16`) | 21.0 | 332 | 2.7 / 5.4 | |
| ot3 | UC -j8 | 36.9 | 295 | 2.7 / 5.3 | |
| ot3 | U (a) | 222.7 (contended, load 27.5) | 324 | 155.8 / 322 | single crate; ot-U at op-matched size on a quiet machine: 51 s |
| ot3 | R8C | 10.1 (3.8 at -j16) | 66 (56) | 1.1 / 1.3 | shared definitions |

OpenTitan flat (F) was not run at the bytes-matched scale. At the op-matched scale it already takes
175 s wall (see 4).

### 3. Layout and flag results (op-matched VeeR scale, 56.7k ops; stable, clean wall s / CPU s)

Run-to-run spread, three repeats each (start loads 4-13, i.e. not an idle machine, but the results agree): veer-UC 0.7-0.9 s / 11.4-11.6 CPU, veer-U 4.1 s / 8.0 CPU,
ot-UC 5.5-6.3 s / 151-157 CPU, ot3-UC 15.6-15.9 s / 461-462 CPU (two repeats, load 8-18).

| config | U (a) | UC (b) | UC thin = (c) | F |
|---|---|---|---|---|
| o2 c16 | 4.1 / 8.3 | 0.8 / 12.5 | 2.6 / 14.6 | 6.3 / 11.7 |
| o2 c32 | 4.0 / 8.9 | 0.8 / 11.7 | 3.3 / 17.2 | 4.9 / 9.8 |
| o2 c256 | 4.0 / 9.8 | 1.0 / 13.5 | 3.2 / 17.3 | 6.0 / 12.0 |
| o3 c16 | 4.2 / 8.4 | 0.9 / 13.5 | 3.3 / 17.6 | 6.4 / 11.9 |
| o1 c16 | 4.5 / 9.4 | 0.8 / 11.5 | | 6.2 / 11.6 |
| o0 c16 | 3.8 / 4.6 | 0.6 / 6.2 | | 5.1 / 6.0 |
| U thin | 5.8 / 11.6 | | | 6.7 / 12.4 |
| nightly o2 | 4.2 / 7.9 | 0.8 / 11.4 | | 6.2 / 11.5 |
| cranelift o2 | 3.6 / 4.2 | 1.2 / 6.8 | | 5.6 / 6.4 |
| `-C incremental` o2 c256 | 5.2 / 11.9 (incr 1.6 / 1.8) | 0.8 / 12.1 (incr 0.3 / 0.4) | | |

One-definition incremental rebuild, layout (b), no LTO: 0.3-0.5 s wall / 0.4-0.8 CPU. With thin LTO
(c): 2.4 s / 7.3 CPU. Layout (a): same as clean (4.1 s) unless rustc incremental is on (1.6 s).
`-j4`: U 5.2 s, UC 3.4 s; `-j16`: U 5.8 s, UC 1.4 s (loaded machine).

Bytes-matched scale of the same dimensions (ibex3 / veer3 / ot3):

| config | ibex3 UC | veer3 UC | veer3 U | ot3 UC | ot3 U |
|---|---|---|---|---|---|
| o2 c16 off clean | 0.9 / 4.3 | 1.8 / 32.8 | 14.4 / 31.2 | 15.7 / 461 | 222.7 / 324 |
| thin LTO clean | 2.8 / 7.9 | 3.4 / 35.6 | 13.7 / 28.8 | 24.2 / 465 (contended) | |
| thin LTO incr | 2.8 / 5.4 | 2.9 / 14.8 | 13.6 / 28.4 | 10.1 / 139 | |
| rustc `-C incremental` clean | 1.1 / 5.1 | 1.9 / 35.5 | 12.7 / 30.1 | 16.6 / 487 | 179 / 400 |
| rustc incremental, one-def | 0.3 / 0.4 | 0.4 / 0.6 | 4.3 / 4.5 | 1.0 / 1.4 | 70.6 / 75 |
| cranelift o2 clean | 0.6 / 2.2 | 1.3 / 15.5 | 10.8 / 12.4 | 8.9 / 253 | 151 / 168 |

### 4. OpenTitan op-matched scale (668k ops, 1115 definitions, 64 groups)

| variant, config | clean wall / CPU | incremental one-def wall / CPU | ns/cycle |
|---|---|---|---|
| UC o2 c16 | 5.7 / 157 | 1.1 / 2.1 | 78k |
| UC thin (c) | 6.6 / 161 | 3.5 / 49 | 84k |
| UC o3 | 5.5 / 160 | 1.2 / 2.2 | 86k |
| UC o0 | 3.1 / 85 | 0.9 / 1.2 | 1.07M |
| UC nightly | 8.6 / 148 | 1.1 / 2.3 | 85k |
| UC cranelift o2 | 5.3 / 87 | 1.2 / 1.5 | 1.5M |
| UC rustc-incremental | 8.8 / 169 | 0.5 / 0.6 | 81k |
| U o2 c16 | 51.2 / 105 | 50.8 / 104 | 79k |
| U o2 c256 | 50.7 / 118 | 48.9 / 117 | 85k |
| U thin | 51.2 / 109 | 51.0 / 108 | 80k |
| U o3 | 51.5 / 110 | 51.2 / 108 | 80k |
| U o0 c256 | 43.0 / 51 | 55.9 / 62 | 1.06M |
| U cranelift o2 | 44.9 / 51 | 59.1 / 66 | 886k |
| U rustc-incremental c256 | 63.9 / 143 | 23.2 / 23.1 | 91k |
| F o2 c16 | 175 / 226 | 187 / 254 | 88k |
| F cranelift | 221 / 225 | 203 / 203 | 1.05M |
| R8C | 1.6 / 33 | 0.6 / 0.7 | 50k |
| R8 | 11.0 / 24 | 10.9 / 24 | 53k |

### 5. Where the time goes (`-Ztime-passes`)

| pass, s | ot-U (single crate, 668k ops) | ot-F (flat, 62k-field struct) |
|---|---:|---:|
| expand_crate | 4.3 | 5.1 |
| resolve | 2.7 | 2.8 |
| type_check_crate | **14.5** | **133.4** |
| MIR borrowck | 9.6 | 11.8 |
| generate_crate_metadata | 5.2 | 26 |
| codegen to LLVM IR | 1.6 | |
| LLVM passes + thinlto + finish codegen | 3.3 + 2.3 + 3.6 | about 4 |
| total (wall) | 50.1 | 195 |

For veer-U (56.7k ops), total 5.6 s: expand 1.5, typeck 1.2; LLVM is about 4 CPU-s of 8.3. At every
scale the pipeline up to codegen is serial inside one crate (peak RSS 5 GB for ot-U, 15 GB for
ot3-U), while LLVM is the parallel part and is a small fraction of the wall time. Hence the wall
time of layout (a) ignores `-C codegen-units`, opt level and backend. The nightly parallel front end narrows
but does not close the gap: ot-U with `-Zthreads=8` builds in 31 s wall / 151 CPU-s (vs 50 s /
105 CPU-s serial), still 5x slower than layout (b) (5.7 s) at the same op count. The F layout adds a quadratic
typeck cost on its 62k-field struct (133 s of 195 s), which per-Definition state structs avoid.

### 6. Eval-loop run time

Run time is only comparable between Rust variants (same program; identical checksums). It is not
compared to Verilator because the work differs (synthetic ops vs real logic). Representative
`ns/cycle`:

| scale | U o2 | UC o2 | UC o0 | UC cranelift o2 | R8C |
|---|---:|---:|---:|---:|---:|
| veer (56.7k ops) | 4,800 | 4,850 | 37,900 | 27,000 | 3,850 |
| veer3 | 18,640 | 14,930 | | 159,000 | 12,880 |
| ot (668k ops) | 79k | 78k | 1.07M | 1.5M | 50k |
| ot3 | 427k | 440-515k | | 5.1M | 161k |

Opt 2 vs 3, CGU count and thin LTO make no systematic difference (spread across repeated runs is
10-20% from machine load). Opt 0 and Cranelift are 5-20x slower. Shared definitions (R8) run 20-60%
faster than per-instance copies (smaller instruction footprint). Layout split across crates
(b) with no LTO loses nothing, because the hot calls are `#[inline(never)]` chunk functions anyway.

### 7. Function-size sweep

veer-scale design with 9 large definitions (72k ops, 4 groups), chunk size K = ops per generated
function; `o2-c16-off`. Compare only within the table.

| K (ops/function) | UC wall / CPU | U wall / CPU | ns/cycle (UC) |
|---:|---:|---:|---:|
| 200 | 4.8 / 18.7 | 8.2 / 19.0 | 7,871 |
| 1,000 | 5.1 / 19.2 | 9.9 / 19.5 | 7,266 |
| 5,000 | 6.0 / 22.1 | 10.3 / 22.7 | 6,997 |
| 20,000 | 8.2 / 28.5 | 16.1 / 28.8 | 6,992 |

CPU grows about 50% from K=200 to K=20000 (superlinear LLVM passes on huge functions); small
functions cost about 12% of run time (call overhead and lost cross-chunk optimisation) at K=200.
K of 1,000-5,000 is the sweet spot. Verilator's own p90 is 3.5-5k ops, which is in the same range.

## Findings

1. **The front end dominates, not LLVM.** For a single crate, 85-90% of wall time is serial
   expand/resolve/typeck/borrowck/metadata. Opt level 2 vs 3, CGU 16/32/256 and rustc's backend
   (LLVM stable vs nightly) change nothing measurable.
2. **Layout (b) wins wall time** because 64 crates are front-ended in parallel (cargo pipelines
   them): OpenTitan scale 15.7 s vs 222.7 s (contended; 51 s op-matched) for (a), and beats
   Verilator's 40 s g++ build step. It costs about 1.5x the CPU of (a) with small crates
   (op-matched ot 157 vs 105 CPU-s), and near parity once crates are dense (veer3 32.8 vs 31.2,
   ibex3 4.3 vs 3.8; ot3's 461 vs 324 is mostly -j32 SMT inflation, 332 at -j16).
3. **CPU is 70-85% of g++'s when compared at the same -j.** At -j16 vs `make -j16`: ot3-UC 332 vs
   389-463 CPU-s; veer3-UC 27.7 vs 33-37; ibex3 3.7 vs 12.4. CPU-seconds inflate with -j on this
   SMT box (ot3-UC: 295 at -j8, 332 at -j16, 461 at -j32), so always compare at equal -j. On a
   smaller machine wall time still holds: at `-j8` ot3-UC is 37 s, about Verilator's 40 s at -j16.
4. **Incremental is the large win**: 1-3 s for one definition changed (layout b, no LTO) against a
   full 104 s Verilator rebuild at OpenTitan scale. Layout (a) can use rustc `-C incremental`
   (ot3-U 70 s, ot-U 23 s) but still loses badly.
5. **Thin LTO hurts**: +1.5-3 s wall clean on small, no gain at large, and it destroys the
   incremental advantage (ot-UC one-def incremental 49 CPU-s with LTO vs 2.1 without; ot3 139 vs
   5.4). It buys no measurable run-time speed on this code because the cross-chunk calls are
   `#[inline(never)]`. Caveat: cargo's `lto = "thin"` includes std.
6. **Cranelift saves 30-45% CPU on a clean build but is 5-20x slower to run** and does not fix the
   serial front end (ot3-U 151 s vs 223 s, ot3-UC 8.9 s wall but 253 CPU). Debug builds only.
7. **Per-Definition (not per-instance) code is the biggest lever**: R8C builds 4-10x less CPU
   (ot3 66 vs 461 CPU-s) and runs 20-60% faster. One shared function body per module Definition
   with instance state passed in is both the smallest and the fastest model.
8. **A flat per-instance global struct (F) is a trap**: typeck is quadratic in field count; ot-F
   takes 175 s vs 51 s for U at the same op count. Per-Definition state structs avoid it.

## Recommendation

- **Layout (b)**: one crate per group of ~10-30 module definitions (sized by ops so each crate is
  at most roughly 10-20k lines and 64 groups for 1M-op designs), a `top` crate that wires them,
  `lto = "off"`. Do not use thin LTO in dev or CI; reserve it for an optional release profile
  only if profiling proves a cross-crate inlining benefit.
- **Backend**: LLVM, `opt-level = 2` (3 shows no benefit), `codegen-units = 16` (the value is
  irrelevant to wall time; 16 keeps RSS and CPU low). Stable toolchain is enough; nightly gives
  nothing. Cranelift only as an opt-in fast-debug profile (`opt-level = 0` equivalent).
- **Per-Definition state structs and shared Definition code** (instances pass state in); never a
  global flat struct. This also keeps typeck linear.
- **Function size**: target 1,000-5,000 ops per generated function; hard cap 20,000. Below about
  1,000, call overhead costs about 10% run time; above 5,000 LLVM CPU grows superlinearly.
- **Incremental**: with (b), plain cargo's per-crate fingerprints suffice; `-C incremental` is not
  needed and only helps the (a) layout. Group assignment should be stable across edits (a changed
  definition must only dirty its own crate and the top), so group by definition identity/hash
  rather than by position in an ordered list.
- **Budget**: expect the Rust side of a Carcilator OpenTitan-size build to be about 16 s wall /
  460 CPU-s on 32 threads (about 40 s at `-j8`), plus Carcilator's own generation time, which this
  spike did not measure. The generation step must fit in the roughly 100 s gap to Verilator's
  verilate+build time to claim parity.

## Threats to validity

- **Shared, noisy machine.** Wall times vary 2-5x when the host is busy (load 15-30 on some rows;
  e.g. first ot3-UC clean 69.8 s vs 15.7 s on a quiet machine; veer5-U incremental 308 s
  contended vs 20 s). I repeated key rows (3x) and quote CPU as the stable metric; the CPU column
  also moves 20-40% with SMT contention (ot3-UC 332-487 CPU-s).
- **Synthetic code, not real Carcilator output.** Op shapes (`let`-per-op DAGs, 64-bit-biased,
  some wide ops through a runtime crate) and the density of control flow are modelled, not
  measured on real generated code. Rust text per op is about 3x lighter than Verilator's; I
  compensated by bytes-matching text size (ratios 1.0-1.09) but time per byte in rustc may differ
  from time per op. Real code may have more complex types, generics, closures or trait use.
- **Op-count definition.** Ops are counted from Verilator's C++ with `cppstats.py` heuristics
  (statement-level assignments); op counts are comparable only roughly.
- **VeeR wrapper patches and pruned logic.** The VeeR top uses a patched memory model and wrapper
  (`tools/s1/verilator/el2_mem.patch` and `el2_veer_wrapper.patch`, against chipsalliance/Cores-VeeR-EL2
  45c9b42; apply them into `/mnt/bulk/carc-bench/work/*_patched.sv`) to verilate; some logic is pruned. The
  OpenTitan top uses `--no-timing` and does not simulate (oscillators), so no Verilator run-time
  baseline exists for it.
- **Verilate time is not the same as Carcilator's front end.** It is quoted separately; the Rust
  numbers do not include any time to produce the Rust source.
- **Compile opt level for Verilator** was `-Os`/`-O2` via OPT_FAST, no PGO, no `--x-initial`
  tuning, and only 1 run each. g++ at -O1/-O3 and clang were not tried.
- **Stable vs nightly toolchains**: measured at 1.97.1 and 1.100.0; rustc front-end speed changes
  between versions (the parallel front end, `-Zthreads=8`, was tried once on ot-U: 50 s to 31 s wall; it is
  nightly-only and not used elsewhere).
- **Run times are not compared with Verilator**, and ns/cycle has 10-20% run-to-run noise.
- **Disk and memory**: the ot3-U single-crate builds peak at 15 GB RSS; the sweep variants are
  small (9 definitions) and do not represent a realistic hierarchy.
- **cargo `lto = thin` includes std**, inflating its clean cost relative to a model-only LTO.
- **Only one hierarchy shape per scale** (balanced groups); skewed hierarchies where one huge
  module dominates a crate would reduce the layout (b) wall-time benefit (see the sweep, where
  4 groups of ~18k ops give 5-8 s walls).

## Reproducing

```
cd tools/s1
./gen_all.sh                       # writes /mnt/bulk/carc-target/s1/<variant>; ONLY=dense|sweep for those sets
python3 run_cfg.py <dir> <tag> --opt 2 --cgu 16 --lto off   # one config
python3 run_matrix.py core|extra|ot|dense|sweep <scale>
python3 report.py <jsonl> [scale-prefix...]
verilator/vbench.sh, verilator/vincr.sh   # baselines (see script headers)
```
