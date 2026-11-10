# v8-f4perf: why four-state is slow on real designs (diagnosis, 2026-11-09)

Status: **diagnosis only.** No generator change landed in this lane (see "What was not done"). All numbers: native-only,
CPUs 28-31 shared (load 13-25), `tools/bench/rtlmeter_carc.py`, binary built from lane/v8-lrmdef 2971b08c.

## 1. Is VeeR-EL2 four-state slow or stalled? Both, from two independent causes

| run (VeeR-EL2 `default`) | build wall | result |
|---|---|---|
| `--two-state`, dhry +iterations=17500 | 32 s | 52.3 s CPU, stdout identical to Verilator (114 kcycles/s) |
| default four-state, dhry | 184 s | no result in 499 s (timeout); `+iterations=1` no output in 60 s |
| default four-state, hello (2229 cycles in Verilator) | same binary | **does not finish**: simulated time is 212,435 (21k clocks, 10x the expected end) after 100 s and still advancing |
| `--x-initial 0` (four-state storage, initial 0), hello | 192 s | finishes, stdout identical to Verilator, 24.4 s CPU for 2229 cycles = 91 cycles/s (two-state: 0.03 s) |

1. **Cost (about 1250x per cycle, not the 10x of the micro in fourstate.md).** With `--x-initial 0` the design runs
   correctly, entirely on the event kernel: `CARC_RT_STATS` shows about 237 process activations per time unit
   (about 2300 per clock), at about 2 us each over `BitVec` cells (perf: `Kernel::subscribe`, `check_waiter`,
   `notify_now`, `SmallVec` drop, `BitVec::resize` dominate). The static schedule that makes the two-state build
   fast (16956 of 17772 units static) is gone: 2 of 18797.
2. **Stall (functional, from X, not a loop).** With the LRM initial X, hello never completes. Interpreter probe
   (patched copy of `tb_top.sv`, `$isunknown` prints; probe files are scratch, not committed): the core's `pc` is X
   from cycle 4 on. Chain found: `tlu_flush_lower_r` goes X at cycle 4 because `take_halt` is X, because
   `debug_halt_req_f` (flop `halt_ff`, `el2_dec_tlu_ctl.sv:1087`) is X, which comes from the debug/halt request
   inputs the testbench leaves undriven (`logic i_cpu_halt_req ...`, assigned only after `rst_l = #25 1'b1`) and
   other tb pins. X in the pc then poisons fetch (`ifu_axi_araddr` X, `lsu_axi_awvalid` X) forever. Whether every one
   of these X is LRM-correct or some is X-pessimism of ours was **not** settled (needs a per-signal comparison against a
   four-state reference such as iverilog on a cut-down core; `--x-initial 0` removes the stall, so the initial X of
   some uninitialised state is the trigger). Consequence for the target "stdout identical to Verilator": EL2/four-state
   output *does* depend on X, so it cannot match until that is explained or the tb input X is fixed; this is the
   LRM-correct behaviour of the unmodified testbench only if the chain above is all LRM X propagation.

So the user-visible "no output" is: ~1000x slower dynamic path **and** an X-stalled core that would never finish.

## 2. Census: what blocks the four-state static path (VeeR-EL2, first plan)

The first plan is promising: **17164 of 18797 units static, 3 dynamic**, 15248 native two-plane variables
(`quad_native_set`, `stat.rs:9533`). Then 6600+ units fail to emit and each replan (five of them) removes the
variables a failed unit touches from the two-plane set, which fails their readers, and so on down to 2 static units
(`native.build.log`: 17164 -> 10317 -> 2181 -> 52 -> 4 -> 2). Reasons for the units that failed in the first plan:

| count | `cannot be emitted` reason | cause |
|---|---|---|
| 2136 | variable is not a native field (four-state, N bits, not in the two-plane set) | 2102 are wider than `MAX_QUAD` = 64 bits (5632, 1024, 256, 128, 96 bit regfile/BTB/BHT/tag arrays); 34 narrow ones touched by event-driven code |
| 2097 | partial write of a four-state variable | `fast/quad.rs store_qf` only stores whole variables |
| 1372 | four-state value in the static path | wide (>128 bit) or array-element four-state values (`BANKS[N]`, `LEVEL[N]`, `gpr[N]` writers) |
| 891 | unpacked array of four-state elements | memories/arrays have no two-plane form |
| 90 | write of a four-state variable that is not a whole-variable store | as above, other shape |
| 14 | non-bit value, Call on four-state, event control on a non-variable | |

Two structural facts, independent of which reason is fixed first:

* **The cascade.** A static unit that fails to emit demotes everything it touches, and event-driven code cannot touch a
  two-plane field (`quad_native_set` excludes any variable an event-driven process reads or writes; `store_qf` refuses a
  `proc`; static units cannot read kernel cells because `function_io_g` gets only `&mut D<n>`, not the `World`). One
  unsupported shape therefore turns into a whole-design collapse. Any scheme must make the four-state fallback local to
  the unit (never "this unit is dynamic"), which is exactly point 4 of the integrator's speculative design.
* **Testbench variables** (`clk`, `rst_l`, anything an `initial`/`always #5` writes) are event-driven-touched, so every
  static reader of them fails with "not a native field". Minimal repro: shape
  (`logic clk=0, rst=1; always_ff @(posedge clk) if (rst) a<=0; else a<=a+1; always #5 clk=~clk;`): 0 static units
  in four-state, 1 in two-state.

## 3. Assessment of the speculative two-state design (integrator note)

Sound (the exactness argument in the note holds: on X-free operands every LRM operator equals its two-state
counterpart; X is born only at the listed sites). It is also the right answer to the cascade. What it needs here, in
dependency order, none of which exists today:

1. **Representation.** Today a two-plane variable is one `u128` field `(v | u << w)` that only static units may touch;
   a two-state field is `s.v<N>` shared with the kernel through `notify_u`/`dirty_in`. The speculative scheme needs the
   *two-state layout kept for every variable* (so the whole existing static/dynamic boundary, schedule, `nat_width`,
   `Root::Field` reads in typed dynamic processes keep working unchanged) plus, only for variables whose census says
   they can carry X, a side unknown plane `s.x<N>` and one "may hold X" flag bit in a flag word. This is a change to
   `fast.rs` `nat_width`/`nat_width_2s` (four-state types are rejected there), `fast/layout.rs`, `stat.rs` field
   emission, the VCD/`sync_out` boundary, and every `i.four_state` test (about 40 sites in the generator).
2. **Two bodies per unit.** `Fast` already has both emitters (typed two-state and `with_quad` `Q` mode); the `Q` mode must
   read/write the split planes instead of the packed `QF` field and `Q::from_bv` cells, and a unit's prologue picks the
   body from the flag words. Unit-level, not unit-pair level, so the schedule is the two-state one.
3. **Guards at X-birth sites** in the fast body (divisor 0, index out of range, `**`, X/Z literals, wide shifts by
   unknown) deopting to the four-state body for that evaluation: new emission in `emit_bin`/`index_of`/`Extract`/arrays.
4. **Memories.** A per-word X bitmap for unpacked arrays (891+ units here): array stores in `store_arr`, NBA queues,
   `$readmem` (which marks words known), bulk init.
5. **Edges.** `posedge` from X (LRM 9.4.2 table 9-2) in `stat.rs` sampling: the fast body samples two-state; a flagged
   trigger variable must sample both planes (`stat.rs:9053`, today refused: "edge trigger on a four-state variable").
6. **Kernel side.** Dynamic processes read the two-state field plus flag; a dynamic process with four-state values
   would use the existing `Q` typed mode through the same split planes (reads exist, writes `store_qf` refuses `proc`).

This is the multi-week core of `fast.rs` (6.0k lines) and `stat.rs` (9.9k lines) that fourstate.md already scoped as
"a rewrite of the two-state assumptions"; it was not attempted in this lane's time. The integrator's convergence claim
("pre-reset everything is X, runs four-state first, converges to fast bodies after reset") is the part that decides the
speed: EL2 shows an X that **never converges** (section 1.2) without a testbench change, so for that testbench the
four-state bodies run forever whatever the generator does; only designs/testbenches whose X dies after reset reach 1.1x.

## 4. Static xfree across instances (item 2): why it does not help these designs

`xfree::analyze` refuses on the first of: more than one instance, ports, nets, functions, arrays, structs. Lifting
"more than one instance" alone proves nothing for EL2/OpenTitan (functions, arrays, nets, uninitialised flops that are
only reset by a signal). A sound per-variable proof ("initialised before any read that matters") must treat a reset-driven
register as X until its reset fires, which is observable (it is exactly the X of section 1.2), so static xfree cannot
remove those planes; only the dynamic flags of the speculative design can, once the X has actually gone. Static xfree
remains useful for the testbench control variables (clock, reset, counters with declaration initialisers written only
with known values), which fixes the "testbench variables" blocker above; not implemented here.

## What was not done (and why)

* No generator/analysis change. The scheme in section 3 is larger than one lane step and was not safe to start without
  a green baseline regress under the new default; the partial fixes available on the current architecture (partial
  `store_qf`, wide `QF`) do not change the EL2 result because of the cascade.
* No OpenTitan / E902 / Vortex four-state vs two-state remeasurement (OpenTitan four-state build is 6600 s; the numbers in
  fourstate.md from v8-lrmdef stand).
* No `cargo test`/regress runs (no code change except the harness variant below).
* Harness: `RTLMETER_COMPAT=x0` in `tools/bench/rtlmeter_carc.py` builds with `--x-initial 0` (used above).

Next step: the integrator's design, starting with items 1 and 2 of section 3 on `tests/sv/quad_static.sv`-style reducers
(red-first: native == interpreter with X before reset, never-reset datapath register, partially written memory, div by 0,
out-of-range index, Z on an undriven net, casex with X), then the EL2 testbench X chain.
