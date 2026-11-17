# v9-sva1: single-cycle concurrent assertions as static clocked units (HummingbirdV2-E203)

Lane `v9-sva1` (2026-11-16), base 3553beaf. E203 `nodelay` cmark `+iterations=2`, CPU 7, `instructions:u` exact, `cycles:u` of 3 runs.
Outcome: **no code lands.** The brief's step 1 was already done by v9-svast / svast2 / svast3 / v9-e203; the one assertion still on the
event kernel could only be made static by three experiments, all negative (below). Branch `lane/v9-sva1-t0v2` keeps the best of them.

## 1. The premise is stale

* `CARC_SVA_DEBUG=1`: 6 assertion definitions in E203 (`sirv_gnrl_xchecker` x472, five `disable iff` checkers): `sirv_gnrl_xchecker item 0: 0 of 472
  instances refused`; of the five, **one** instance is refused (`e203_exu_alu_muldiv` item 183, `CHECK_GOLD_AND_ACTUAL_SAME`,
  `@(negedge clk) disable iff ((~rst_n) | flush_pulse) (muldiv_o_valid ? golden_res == muldiv_o_wbck_wdat : 1)`), reason
  "data muldiv_o_valid may differ at time 0 from its initial value, and the clock (rise false fall true) may have an edge there".
* The "481 dynamic units" of the integrator's census are **dormant**: `CARC_RT_PROF=1 CARC_RT_THDUMP=1` (2 iterations): 480 threads with 0
  activations (the Reactive reporting processes of the static assertions wake only on a failure, plus the testbench). One thread (114, the
  refused muldiv assertion) has 981 586 activations (every negedge). `CARC_RT_STATS`: threads=482, activations=3 252 282, notifies=2 038 859.
  So "about 7 dynamic units" cannot be reached (the census counts dormant reporters); judge by activations/notifies and `perf`.

## 2. What the one thread costs (upper bound)

`CARC_SVA_UNSAFE_NO_CHECK=1` (skips the whole-design check; measurement only, never shipped) builds the muldiv assertion static:

| build | instructions | cycles (3 runs) | notifies | threads with activations |
|---|---|---|---|---|
| base | 27.015 G | 9.63 / 9.63 / 9.83 G | 2 038 859 | 114: 981 586 |
| unsafe (all static) | 24.428 G (-9.6 %) | 9.07 / 9.08 / 9.09 G (-5.6 %) | 127 454 | none |

That is the whole prize on E203 nodelay cmark: -9.6 % instructions, -5.6 % cycles.

## 3. Experiments (all negative)

The refusal is the rule of time 0 (`svastatic.rs`, rule 3): the clock falls at time 0 and the data may settle at time 0, so a live read at the first
edge may differ from the Preponed value (16.5.1).

1. **Static unit, first time step reads Preponed shadows, others live** (`lane/v9-sva1-t0v2`, commit 617907d7; `SiteVerdicts::t0`, reducers in
   `tests/svastatic.rs` all green, E203 stdout identical, 0 refused, notifies 127 454). Exact by construction, but the shadow refresh is a
   kernel Preponed process run **every time step**: a dynamic reader of the muldiv cone forces that cone (cluster `dc1260_x`, X path) and the
   static-to-kernel sync every step. Measured 26.589 G instr (-1.6 %), cycles 9.80 G (**+1.5 %**, worse). The first variant (flag + shadows copied
   every step) measured 27.014 G / 9.7 G. Guarding the copy with `if first` does not remove the cost: it is the per-step read, not the copy.
2. **No process: the time-0 condition is a helper variable whose initializer is the property over the initial values** (`default_mode`, nets
   included), the first step chosen by `$realtime == 0`. No per-step cost, but **wrong**: E203 stops at time 0 (`%Fatal ... muldiv.v:624`, golden_res
   and muldiv_o_wbck_wdat x). The oracle's Preponed value of `muldiv_o_valid` at time 0 is not the X an uninitialised net holds: carcilator
   computes the initial values of net cones (`static_init`, then the Preponed region, then the first settle), so the X-constant model passes the
   reducer (`y = q + 1` is x) and fails E203. An exact version needs that initial evaluation, not a constant.
3. Not run: a one-shot Preponed process (kernel `new_preponed_once`). It does not help while the schedule treats the process as a dynamic reader of
   the cone (`ReadsDynamic`), which is where experiment 1's cost comes from.

## 4. Found on the way (not fixed)

* The oracles disagree at time 0 for a `negedge` assertion over x -> 0 data (`logic clk` set to 0 by an `initial`): with `assert property
  (@(negedge clk) (a === 8'bx))` on `wire [7:0] a = cnt` (`cnt = 0` declared), `CARC_NO_SVA_STATIC=1` reports `0 C2` in the native engine and not
  in the interpreter; the static lowering reports neither. The time-0 edge of an X-initial clock is not pinned down between the engines (D1 in
  `docs/divergences.md` territory), which is also why a time-0 exemption is hard to prove exact.
* `cargo test -p carc-codegen-native --test svastatic` passes on the base (26 tests).

## 5. What would land the 9.6 %

(a) A kernel-side "time-0 Preponed snapshot" that is taken once at `start` (after `static_init`, before the first settle) into hidden variables,
read only by the static unit and only through a `$realtime == 0` mux, with the schedule not treating the snapshot writer as a per-step reader of
the cone; or (b) proving, for muldiv, that the condition holds at time 0 whatever the data is (`disable iff` = `~rst_n | flush_pulse`; `rst_n`
reaches the checker through the reset-synchronising flops whose async reset is asserted by the testbench's time-0 write), which needs the
svaeval abstraction extended to flops with an asynchronous reset. Both are bigger than this lane's budget for one assertion.
