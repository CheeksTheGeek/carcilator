# v9-piton: OpenPiton dhry, 1.62x Verilator's time: the dense round sampled 963 change terms in every round

Base e0eedf60 (main + v9-bphot + v9-otfast). OpenPiton 1x1, harness flags of `tools/bench/rtlmeter_carc.py` at the LRM default (`RTLMETER_COMPAT=0`, `--legacy-change-init`), native only.
CPUs 24-27, cycles on CPU 25 (27 idle): **min / median of 11 interleaved runs** with Verilator 5.053 in the same set; instructions and branch misses exact (`perf stat`, `instructions:u`).
dhry is run at `+iterations=60` / `120`: the slope is the steady state, the intercept the boot. Sampled profiles: `perf record -c 500000 -e instructions:u` (and `cycles:u`), slope between the two
runs, classified by leaf symbol. Top-down: `tools/bench/v9cyc/td.py` (3 runs per counter group). Scratch `/mnt/ssd/carc-lanes/v9-piton` (deleted at hand-back).
Builds: OpenPiton 1x1 four (`def` = base, `nosh` = `CARC_NO_SSHARE=1`, `sp` = `CARC_SPARSE_MIN=1000`, `new` = the change), EL2 and E902 one each (the new binary; their generated code equals the base's, section 4).

## 1. The numbers at e0eedf60

| | cycles G (dhry 120) min / med | instructions G (60 / 120) | per iteration (slope): instructions M / cycles M | branch misses M (120) | IPC |
|---|---|---|---|---:|---:|
| Verilator | 3.196 / 3.22 | 5.261 / 8.519 | 54.3 / 20.4 | 2.67 | 2.67 |
| base | 5.189-5.203 / 5.23 | 6.248 / 10.769 | **75.4 / 34.4** | 20.3 | 2.07 |

Instructions are 1.39x Verilator's per iteration (1.26x in the whole 120-iteration run, the boot being cheaper than Verilator's: hello 0.809 G against 0.992 G) and cycles 1.63x at 120 iterations
(1.68x per iteration): so 1.39x of the gap is instructions, the other 1.2x is IPC (2.07 against 2.67). v9-opdhry's 70.25 M per iteration (its final) is 75.4 M here: the extra 5-6 M are the shared
four-state bodies (`shs`, below), which the size rule of v9-bphot (56 MB) now also applies to OpenPiton (72 MB of generated source).
dhry boot (intercept) is 1.7 G instructions for ours and 2.0 G for Verilator's; the boot is not where the time is.

### 1.1 Instruction profile by class (M instructions per iteration, slope between 60 and 120)

| class | base | **new** | Verilator two-state-equivalent (v9-opdhry, `--two-state`) |
|---|---:|---:|---:|
| dirty walk `dw` (inlined fast clusters) | 18.37 | 18.15 | 1.84 (+ `dc` 30.4) |
| `static_eval` (trigger sampling of the dense round) | **9.70** | 0.14 | 8.24 |
| shared four-state bodies `shs<N>` (v9-sshare) | 9.67 | (in `other`, section 3) | |
| fast cluster bodies `dc` | 7.08 | 6.70 | |
| slow sequences `dc_x` | 6.51 | 8.07 | 0 |
| `crun` / `ccm` / `cra` | 4.41 | 4.23 | 3.08 |
| event kernel | 4.07 | 4.17 | 2.79 |
| `u_f` / `u_s` / `u` | 3.33 / 2.75 / 0.59 | 2.50 / 2.13 / 0.55 | |
| `rmv` (round-moved checks) | 2.94 | (in `other`) | |
| `BitVec` / `ops` / smallvec / malloc | **0.33** | 0.20 | -0.05 |
| unknown (libc `memcpy`, kernel item queue) | 2.33 | | |
| total | 75.36 | 63.24 | 53.45 |

There is **no runtime-helper construct** in the steady state: `BitVec`/`ops`/`smallvec`/`malloc` are 0.4 % of the instructions (v9-otfast's 1600-bit keccak case does not occur: OpenPiton's widest hot
values are the 512-bit cache lines, which are typed planes). Boot: hello is 0.81 G against Verilator's 0.99 G, also without a helper hot spot.

The largest class that is not the design's own logic is `static_eval`: 9.7 M per iteration (12.9 %, 15.7 % of the cycles). With 1 300 rounds per iteration (4.4 per simulated cycle; 258 cycles per
iteration) that is **7.5 k instructions per round**, and the generated text says why: `static_eval` of the dense round holds 963 sampled triggers

```
let t957; { let c = (s.g0.qv30364 as u8) | ((s.g13.qx30364 as u8) << 1); t957 = s.g24.tp957 != c || xie || cf; s.g24.tp957 = c; }
```

of which 13 are clock edges and **950 are change terms** (`always @(a or b)` blocks that `promote_level_latches` turns into static clocked groups: OpenPiton's Verilog-2001 sensitivity lists;
861 on a `u8` two-plane variable, 102 on `u16`), plus 1 450 lines of group flags and dispatch words, then `rmv*` (2.9 M). Every round compares all 963 against their last sample (11-14
instructions each) although a round moves a handful.

### 1.2 Top-down (3 runs per counter group, dhry 60, per 1 000 instructions; slots %)

| | Verilator | base | new |
|---|---:|---:|---:|
| IPC | 2.65 | 2.08 | 1.73 |
| retiring / bad-spec / frontend / backend | 45.0 / 1.2 / 29.7 / 25.3 | 34.6 / 3.3 / **56.3** / 5.4 | 28.8 / 3.3 / **60.4** / 5.6 |
| L1i fills from beyond L2 (`ic_cache_fill_sys`) | 1.3 | **20.7** | 24.9 |
| L1i fills from L2 | 82.5 | 55.3 | 48.3 |
| L1i misses | 97.3 | 88.0 | 85.5 |
| op-cache dispatch share (`de_src_op_disp.op_cache`, of 1 000 instr) | 72 | 298 | 382 |
| L1d load misses | 2.2 | 14.4 | 13.8 |
| branch mispredicts | 0.38 | 1.88 | 2.73 |
| `ex_no_retire.empty` | 12 | 69 | 121 |

The cycle gap that is not instructions is the front end (56-60 % of the slots against 30 %): the generated code's executed footprint does not fit the L2 (20 fills per 1 000 instructions from beyond it,
Verilator 1.3), the same picture as BlackParrot (v9-bphot) and C906. The data side is 5 % of the slots. Cycles by class follow the instructions closely (`dw` 24.9 % of the cycles for 22.6 % of the
instructions, `static_eval` 14.9 % for 15.7 %, shared bodies 9.4 % for 11.3 %): no class is out of line, L1i fills from beyond L2 are spread the same way (`dw` 35 %, `dc` 14 %, `dc_x` 8 %,
`static_eval` 7.5 %), so a cycle gain comes from fewer instructions of every class or from a smaller footprint, not from one hot function.

### 1.3 The shared four-state bodies are instruction-heavy and cycle-neutral on OpenPiton (not the fix)

v9-bphot's size rule (56 MB) now includes OpenPiton 1x1 (72 MB). `CARC_NO_SSHARE=1` (`nosh`), dhry 120, 11 interleaved: **cycles 5.189 / 5.230 G with the pass, 5.180 / 5.234 G without**,
instructions 10.769 G against 9.730 G (the pass costs 8.7 M instructions per iteration, 12 %), branch misses 20.3 M against 25.8 M. Cycle-neutral to the noise, so the 56 MB rule stays as it is
and no change is made there (a cheaper table lookup in the shared body would be a different lane).

## 2. The change: the sparse trigger round for designs with many change terms (default on, `CARC_NO_SPARSE_CHANGE=1` off)

The sparse round (v8-nvdla3, `sparse.rs`) samples only the trigger sources a writer marked and runs the groups from a bitset; it was generated from 3 000 triggers plus groups (C906, NVDLA, BlackParrot,
EH2). OpenPiton has 1 014 triggers and 354 groups: dense. `CARC_SPARSE_MIN=1000` on the base source: **dhry 120 cycles 5.193 -> 4.301 G (-17.2 %), instructions 10.769 -> 8.787 G (-18.4 %)**,
stdout identical, branch misses 20.4 -> 21.6 M. EH1 asic had the sparse round forced on with the same knob in v9-eh1 and it was flat (instructions -9.9 %, cycles -1 %, branch misses 71 -> 132 M): its
880 triggers are 448 one-bit edges that `trigvec` (v9-trig) samples sixteen at a time and 0 change terms. The knob that separates the two is the number of **distinct change terms**:

| design | triggers | distinct change terms | groups | sparse round (base -> new) |
|---|---:|---:|---:|---|
| E902 cmark | 90 | 1 | 21 | off -> off |
| EL2 dhry | 47 | 5 | 15 | off -> off |
| EH1 asic | 880 | 0 | 454 | off -> off |
| OpenPiton 1x1 | 1 014 | **963** | 354 | off -> **on** |
| (C906, BlackParrot, NVDLA, EH2: 3 000+ triggers plus groups) | | | | on -> on |

Rule: `sparse_on` also when `n_change_terms >= sparse::min_change()` (**600**, `CARC_SPARSE_CHANGE_MIN` overrides at generation time; `CARC_NO_SPARSE_CHANGE=1` turns the rule off). A change
term is a full-value compare of a value that most rounds do not move; an edge term is mostly a clock or a gated clock that moves every round (the C906 loss that kept `CARC_TG` off) or a vectorised
bit. The line `carc-native: trigger census: N triggers (M distinct change terms), G groups, sparse round on/off` (with `CARC_NATIVE_LOG=1`) prints the inputs.

Exactness: the sparse round is the existing one (tested with `CARC_TG_CHECK=1`, which panics when an unmarked source disagrees with its recorded value, `tests/sparse_trig.rs`); the rule only
decides when it is generated and skips no check, so there is no unsafe variant. Reducer `tests/xspec.rs::designs_with_many_change_terms_sample_them_sparsely` over `tests/sv/xchgterms.sv` (40 instances
of `always @(a or b) y <= ...` driven by inputs that move at different rates and by X / Z values; a blocking write would make the block a comb unit with no trigger): native == interpreter with
`CARC_XB_CHECK=1` and `CARC_TG_CHECK=1`, `CARC_SPARSE_CHANGE_MIN=16` brings the small design to the rule; `fn trig_sample_sp(` is in the source with the rule and absent with `CARC_NO_SPARSE_CHANGE=1`
(red when the rule is removed).

## 3. Measurements (OpenPiton 1x1, dhry, then the other two designs)

| step | cycles G min / med (dhry 120) | instructions G (60 / 120) | per iteration instr M / cycles M | branch misses M (120) | cycles / Verilator | instr / Verilator (per it) |
|---|---|---|---|---:|---:|---:|
| Verilator | 3.196 / 3.223 | 5.261 / 8.519 | 54.3 / 20.4 | 2.5 | 1.00 | 1.00 |
| base e0eedf60 | 5.192 / 5.253 | 6.248 / 10.769 | 75.4 / 34.4 | 20.1 | 1.62x | 1.39x |
| **sparse round for change terms (this lane)** | **4.273 / 4.326** | 4.993 / 8.787 | **63.2 / 30.8** | 21.4 | **1.34x** | **1.16x** |

dhry 120 cycles -17.7 % (min), -17.6 % (median), instructions -18.4 %; hello (boot) cycles 0.375 -> 0.263 G (Verilator 0.371 G) and instructions 0.809 -> 0.543 G (Verilator 0.992 G): the sparse
round also cuts the boot, where the design moves few triggers. stdout md5 equal to Verilator's in every row. The full dhry (6 200 iterations, native only, CPU 25): **55.8 s user+sys against 34.5 s for the
reference run (1.62x; v9-opdhry measured 71.4 s, 2.07x)**, stdout equal to the harness's after stripping the timestamp column.

EL2 dhry (`tools/bench/v9/EL2_tb_top.sv` through `FILE_SUBST`, `+iterations=300`) and E902 cmark (`+iterations=2`), min / median of 11 interleaved on CPU 25, stdout md5 equal to Verilator's:

| design | new cycles G min / med | Verilator cycles G min / med | new instr G | Verilator instr G |
|---|---|---|---:|---:|
| EL2 dhry 300 | 3.538 / 3.578 | 3.634 / 3.698 | 8.996 | 9.928 |
| E902 cmark 2 | 10.622 / 11.073 | 10.897 / 11.237 | 28.500 | 30.209 |

Neither is slower than before **by construction**: the generated trees of both designs built with and without the rule (`CARC_NO_SPARSE_CHANGE=1`) are byte-identical (`diff -r` of the two
`.Vsim_rsn` trees, only the build hash in `n_top/Cargo.toml` differs; census lines above: 1 and 5 change terms, sparse round off), so the numbers above are also the base's (v9-otfast measured E902 cmark 2 at 28.50 G instructions on main, the value here).

### 3.1 What is left (new profile, M instructions per iteration)

`dw` 18.2, `shs`+`u_s` ~11 (the shared-body overhead of section 1.3), `dc_x` 8.1 (6.5 at the base; not investigated), `dc` 6.7, `crun` 4.2, kernel 4.2, sparse
sampler functions (`spc_*`, `rmv`, ...) ~4, unknown (libc `memcpy`) 2.1. IPC fell from 2.08 to 1.73 most likely because the removed instructions were well predicted straight-line code at high IPC while the front-end
stalls (60 % of the slots, 25 L1i fills from beyond L2 per 1 000 instructions) are the same absolute amount of time: the remaining 1.34x of Verilator's cycles is the front end of a code footprint
that does not fit the L2, which v9-bphot / v9-c906hot attack from the other side, and 1.16x instructions of which the X slow path (`dc_x` + `shs` + `u_s`) is ~16 M.

## 4. Verification

* `cargo fmt --all`; `cargo clippy` (the workspace set of `docs/lane-rules.md`, `-D warnings`); `CARC_XB_CHECK=1 cargo test --release -p carc-codegen-native`: see the hand-back (run once at the end).
* The new test is the only addition besides the census line; the rule changes the generated text only for a design with at least 600 distinct change terms (OpenPiton 1x1 here).
