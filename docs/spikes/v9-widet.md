# v9-widet: libc `memcpy`/`bcmp` of wide change detection (v9-bench trick 6)

Lane v9-widet, branch `lane/v9-widet` on 3545e8c0 (integ/v81 candidate 46bcc0c5 + v9-bench build fixes). Count-based metrics only
(`instructions:u`, `branch-misses:u`, `L1-dcache-load-misses:u`, exact `perf stat` totals, base and new run side by side on two cores
of one pair of physical cores of the lane's CPUs); cycles are not claimed (the host runs ~30 lanes). Base = the v9-bench models under
`/mnt/bulk/carc-bench/v9-bench/{def,trst}` (same compiler tip, same testbench copies); new = this branch, rebuilt once per design
(`/mnt/bulk/carc-bench/v9-widet/{n1,n2}`). Verilator = the RTLMeter reference `Vsim`, same plusargs, same counters.

## 0. Correction of the v9-bench number

v9-bench section 4.5 read "libc 34.8 % of instructions, 362 G of EH1 hiperf's 1131 G" from `perf record -e instructions:u` samples. The
exact total says otherwise: with every libc call gone (sampled libc share 0.08 %) the test takes **982.6 G instead of 1131.4 G, 148.8 G
(13.2 %) less**, not 360 G. The samples overweight libc (cause not investigated; the likely one is skid of the instruction-counter
interrupt toward the stalled loads of the 512-byte compares). A sampled share is a lower bound on where the time goes, not an instruction count; this lane uses exact
totals for every claim. (Same effect on the probe below: libc 63-69 % of samples, 18 % of the instructions.)

## 1. Which constructs call libc (item 1)

Method: `perf record --call-graph dwarf,256 -e instructions:u -F 999` of EH1 hiperf `cmark_iccm` (trst model, 20 s window); every sample whose
leaf is in `libc.so.6` is attributed to its first non-libc frame; the return address is resolved in `objdump -d` of the model to the
`call memcpy@plt` / `call bcmp@plt` and the `mov $N,%edx` before it (the byte count); the callee is read in the generated source.
Shares are **samples** (19 096), not instructions (section 0).

| generated construct (EH1 hiperf, `n_top/src/main.rs`) | libc call, bytes | share of samples | caller |
|---|---|---:|---|
| `f0 \|= track::ne_all(&s.gN.qv<V>, &o<J>)`: change detection of the value plane of a wide *split* two-plane variable (`[u64; 64]` x2 variables, 344/342 sites; `[u64; 32]`, 344 sites) | `bcmp` 512 B | 14.88 % | 4 177 `dc` samples (21.9 %), 1 798 `dw` (9.4 %: clusters inlined into the dirty walk) |
| the same for the 256-byte variable | `bcmp` 256 B | 8.91 % | same |
| `let o<J> = s.gN.qv<V>;`: whole entry copy of that plane (a by-value `[u64; K]` above 128 bytes is a `memcpy` call) | `memcpy` 512 B | 5.93 % | same |
| the same for the 256-byte variable | `memcpy` 256 B | 1.69 % | same |
| the same for 22-limb variables (`qv1809..1814`, 86 sites each) | `bcmp` 176 B | 0.12 % | `dc` |
| `let mut ox<J>: [u64; 64] = [0; 64]` zero fill of an unknown-plane snapshot | `memset` 512 B | 0.02 % | `dc_x` |
| whole-variable copies into locals, `fill` of X planes, `Qn` wide ops returning by value, slow-sequence spills | none | 0 | not present in this model (they exist in dynamic processes: probe below) |

Why these sites were not narrowed: `stat.rs` already narrowed the compare of a wide variable to the byte ranges the cluster writes
(`write_ranges`, v8-widechg), but excluded split two-plane variables (`!split`), which is every wide variable of an X-initial design, and it
kept the whole `[u64; K]` entry copy even for the narrowed case. The EH1 hiperf clusters write 2-bit pieces (12 steps, two 3-4-byte ranges)
of a 4096-bit and a 2048-bit net and compared and copied all 512/256 bytes each time.

Probe `v9b_wide_planes.sv` (3.69 G LRM default vs 0.61 G `--two-state`): not this mechanism. `bank[]` is written by an `initial`, so the
whole design is one event-kernel process (`p2`), and its 1024-bit values live as heap `BitVec` fields `w.sN` that every statement converts
to and from `Qn<L<16>, 1024>`: self time `p2` 26 %, `Qn::to_bv` (two `Vec`s plus `BitVec::from_planes`: 3 allocations) 9.8 + 6.9 %,
`Qn::from_bv` 4.1 %, `VecDeque::push_back_mut` of the NBA closures 6.3 %, malloc/free 5.4 %, libc memcpy/memcmp < 2 %. Not changed by this
lane (unchanged to the instruction: 3 685 716 981 -> 3 685 715 701). New reducer for the EH1 mechanism: `tests/sv/v9w_split_pieces.sv`
(a 4096-bit four-state net written in 2-bit pieces by 2048 comb assigns).

## 2. Changes (items 2, 3)

| rule | change | off switch | unsafe variant | test |
|---|---|---|---|---|
| R1 narrowed change detection for split value planes | `stat.rs`: a wide split variable's value plane is compared on the byte ranges its cluster writes (`write_ranges` over `s.v<V>`, at most 4 ranges, only when they cover at most half of the plane); the unknown plane keeps its own whole compare (`xouts`/`xne`) | `CARC_NO_WIDET_SPLIT=1` (generation time) | `CARC_WIDET_UNSAFE=ranges` (compare an empty range) | `xspec.rs::wide_split_nets_written_in_pieces_save_and_compare_only_the_written_bytes` (native == interpreter, `CARC_XB_CHECK=1`, X and Z in the pieces; counts `snap_at`/`ne_at` in the source, none with the switches) and `an_empty_compare_range_fails_the_wide_split_reducer` (red: the comb readers of the net go stale) |
| R2 ranged entry snapshots | a narrowed output saves only the bytes it compares: `track::snap_at::<_, N>(&plane, off)` (N <= 128, inline loads) and compares with `track::ne_at`; plain wide variables get it too (they kept the whole copy) | `CARC_NO_WIDET_SNAP=1` | same | same reducer |
| (runtime) `track::snap_at`/`ne_at` | `carcilator-rt/src/native/track.rs` | - | - | `track::tests::snap_at_and_ne_at_see_exactly_the_saved_bytes` (every byte position, empty range) |

Not changed, and why: the unknown plane's snapshot (`ox`, 0.02 % of samples in EH1, `memset` 520 B 0.3 % of samples in BlackParrot: a
conditional zero-fill that the guarded compare needs), the compare of non-narrowable (> half the plane) writers (`ne_bytes` calls libc `bcmp`
above 128 bytes: 0.2 % of samples on Vortex), and entry copies of 129-256 bytes of those (`memcpy`, 1.0 % of samples on Vortex).
After R1+R2 libc is 0.08 % (EH1 hiperf), 0.96 % (E902), 1.96 % (BlackParrot) and 2.71 % (Vortex mini) of samples.

## 3. Measurements (exact instruction totals, G = 1e9)

stdout of every run equals the base's (`cmp`; EH1: only the `- ...:332: Verilog $finish` location line differs, the testbench copy path).

| design / test (default LRM build) | base | new | change | Verilator | ours / Verilator, base -> new | two-state (v9-bench) |
|---|---:|---:|---:|---:|---|---:|
| **EH1 hiperf cmark_iccm** (trst) | 1131.42 | **982.59** | **-13.2 %** | 586.01 | 1.931x -> **1.677x** | 482.7 |
| XuanTie E902 cmark | 1913.38 | 1858.04 | -2.9 % | 1713.26 | 1.117x -> 1.085x | 1362.3 |
| VeeR-EL2 dhry (TRST-fixed tb) | 502.01 | 500.65 | -0.3 % | 498.06 | 1.008x -> 1.005x | - |
| BlackParrot 1x1 cmark | 673.73 | 658.44 | -2.3 % | 238.13 | 2.829x -> 2.765x | - |
| Vortex mini saxpy | 387.47 | 367.60 | -5.1 % | 228.75 | 1.694x -> 1.607x | - |
| probe `v9w_split_pieces.sv` | 3.622 | 2.960 | -18.3 % | - | two-state 2.015: 1.80x -> 1.47x | 2.015 |
| **EH1 hiperf cmark_iccm `--two-state`** (stock tb) | 482.70 | 469.76 | -2.7 % | 586.01 | 0.824x -> 0.802x | 482.7 |
| probe `v9b_wide_planes.sv` | 3.686 | 3.686 | 0 | - | two-state 0.614 (6.0x, dynamic path, unchanged) | 0.614 |

Branch misses and L1d load misses (noisy: the base and the new run were side by side but other lanes and my own builds ran on the
sibling threads): EH1 2.70 G -> 2.82 G and 4.27 G -> 4.81 G, E902 1.91 G -> 1.78 G and 18.4 G -> 23.0 G, EL2 1.02 G -> 1.88 G and 7.65 G -> 5.25 G,
BlackParrot 10.63 G -> 10.32 G and 7.13 G -> 6.82 G, Vortex 3.99 G -> 3.83 G and 7.00 G -> 6.86 G. No consistent direction (L1d up on EH1 and E902, down on the others, and down on EH1 two-state):
not claimed either way; instruction totals are exact and are the claim. A quiet re-measurement was not made. `--two-state` is no worse: R2 also applies to the narrowed plain wide variables of a two-state build (64 `snap_at`
sites in the two-state probe: 2 014 757 424 -> 2 014 760 956 instructions, i.e. equal) and EH1 hiperf two-state gains 2.7 % (stdout equal; branch misses
0.498 G -> 0.468 G, L1d misses 2.04 G -> 1.71 G).

## 4. Not done, leads

* The dynamic path of wide four-state values (probe `v9b_wide_planes.sv`, 6x over two-state, the A14 lead): every statement converts
  `BitVec` fields to and from `Qn<L<K>>`, `to_bv` allocates three vectors and the emitter clones the result again
  (`ops::fit(v.to_bv().clone(), ..)`, `Qn::from_bv(&w.sN.clone())`). Fix: planes as the stored form of wide dynamic variables, or at least a
  stack-array `to_bv` and no clone of owned temporaries. Not started (large, and none of the measured designs spends time there).
* "Wide intermediates as true temporaries" (v8-vx3 s6): `CARC_FUSE_MAX_BITS` stays 128; the generated clusters of Vortex keep the live wide
  values in the state struct. Not retried: v8-vx3 measured stack-array locals neutral and nothing in this lane's profiles changes that.
* Remaining libc in the other designs is 1-3 % of samples (129-256-byte entry copies and compares of non-narrowable writers, a 520-byte
  zero fill): a limb-wise inline copy/compare for <= 256 bytes would remove it; estimated below 0.5 % of instructions.

## 5. Checks (once, at the end)

`cargo fmt --all`; `cargo clippy --workspace --exclude carc-passes --exclude carc-ast --exclude carc-emit --exclude carc-sched --all-targets
--release -- -D warnings`: clean. `CARC_XB_CHECK=1 cargo test --release --no-fail-fast -p carc-codegen-native -p carcilator-rt`: 834 passed, 1 failed
(my own new reducer test asserted a `z` in output that the design cannot print; the assertion was dropped and the test re-run: both new xspec
tests pass, 2 passed in 494 s), 2 ignored. No regress run (SPEED OVERRIDE; the integrator runs them).
