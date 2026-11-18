# v9-xloop: a whole-store X check dominates the checks in the loops after it (EH1 dhry -2.1 % instructions, -1.0 % cycles; `u0_8751_f` -36 %)

Lane v9-xloop (2026-11-17), branch `lane/v9-xloop` from 8040dec1. CPUs 8-9,24-25: builds on 8,24, every measurement on CPU 9 (25 idle), `perf stat`
`instructions:u` / `cycles:u`, interleaved base/new, min of 5 (EH1 dhry, EL2, E902, EH1 cmark) or 6 (BlackParrot). Every build is the harness build
(`tools/bench/rtlmeter_carc.py`, NATIVE_ONLY=1 RTLMETER_COMPAT=0, ONLY_TESTS=<test>); `self-profile:` line of every build is "instrumented build ..., training 0.1-0.2s
(4 profile file(s)), merge+profile build" = trained on `hello`. The harness status of every build (full-length test) is `pass ... stdout identical from Verilator`
for base and new on EH1 dhry, EL2 dhry, E902 cmark and BlackParrot 1x1 cmark; the md5 of every measured run's stdout is equal base/new (EH1 cmark, not a harness row,
too). Scratch `/mnt/ssd/carc-lanes/v9-xloop`.

## 0. Result

One change, default on (`CARC_NO_XLABEL=1` at generation time restores the old dedup; `CARC_NO_XDEDUP=1` still turns the whole pass off):

| workload (iterations) | base instr G | new instr G | change | base cycles G (min) | new cycles G (min) | change |
|---|---:|---:|---:|---:|---:|---:|
| EH1 dhry (300) | 7.7860 | **7.6243** | **-2.1 %** | 2.676 | **2.649** | **-1.0 %** |
| EH1 cmark (2) | 52.151 | **51.048** | **-2.1 %** | 17.279 | **16.869** | **-2.4 %** |
| EL2 dhry (300) | 7.8273 | 7.7928 | -0.44 % | 2.603 | 2.589 | -0.5 % |
| E902 cmark (2) | 22.683 | 22.677 | -0.03 % | 7.432 | 7.398 | -0.5 % (noise, +-1 %) |
| BlackParrot 1x1 cmark (1) | 45.399 | 45.220 | -0.40 % | 18.462 | 18.063 | -2.2 % |

Nothing is slower beyond noise (E902's cycle spread between two runs of one binary is +-1 %; its instruction count is unchanged). The cycle numbers of one new
build against one base build carry the up to 3 % build-to-build noise of self-profiled builds, so the instruction column is the reliable one.

## 1. What the unit does and what it executed (EH1 `u0_8751_f`, 4.94 % of all instructions in base)

SV (`dec_gpr_ctl.sv`, the VeeR register file, one `always_comb`): `rd0..rd3 = 0; w0v..w2v = 0; gpr_in = '0;` then `for j in 1..31 { rdK |= {32{rdenK & raddrK == j}} & gpr_out[j]; }`
(four read ports over a packed 992-bit table) and `for j in 1..31 { wNv[j] = wenN & waddr == j; gpr_in[j] = ... }`. Our fast body is two `loop`s (`'L1`, `'L7`); Verilator
unrolls both into 31 straight-line terms per port with each register a separate variable.

Per iteration of loop 1 in base (objdump): 4 x { load `raddr`, xor with the counter, or with the bank bit, a `jne` selecting the table word (and/shr/load), `testb` of the enable,
`cmov`, `or %ecx, [state]` } plus 4 x { `testb $mask, xb[959]; jne <cold xflip call>` } = about 66 instructions; loop 2 about 105. The four-state bookkeeping:

* `s.g2.qv11980 = v; /*XS11980z*/ if xbc(s, 7675) { s.g9.qx11980 = 0 }` after **every** store of every iteration (loop 1: 4 per iteration; the bit is clear by construction: the
  preamble of the unit stores the known zero to `rd0` and clears its bit first, and a fast body stores known bits only);
* in loop 2 the partial stores (`wNv[j] = ...`, a bit insert) each end in `if xl((s.xb[960] & 0x2) != 0) { qx &= !m; xbp(...) }`, and the wide `gpr_in` store `if xl(xb[..])`;
* the checks are calls to the cold `xflip(s, ..)` on one side, so LLVM can neither hoist the loads of the bitmap nor keep `rd0..rd3`/`w*v` in registers across iterations: every
  `or %ecx, [s+0x1034]` is a memory read-modify-write and each iteration re-loads the byte.

None of it is needed: `dedup_xmarks` (fast.rs) already cuts a whole-store check that an earlier whole-store check of the same variable dominates, but it popped every `{ .. }` frame at its
close. The preamble of the unit sits in `'l1: { ...; break 'l1; }` (and the wide store in a bare `{ s.g5.qv11985 = v10; /*XS11985z*/ ... }`), so nothing it established reached the loops.

## 2. The change (`crates/carc-codegen-native/src/fast.rs::dedup_xmarks`)

The same text-level dominance pass, now structure-aware for the two block forms the emitter uses for straight-line flow:

* a **bare `{ .. }` statement block** that is not dead at its end passes its set to the parent frame;
* a **labelled block** `'l: { .. }` passes the intersection of the sets at its `break 'l` statements and (when the end is reachable) its fall-through end; a `break/continue/return` that begins a
  statement of the block's own level marks its end unreachable. `loop`s, `if`/`else` and `match` bodies still pass nothing on (a `match` arm without braces counts for nothing, as before).
* a check of a variable already in the dominating set is cut **whether it is a whole or a partial store** (the unknown plane is zero and the bit clear, so `xl(bit)` / `xbc` find nothing and
  `qx &= !m` / the sync are no-ops; a fast body never sets the bit).

Soundness: the sets only grow along a path (there are no kills in a fast body), every merge intersects, a block whose exit set cannot be proved uses its entry set; the text still bails on `"`.

Effect on EH1: 15 109 -> 14 666 store checks in the generated source (443 cut), almost all of them in this one unit. After the cut LLVM vectorises loop 1 and keeps the accumulators in registers;
`u0_8751_f` falls from 4.94 % (385 M instr) to 3.26 % (248 M) of the run. Loop 2 (about 45 instructions per iteration now) still read-modify-writes `w0v..w2v` in the state (the
dynamically indexed store into `s.g5.qv11985` may alias them as far as LLVM knows): that is what is left.

## 3. Other designs (the same pattern, static census of the generated sources)

X-present store marks inside loop bodies (`/*XS` between `'L<n>: loop {` and its end; the script counts whole loops of one source file): EH1 47 -> 0, EL2 37 -> 6, E902 1 -> 1,
BlackParrot 1x1 192 -> 36. Store marks in the whole generated source (base -> new): EH1 15 109 -> 14 666, EL2 20 106 -> 19 625, E902 11 415 -> 11 106, BlackParrot 26 241 -> 24 184 (-7.8 %). EH1's register-file
decode is the one big instance; BlackParrot has the most cut checks (2 057) and gains -0.40 % instructions, EL2 -0.44 %, E902 almost nothing (its checks are not in loops or hot).

## 4. Test and gates

* `fast.rs::xcluster_tests::checks_before_a_labelled_block_and_a_loop_dominate_the_checks_in_them`: preamble block then loop (whole and partial cut), conditional `break` before the check (kept: negative control),
  a way out after the check (cut), a check on only one of two ways out (kept), a check inside a loop does not count after it, an arm without braces passes nothing, a bare block passes its checks on,
  a branch body does not.
* `tests/xspec.rs::loop_stores_after_a_dominating_whole_store_equal_the_interpreter` (`tests/sv/xspec_loop_regfile.sv`: a 31-entry register-file decode written like VeeR's, X entering through the write data on two cycles, a
  read address once and a read enable once): native equals the interpreter with `CARC_XB_CHECK=1` with the change and with `CARC_NO_XLABEL=1`; the default source holds fewer `xbc(`/`xl((s.xb[` checks
  than the switch-off one, and the switch-off one holds some (so the equality is not a program that never tests).
* `cargo fmt --all --check` clean; `cargo clippy --release -p carc-codegen-native --all-targets -- -D warnings` clean; `CARC_XB_CHECK=1 cargo test --release -p carc-codegen-native --test xspec`: see the hand-back
  (result recorded at the end of this file).

## 5. Not done

* Loop-carried scalar replacement for `w0v..w2v` (loop 2): needs the emitter to keep a local copy of a state variable that is only stored in a loop and flush it at the exit; the checks were the blocker for
  the read ports, the aliasing store is the blocker for the write decode. Not tried.
* Fully unrolling constant-trip loops of 31 iterations (what Verilator effectively does) would turn the variable shifts into immediates; code size cost not measured.

## 6. Note for v9-xbk (Vortex mini unrolled 64-way slow bodies, prologue zero-initialisation)

Not covered by this change. `dedup_xmarks` only touches the store checks of **fast** bodies (`_f`); the `_s` slow bodies are emitted by another path and keep every check. The
prologue zero-init is a separate thing: every unit function opens with one `let mut vN: T = 0;` per SSA local (EH1 `u0_8751_s` has 121 such lines, `u0_8751_f` about as many; wide ones are
`[0u64; 16]`). Pattern check on the EH1 sources I have: the lines exist in both bodies, and for scalars LLVM drops the dead initialisers, so the cost is only real for wide `[u64; N]` locals
that are fully written before use or for locals live across a call. A fix would be to declare locals uninitialised (`let vN: T;` with definite assignment, or `MaybeUninit` for the wide ones) at their
first assignment in the emitter (body.rs); no synthetic test was built here.

Base measured on: 8040dec1 (before main's v9-o0hot 63ac1339, -O3 hot crates / cmov-converter off); base and new are both built from that tree, so the comparison holds but the absolute numbers differ from current main.
