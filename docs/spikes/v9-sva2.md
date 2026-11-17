# v9-sva2: cheap static concurrent-assertion units (HummingbirdV2-E203 `sirv_gnrl_xchecker`)

Lane `v9-sva2` (2026-11-17), base 2f5e35c6. Numbers: `instructions:u` / `cycles:u` of the built `nat/Vsim`, CPU 7 (23 idle), min of >= 3-5 runs,
base and new interleaved. Reducer: `crates/carc-codegen-native/tests/sva2.rs`.

## 1. Where the 472 xchecker units spent their time (E203 nodelay dhry, base)

`assert property (@(posedge clk) ((^(i_dat)) !== 1'bx)) else $fatal` x 472, static clocked units (v9-svast*), 100.57 G instr / 35.57 G cycles
(`--no-assert`, measurement only: 81.2 G / 27.7 G). Reading the generated crate (`.Vsim_rsn`) of one unit:

1. **No fast body.** `^x !== 1'bx` holds an `X` constant (`Qn::raw(0, 1)`), and a unit with an X constant has no fast body (`has no fast body:
   constant with X or Z bits (used by Bin)`, 945 units in E203): every xchecker ran its four-state body (`Qn::raw(qv, qx).red_xor().case_ne(..)`)
   at every edge, with the whole unit wrapper (snapshot of the hand-off variables, compare, `om` marks) around it.
2. **A system-call unit lost its fast body anyway.** `stat.rs` emits a unit with two-state NBA targets stored in place (`direct`: the `wake`
   counter) a second time and drops the dual (`dual_info.remove`); a unit with a system call (`c: &mut Context`: the assertion-control queries)
   was never rebuilt as a dual; and `fuse::unit_body_text` (the text the X-free arm inlines) refused a function with a `c` parameter, so the
   unit never got an X-free arm (`xarm_fast`).
3. **Housekeeping at every tick.** Kill counter query, compare against the unit's acknowledgement, store of the acknowledgement, `On` query.
4. **Dispatch.** The units are "always" clocked units; ~2.4 of them share one `cm` bit (`CARC_CLCLK=4`), so 472 units were ~195 arms, each a
   `crun` loop iteration (~15 instr), a jump-table jump, an outlined `cra<w>_<b>` call (prologue/epilogue) and its own guard.

The attempt counter `v<n> = v<n> + 1` is `wake <= wake + 1` of the hand-off (`sva_handoff`): it executes only in the failing branch (`reject`), where
the Reactive reporting process reads it. It costs nothing per clock; the NBA commit `s.v = nbs` at the end of the unit is the unconditional store of
the unchanged value (LLVM drops it in the X-free arm).

## 2. The changes (all default on, all exact)

| change | where | switch (default on) |
|---|---|---|
| `(^x) !== 1'bx` -> `!$isunknown(x)` (and `===`, `~^`): a reduction XOR/XNOR is `x` exactly when an operand bit is `x`/`z` (LRM 11.4.9) and never `z`; no X constant, so the unit keeps a fast body (fast: `0`, four-state: `has_unknown`) | `carc-elab/src/expr.rs` `xor_x_compare` | `CARC_NO_ISUNKNOWN_FOLD=1` |
| a clocked unit that is a static assertion (system calls + two-state direct targets) keeps the fast body when re-emitted, and its text is inlinable by the X-free arm (`unit_body_text` accepts the `c: &mut Context` head; the arm declares `c`) | `stat.rs` second emission (`keep_dual`, `is_sva_body`), `fuse.rs` | `CARC_NO_SVA_DUAL=1` |
| **`Pristine` assertion-control query**: while no control has run (no `$asserton/off/kill/control`, `+verilator+noassert`, model `set_all`) every assertion is on and every kill counter is 0, so the unit takes `on = 1`, `killed = 0` and skips the kill comparison and the store of the acknowledgement. The first control makes every later tick take the full path, which finds the counter and the acknowledgement as they were (ack stays 0 = counter while pristine). Not applied to VPI-controlled assertions (their counter moves without a control) | `carc-ir` `AssertQuery::Pristine`, `carcilator-rt/src/assertctl.rs` (`touched`), `carc-elab/src/assertion.rs`, interpreter `sys.rs` | `CARC_NO_ASSERT_PRISTINE=1` |
| static assertion units share one `cm` bit per 64 (was 4): they are "always" units whose X-free arm is empty, so a cluster is one dispatch and one arm-level guard (`cx[k]` of the union of the operands' X-present bits) | `stat.rs` cluster assignment (`sva_unit`) | `CARC_SVA_CL=1` (= off), default 64 |

Why the three together: with the fast body, the arm-level guard sends an X-free run to the inlined fast bodies; with `Pristine` those bodies are
empty (LLVM folds the dead `bad = on & !known`), so a 64-unit arm is one `cx[k]` test, one `Pristine` test and nothing else.

## 3. Measurements

Probe `v9b_sva_xcheck.sv` (400 xcheckers, 200 k clocks): 1.531 G instr / 712 M cycles -> 0.651 G / 155 M (the rest is the probe's own `cnt` and
400 comb wires).

E203 nodelay dhry (the integrator's fixture, `nat/Vsim +iterations=5000`, the run is 34000 iterations whatever the plusarg):

| build | instr | cycles | branch misses |
|---|---|---|---|
| base 2f5e35c6 | 100.57 G | 35.57 G | 22.0 M |
| + isunknown + dual body (s3) | 94.23 G | 34.1 G | 65 M |
| + Pristine (s4) | 95.02 G | 33.8 G | 19 M |
| + 64-unit clusters (s5, final) | 86.19 G | 29.69 G | 22.4 M |
| `--no-assert` (floor) | 81.22 G | 27.72 G | 26.9 M |

The lane recovers 5.9 G of the 7.9 G cycles (75 %), 14.4 G of 19.3 G instructions (75 %). What is left of the 5 G instructions / 2 G cycles is the
kernel (`Kernel::run`/`pop_active`: the one hot thread, `e203_exu_alu_muldiv`'s `@(negedge clk) disable iff`, refused by the time-0 rule, v9-sva1: not
solved here) and noise.

Final binary (`9329b41c`), E203 dhry interleaved x5: base 100.567 G instr / 35.360 G cycles (min; median 35.397), new 86.194 G / 29.574 G
(median 29.679): **-14.3 % instructions, -16.4 % cycles**; branch misses 22.1 M both. stdout identical to Verilator.

## 4. Confirmation set (base vs new, interleaved x5, CPU 7)

Interleaved x5, min (median), cycles in G; stdout base == new in every row, and identical to Verilator (the harness post-hook) except BlackParrot,
which differs from Verilator in base and new alike (its known LRM X behaviour).

| design / test | instr base -> new | cycles base -> new | note |
|---|---|---|---|
| E203 nodelay dhry | 100.567 -> 86.194 G (-14.3 %) | 35.360 -> 29.574 (-16.4 %); median 35.397 -> 29.679 | the target |
| E203 nodelay cmark | 197.437 -> 165.186 G (-16.3 %) | 70.083 -> 56.808 (-18.9 %) | |
| OpenPiton 1x1 dhry | 82.851 -> 82.851 G | 36.706 -> 36.396 (-0.8 %) | one assertion unit gets an X-free arm |
| XuanTie E902 cmark | 251.482 -> 251.608 G (+0.05 %) | 91.028 -> 90.598 (-0.5 %) | one unit differs |
| VeeR-EH1 dhry | generated sources identical to base | (first binary, `71caba06`..`e1230f9e`: 61.620 -> 60.899) | no assertion units |
| VeeR-EL2 dhry | generated sources identical to base | see below | no assertion units |
| BlackParrot 1x1 cmark | generated sources identical to base | see below | no assertion units |

An earlier binary (`e1230f9e`) also re-emitted every clocked system-call unit with its fast body (not only assertion units): EL2 +1.9 % cycles and
BlackParrot +1.9 % at the same instruction count (the testbench units `u0_26`/`u0_39` of EL2 became dual). That rule is now limited to
static assertion units (`is_sva_body`), after which the generated source of EH1, EL2 and BlackParrot is byte-identical to base (only the
`Cargo.toml` binary-name hash differs), so their numbers are the base's; the cycle differences measured with the earlier binary were that rule.

## 5. Reducer

`tests/sva2.rs`: eight xchecker instances whose operand goes unknown at different cycles (a bit `x`, a bit `z`, a 96-bit bus, the XNOR and `===`
forms, a two-state operand that never fails, a `disable iff` checker whose reset falls on the failing edge) and `$assertoff` / `$asserton` /
`$assertkill` mid-run (an X inside the off window is not reported, an X at the tick after a kill is dropped, an off/on pair inside one step kills
nothing, a kill and an on in one step drops only the next tick). Five variants (default, each switch off, all off) x two engines: the native code
equals the interpreter and every variant equals the default (sorted per time step, 4.4.2.5). `CARC_XB_CHECK=1`: the closest xspec tests pass.

## 6. Not done

* The muldiv hot thread (v9-sva1 section 5): needs the time-0 Preponed snapshot; ~0.5 G of the remaining gap on E203.
* Non-static assertions (`disable iff` with state, multi-clock, `cover`) keep the Reactive process and the full control queries.
* A batch loop over a table of operand offsets (brief item 1, last bullet) is not needed once a 64-unit arm is one guard: the arm costs ~3 instructions
  per edge for 64 units.
