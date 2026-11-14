# v9-otfast: OpenTitan's fixed boot cost (5.7x Verilator's instructions) was one 1600-bit keccak box conversion

Lane `v9-otfast` (2026-11-14), base main 15c5654e, CPUs 24-27 (measurements on CPU 25, 27 idle). Scratch `/mnt/ssd/carc-lanes/v9-otfast`.
Builds: OpenTitan harness model 2 (b1 = exploratory after the first change, to see the next profile; b2 = the final code), EL2 and E902 one each of new and of main (the baseline: `CARCILATOR_ROOT` points the main binary at a checkout of 15c5654e, so main's own `carcilator-rt` is in the baseline model).

## 1. Census of the boot window (OpenTitan hello, instructions:u, 24 432 samples = the first 25 s of the old model)

v9-otrun profiled cmark (the long test) and attributed the fixed boot to "the four-state dynamic path on wide values". The boot window itself is much more concentrated:

| share of the samples | what |
|---|---|
| 24.4 % | the generated functions `n_c7::m0::f0_1048641..44` themselves |
| 20.6 % | `BitVec::sel` |
| 18.9 % | libc `malloc`/`free`/`memcpy` (the unresolved `0x17bacf`.. addresses are libc's memcpy) |
| 10.5 % | smallvec / RawVec / Vec (`try_grow`, `index`, `drop`) |
| 8.8 % | `BitVec::from_planes` |
| 5.0 / 4.9 / 2.9 / 1.9 % | `ops::extract`, `ops::fit`, `BitVec::set_slice`, `BitVec::mask` |
| 1.7 % | everything else (static_eval, dirty walks, the kernel) |

98 % of the boot window is four SV functions and the `BitVec` heap machinery they call. They are the helpers of `keccak_2share.sv` (the KMAC/SHA3 permutation the ROM check and the entropy complex run at boot):

* `box_to_bitarray(box_t)` (`f0_1048643`) and `bitarray_to_box(logic [1599:0])` (`f0_1048644`): a `for y<5, x<5, z<64` loop that copies one bit per iteration, `box[x][y][z] = s_in[64*(5*y+x)+z]` / `bitarray[64*(5*y+x)+z] = state[x][y][z]`. 1600 iterations, three nested constant-bounded loops, dynamic (loop-variable) indices into a packed `[4:0][4:0][63:0]` 1600-bit value.
* `theta`, `pi` (`f0_1048641/42`): the same three-level packed indexing, 25 lanes.

Constructs, per iteration of `box_to_bitarray` in the old model: the argument (a 1600-bit `BitVec`) cloned (`l0.clone()`, a heap vector of 2 x 25 limbs), `ops::extract(&v, lsb, 320, 320)` (`BitVec::sel`: a 320-bit `BitVec` allocated and masked), converted to a `Qn<L<5>,320>` (`from_bv`), two `Qn::extract`s down to one bit, then `ops::fit(v24.to_bv().clone(), 1)` (`to_bv` = `from_planes` = a `Vec` per call, then a second allocation for the clone) and `BitVec::set_slice` into the 1600-bit local. About 5 allocations and 3 copies of 200-400 bytes per bit, 2 x 1600 bits per keccak call.

Why it was `BitVec`: the typed four-state path (`Qn<T, W>`, stack planes, no allocation) stops at `QMAX = 1024` bits; the keccak state is 1600.

## 2. The change (default on, off switch `CARC_NO_QBOX=1`, generation time)

1. `QMAX` becomes `qmax()`: 2048 (`QMAX_WIDE`) by default, 1024 with `CARC_NO_QBOX=1`. Four-state locals, arguments and return values of 1025..2048 bits are `Qn<L<K>, W>` stack planes (`fast/quad.rs`, `fast.rs`, `body/dynq.rs`). The wider two-plane variable limit (`MAX_QWIDE`, `CARC_NO_QWIDE`, another switch) is unrelated and untouched.
2. Wide `Qn` select and slice write are word shifts (`qp.rs`): `Qn::sel` of a source above 128 bits reads only the limbs the result needs (`q = lsb/64`, `sh = lsb%64`, `limb(q+i) >> sh | limb(q+i+1) << (64-sh)`) instead of shifting every limb of the source; `Qn::set_slice` / the new in-place `set_slice_in` merge only the limbs the source covers. In range only; out of range falls to the same cold bit loop as before. Exact: every bit is the one `BitVec::sel` / `BitVec::set_slice` give.
3. No copies of wide planes: `Pl::limb`, `Qn::sel` and `Qn::extract` take `&self` (a by-value `[u64; 25]` was a 200-byte `memcpy` per call: the first profile after change 1 was 50 % libc memcpy), the store into a wide local is `l5.set_slice_in(..)` (a by-value `set_slice` copied both planes twice per bit), and the read of a whole wide four-state local that no operation of the body writes or passes (`local_written`, from `op_places`/`place_locals`) is an alias of the local, not a 400-byte copy (`read_q`).

Reducer `crates/carc-codegen-native/tests/xspec.rs::a_1600_bit_box_read_and_written_bit_by_bit` over `tests/sv/xspec_wide_box.sv` (both keccak helpers over `[4:0][4:0][63:0]`, X and Z in the state, a part-select that leaves the vector, a function that reads, writes and reads its argument): native == interpreter with `CARC_XB_CHECK=1` with the rule on and off; the source holds `Qn<L<25>, 1600>` on and `BitVec::all_x(1600)` (no `Qn<L<25>, 1600>`) off. `crates/carcilator-rt/tests/qp_diff.rs::wide_selects_and_slice_writes_equal_the_bitvec_ones` compares `Qn::extract`/`set_slice` at 1600 bits against `BitVec::sel`/`set_slice` for every offset in and around the vector (1, 64, 33, 100, 320 and 1600-bit parts). No check is skipped by the rule, so there is no unsafe variant; I tried one for the alias (`CARC_QWIDE_UNSAFE`) and the reducer could not tell it from the safe path (an SSA copy is consumed immediately by the only write that follows a read in SV's evaluation order), so it was removed rather than shipped as a test that does not fail.

Trap found on the way: `CARC_NO_QWIDE` already names the wide two-plane variable limit. Setting it on the first version of this switch changed EL2's schedule to 3495 forced-dynamic units. The off switch is therefore `CARC_NO_QBOX`.

## 3. Reducer bench (3000 evaluations of `to_box`/`to_bits` x 5, `rb/bench.sv`, instructions:u)

| variant | Ginsn:u | Gcycles:u |
|---|---|---|
| `CARC_NO_QBOX=1` (heap `BitVec`) | 59.79 | 15.78 |
| `Qn<L<25>,1600>` + word-shift select/slice, by-value | 3.50 | 1.33 |
| + alias of the unwritten local | 3.13 | 1.23 |
| + `Pl::limb` by reference (no 200-byte memcpy per limb read) | 1.79 | 0.55 |
| + `Qn::sel` closure by reference | **0.78** | **0.20** |

77x fewer instructions on the construct; about 32 instructions per bit copy.

## 4. OpenTitan (stdout identical to Verilator's for every run, `post-hook` text unchanged)

Min of 5 interleaved runs per binary on CPU 25 (`perf stat`, user+sys seconds, instructions:u, cycles:u), the three binaries alternating (new, v9-otrun's model, Verilator `Vsim`).

| test | stdout | new s | v9-otrun s | Verilator s | new / Verilator | new Ginsn | v9-otrun Ginsn | Verilator Ginsn | new / Verilator | new Gcyc | v9-otrun Gcyc | Verilator Gcyc |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| hello | identical | 2.9 | 34.3 | 11.2 | 0.26 | 25.1 | 445.5 | 78.2 | 0.32 | 10.4 | 125.9 | 41.3 |
| aes | identical | 28.2 | 60.2 | 73.9 | 0.38 | 163.0 | 587.9 | 514.8 | 0.32 | 103.1 | 221.0 | 271.4 |

hello went from 3.06x Verilator's time to 0.26x, aes from 0.81x to 0.38x. The boot was not "34 s of ROM check and flash init" but 31 s of the keccak box copies; the program phase of hello (the other ~2.9 s) is now cheaper than Verilator's whole run. sha, rsa and cmark were not rerun (the same boot, the brief asked for hello and aes).

Change table (hello, the boot-dominated test):

| step | hello time s | Ginsn:u | Gcyc:u | vs Verilator time |
|---|---|---|---|---|
| v9-otrun (main) | 34.3 | 445.5 | 125.9 | 3.06x |
| + `Qn` up to 2048 bits, word-shift select/slice (b1) | 14.8 | 107.0 | 54.1 | 1.31x |
| + by-reference reads, in-place slice write, alias (b2, final) | 2.9 | 25.1 | 10.4 | 0.26x |
| Verilator | 11.2 | 78.2 | 41.3 | 1.00x |

b1 (14.8 s, `Qn` but by-value copies) also measured aes: 40.2 s / 245.9 Ginsn (v9-otrun 60.7 s / 587.9 G, Verilator 74.5 s / 514.8 G), with my own cargo builds running on the same CPUs for part of it: time is noisy, the instruction count is not.

## 5. EL2 dhry and E902 cmark: unchanged

`CARC_GEN_ONLY` generator output of EL2 (`tools/bench/v9/EL2_tb_top.sv`, `FILE_SUBST` equivalent in `gen.py`) and E902 with the new binary and with main 15c5654e is identical in every `.rs` and `Cargo.toml` except the hash in the generated binary name. The only runtime difference is `carcilator-rt` (`Qn` of more than 128 bits: EL2 has 160 `Qn<L<3..4>>` values). Measured, 5 interleaved runs:

| design / test | new Ginsn:u | main Ginsn:u | Verilator Ginsn:u | new Gcyc:u | main Gcyc:u | Verilator Gcyc:u | new s | main s | Verilator s |
|---|---|---|---|---|---|---|---|---|---|
| EL2 dhry | 26.570 | 26.621 | 29.796 | 10.424 | 10.419 | 10.892 | 2.85 | 2.85 | 2.96 |
| E902 cmark | 28.500 | 28.474 | 30.209 | 10.580 | 10.512 | 10.765 | 2.88 | 2.86 | 2.93 |

Instructions within 0.2 %, cycles within 0.7 % (the run is 3 s: below the lottery of the layout, v9-dlayout section 2); neither is slower beyond noise.

Stdout identical to Verilator's (EL2 dhry 1000 iterations, E902 cmark 2 iterations).

## 6. Verification and what is not done

* `cargo fmt`, `cargo clippy -p carc-codegen-native -p carcilator-rt --all-targets --release -- -D warnings` clean. `CARC_XB_CHECK=1` xspec: 194 passed, 1 failed in the full run, then green after the fix: `xarr_rules_are_red_with_their_off_switches` asserts that the 1600-bit locals of `xarr_widelocal` need `CARC_NO_WQ_ARG` etc.; they are typed by default now, so the census sets `CARC_NO_QBOX=1` (the limit back at 1024) around those off-switch runs and keeps testing the `BitVec`-local rules. `carcilator-rt` tests all pass (incl. the new `qp_diff` test); `carc-codegen-native` lib + wide/widereg/vx2_wide/typed/hbwide/bitvec_diff/bigmem/dynarr_elem/natarr pass. No regress run (lane rules).
* Not done: sha, rsa, cmark of OpenTitan were not rerun. The `BitVec` four-state dynamic path (the 30 % v9-otrun saw in cmark) is still there for values above 2048 bits and for the dynamic `ops::*` helpers; this lane only removed the 1600-bit keccak case, which is the whole of the hello boot window. The profile of the new hello (`perf/h2`, b1 model) is 28 % libc memcpy plus the unit itself: by-reference reads (section 2, item 3) took that out in b2; no profile of b2 was taken (hello is 2.9 s).
