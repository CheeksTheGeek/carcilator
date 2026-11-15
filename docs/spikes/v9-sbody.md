# v9-sbody: cheaper four-state bodies where X is real and persistent (HammerBlade, BlackParrot)

Lane v9-sbody (2026-11-15), branch `lane/v9-sbody` from d053ab80 (= integ/v105). CPUs 4-7,20-23, scratch `/mnt/ssd/carc-lanes/v9-sbody` (deleted at hand-back). Cycles are `cycles:u`, **min / median of 11 interleaved runs on CPU 5** (21 idle), the reference Verilator 5.053 (RTLMeter `Vsim`) in the same set; instructions exact (`instructions:u`); stdout md5 (without `$finish` lines) equal to the base's in every row. LRM default (four-state).
Workloads: HammerBlade 2x1 `amoadd +iterations=6000` (`HB`), BlackParrot 1x1 `cmark +iterations=1` (`BP`), VeeR-EL2 `dhry +iterations=300` with `tools/bench/v9/EL2_tb_top.sv`, Servant `serv` `dhry +iterations=20` (`SV`).
Builds: one harness-equivalent build per design for the base and one for the final (`tools/bench/v9hot/gen.py`, which now also knows `SV`), plus free generated-crate rebuilds with line tables (`CARGO_PROFILE_RELEASE_DEBUG=line-tables-only CARC_NO_HUGE_TEXT=1`) for the profiles and the variant sweep (all variant comparisons use one build flavour).

**Result: the four-state *bodies* are 9-13 % of HammerBlade's instructions and 6-10 % of BlackParrot's, spread over 627 / 164 `_s` bodies and 169 / 236 slow sequences with no body above 0.15 % (HB) or 1 % (BP): there is no big item inside them. What was measurable is branches: the logical operators on one-bit operands (`&&`, `||`, `!`, `==`, `!=`) and `?:` branched on the X-ness of each operand and kept every unit that used them out of the plane-closed (inline, branch-free) form. Emitting the one-bit forms as bitwise plane operations is exact and default-on: HammerBlade cycles -5.9 % / -6.5 % (1.822x -> 1.715x Verilator), instructions -1.2 %; BlackParrot cycles -1.3 % / -1.8 %; VeeR-EL2 and Servant neutral.** Two further experiments were negative (section 4).

## 1. Census (IBS op samples, `perf record -a -C <cpu> -e ibs_op/cnt_ctl=1/ -c 100000`, symbolised with the inline frames by `tools/bench/perf_symb.py`; instructions are the samples scaled to the exact `instructions:u`)

### 1.1 Where the instructions are (base)

| class | HB amoadd 6000 (49.93 G) | BP cmark 1 (65.36 G) |
|---|---:|---:|
| `dw` dirty walks (cluster fast arms inlined) | 22.2 % (11.3 G) | 32.9 % |
| `dc_x` guarded slow sequences | 12.0 % (6.07 G, 169 sequences) | 5.8 % (4.03 G, 236) |
| `_s` four-state bodies | 9.2 % (4.65 G, 627 bodies) | 3.9 % (2.69 G, 164) |
| `_f` fast bodies called out of line, unit entries | 0.4 % | 4.0 % |
| `dc` clusters not inlined | 4.4 % | 7.1 % |
| clocked runners `crun`/`ccm`/`cra` | 10.9 % | 8.1 % |
| kernel, runtime, `static_eval`, other | 38.9 % | 36.0 % |

**Why `dw` is 12x its two-state share (v9-hb): it is not the X branch.** In the two-state build the clusters are called (`dc` 40.8 %, `dw` 2.1 %); in the four-state build each cluster's fast arm is inlined into the walk (`dc` 4-7 %, `dw` 22-33 %): dw+dc is 26.6 % (HB) against 42.9 % two-state. What the X adds inside `dw` is the guard `xl(cx[g] != 0)` (3.2 % of the `dw` samples), the fast-arm clears `xbc` (1.4 %) and the value snapshots `snap` (2.4 %): 1.0 % of the run. The X cost is `dc_x` + `_s` (21.2 % HB, 9.7 % BP) plus the 1.59x cluster runs (v9-hb).

### 1.2 The slow sequence `dc<N>_x`, by what the instructions do (HB 6.07 G / BP 4.03 G)

| item | HB | BP |
|---|---:|---:|
| fast bodies `_f` of the units whose inputs are X-free (the two-state work of the run) | 29.3 % | 21.6 % |
| frame, prologue/epilogue, spills, `ox` zero-init | 19.8 % | 20.1 % |
| unit entry wrappers (`if xl(xbw(..) & mask != 0) { _s } else { _f }`, 5-8 instructions each) | 16.8 % | 15.5 % |
| planes-only bodies `_qn` | 9.8 % | 7.4 % |
| unknown-plane compare `xne` + snapshot `xld` + flags | 3.9 + 2.6 + 3.0 % | 6.9 + 3.7 + 4.6 % |
| `_qx` bitmap maintenance, `qput_plc`, `qsel_limb`, xbw, guard, other | 14 % | 20 % |

Per slow run this is the v9-xslow picture (about 280 instructions); nothing in it is X arithmetic that an operand-level rule could skip: 29 % / 22 % is the two-state work, the frame and the entry tests are structural.

### 1.3 The 20 hottest `_s` bodies, per operation (static counts over the generated source of the 20 hottest by samples)

| per body | HB (20 bodies = 2.15 % of instructions) | BP (20 bodies = 3.49 %; one body is 0.97 %) |
|---|---:|---:|
| plane operations (`and`, `or`, `sel`, `put`, ..) | 7.4 | 21.8 |
| branches on X or control flow (`truth`, `index`, `if`, `match`, `break`) | 4.2 | 4.4 |
| operands whose unknown plane is statically 0 (`Qn::raw(c, 0)`) | 2.2 | 2.1 |
| plane loads (`qv` reads), of them re-reads of a variable already read | 9.1 (1.6) | 16.4 (4.5) |
| packed/plane conversions (`from_planes`, `to_planes`, `qsel_pl`, `qput_pl`) | 0.9 | 4.8 |
| bitmap maintenance (`xbp`, `plane_nz`) | 4.1 | 4.0 |

* **Operands with a static zero unknown plane are already specialised**: `Qn::raw(k, 0)` with a constant `k` is folded by LLVM to the two-state form (`a.and(raw(0x35, 0))` is 3 instructions, checked in a scratch crate; with a run-time `k` it is the general 15). The generated HB source has 7 330 constant `raw(0x..u.., 0x0)` operands and only 1 448 `raw(vN as uN, 0)` with a run-time two-state operand: a specialisation for those would touch about 1 448 static sites, none hot.
* The operators compile to what a hand-written plane formula would (and: 14 instructions against 9 for the minimal 7-operation form; mux, eq, add: branch-free for known operands); the plane re-reads are merged by LLVM where no store intervenes.
* The 20 hottest `_s` bodies are 2.15 % of the instructions: a sweep over 627 bodies (the hottest is 0.15 %) is flat. By form (HB, share of all instructions): straight-line bodies that are plane-closed in form but called out of line 3.3 % (226 bodies: units of combinational loops called by `icoloop`, wide shifts, 99-bit parts), bodies with `if`/`match`/`break` (partial stores at a data-dependent index, `case`) about 5 %, bodies with `log_and`/`log_or`/`log_not` 1.5 %.
* BP: 3 bodies are 2.1 % of its instructions (the 366-bit struct assembly `u0_3247_s`, 1 415 instructions of `set_slice` into an `L<6>` local, 1.0 %; `u0_7695_s` 0.7 %); not attacked (a halved body is 0.5 %).

### 1.4 Branches (`branch-misses:u`, 171 M for HB four-state against 8 M in Verilator and 14 M two-state)

Branch misses by class (HB base): `dw` 24.7 %, clocked runners 24.6 %, `dc_x` 12.9 %, `_s` 10.1 %, runtime 6.7 %, `dc` 4.3 %. The data-dependent branches of the plane operators sit inside `_s` and the units of the slow sequence: `log_and` was `short-circuit` code with two to three branches per call (the asm of `Qn::<u8,1>::log_and` has `je`/`jne` on X-ness of each operand), `mux` branched twice. That is what the change removes.

## 2. The change (default on; `CARC_NO_Q1BIT=1` at generation time off)

1. **One-bit logical operators as plane operations** (`fast/quad.rs`, `emit_op_q`, `q1_bitwise()`): `a && b`, `a || b`, `!a`, `a == b`, `a != b` with one-bit operands are emitted as `and`, `or`, `not`, `xnor`, `xor`. LRM: the logical operators take the truth of an operand (11.4.7, 11.4.8), which for one bit is the bit itself (1 true, 0 false, X and Z unknown), so the tables of `&&`/`||`/`!` and of `&`/`|`/`~` coincide for 0, 1, X, Z read as X; 11.4.5 gives `==` X when either bit is unknown and the bitwise `~^` the same. Exact, and the bodies that used them become *plane-closed* (`xq::eligible`: no operation creates an unknown bit from known ones), so the slow sequences run them inline as `_qn` with the other units of the run instead of calling `_s` (HB: 957 `log_and` + 403 `log_not` + 895 `log_or` call sites -> 4 + 30 + 70, 312 more `_qn` bodies).
2. **One test for an X/Z branch condition** (`branch_q`): `match c.truth() { One, Zero, _ }` where X goes to one of the two sides is now `if c.is_one() {..} else {..}` (or `is_zero_known()` when X takes the then side): one test of the planes, not two.
3. **Runtime** (`qp.rs`): `log_and`/`log_or`/`log_not`/`red_*` combine the operand flags with `&`/`|` (no short circuit); `mux` picks the arm of a *known* select by conditional moves and branches only for an unknown select.

Tests: `tests/xspec.rs::one_bit_logical_operators_are_the_bitwise_plane_forms` with `tests/sv/xspec_q1bit.sv` (all 64 combinations of 0/1/X/Z on three inputs through `&&`, `||`, `!`, `==`, `!=`, a reduction and a one-bit `if`; native equals the interpreter with `CARC_XB_CHECK=1`; the structural check is red with `CARC_NO_Q1BIT=1`: the logical methods return and no `xnor(` is emitted); `carcilator-rt/tests/qp_diff.rs` (the `Qn` operators against the `BitVec` ones: now also `log_and/or/not/eq/ne == and/or/not/xnor/xor` at one bit and `is_zero_known == truth() == Zero`).

## 3. Per-change table (HammerBlade `amoadd +iterations=1500`, line-table builds of one generator output family, `perf stat` on CPU 5/7, one run each: indicative, not interleaved; the final harness numbers are section 5)

| variant | instructions | cycles | branch misses |
|---|---:|---:|---:|
| base | 12.643 G | 7.145 G | 50.1 M |
| E1: runtime `log_*` without short circuit only | 12.537 G | 6.933 G | 43.6 M |
| E2: + one-bit `&&`, `||`, `!` as `and`, `or`, `not` | 12.475 G | 6.802 G | 44.1 M |
| E3: + `==`/`!=` (the first arm order made them unreachable), `branch_q`, branch-free `mux` | 12.498 G | 6.583 G | 39.2 M |

Clean CPU-5 sets (7 interleaved runs, same flavour, HB cycles min): base 27.92 G; E3 25.64 G; **mux known-select cmov (final) 25.32 G**; mux unchanged from base 25.84 G; `log_*` short-circuit again with the final mux 25.31 G (the runtime `log_*` change is neutral once the one-bit forms are bitwise; kept because it helps the multi-bit operators). EL2 instructions: base 8.879 G, E3 8.911 G (branch-free `mux` +20 M), final 8.905 G; cycles in the set: base 3.251, E3 3.286, final 3.263 (flavour of the line-table build, not the harness).

## 4. Experiments that did not pay

| # | experiment | result |
|---|---|---|
| N1 | `qsel_limb` branch-free (clamped index, masked limbs, `<< 1 << (63 - sh)`: a dynamic select position as conditional moves) | instructions -8 M, **branch misses +10 %**, cycles +1-2 % (3 runs each): reverted |
| N2 | `Qn::index` for `W < 64` as a sign extension (no sign or range test) | instructions -3.5 M (0.03 %), cycles unchanged within noise: reverted |
| N3 (analysis) | operand specialisation on a statically zero unknown plane | already done by LLVM for constants; 1 448 run-time two-state operands in the HB source (section 1.3): not built |

Not tried, with the numbers that rank them: grouping the unit entry tests of consecutive wrapper units (16 % of `dc_x` = 2 % of HB instructions, gain only for X-free groups, a loss of one test otherwise); the frame of `dc_x` (20 % of `dc_x`); the `u0_3247_s` struct assembly of BP (1 %).

## 5. Final numbers against Verilator (CPU 5, min / median of 11 interleaved runs; base = d053ab80 harness build, final = this branch harness build; Verilator 5.053 in the same set)

| workload | Verilator cycles G | base cycles G | final cycles G | final / base | final / Verilator (cycles min) | instr G base -> final | final / Verilator instr |
|---|---|---|---|---|---|---|---|
| HammerBlade 2x1 amoadd 6000 | 14.954 / 15.169 | 27.245 / 27.611 | **25.649 / 25.816** | **-5.9 % / -6.5 %** | 1.715x (was 1.822x) | 49.930 -> 49.322 (-1.2 %) | 1.202x (was 1.217x) |
| BlackParrot 1x1 cmark 1 | 13.714 / 14.012 | 37.878 / 38.357 | **37.378 / 37.681** | **-1.3 % / -1.8 %** | 2.726x (was 2.762x) | 65.365 -> 65.349 | 1.610x |
| VeeR-EL2 dhry 300 | 3.643 / 3.699 | 3.259 / 3.313 | 3.248 / 3.281 | -0.3 % / -1.0 % | 0.892x (was 0.895x) | 8.879 -> 8.905 (+0.3 %) | 0.897x |
| Servant serv dhry 20 | 12.347 / 12.433 | 15.604 / 15.703 | 15.649 / 15.719 | +0.3 % / +0.1 % (inside the +-0.5 % spread) | 1.267x (was 1.264x) | 53.469 -> 53.028 (-0.8 %) | 1.241x |

stdout md5 of every row equals the base's (HB `1b2fe037`, BP `e5febd77`, EL2 `fcc54e85`, SV `88e63e64`). HammerBlade's stdout differs from Verilator's by the LRM X-initial lines of `bsg_tag_master` (v9-hb section 1), as before; BP's md5 differs from the reference run's as in the base (`$finish`/timestamp lines are not normalised by this quick md5).

## 6. What is not done

* HammerBlade stays at 1.7x and BlackParrot at 2.7x Verilator's cycles: what remains is the structure of the slow sequence (frame 20 %, entry tests 16 %, two-state work 29 %), the 1.59x cluster runs, and IPC (branch misses 39 M against 8 M). The census says no operator-level rule is left; the next levers are structural (profile-free hot/cold split of `dc_x`, fusing the entry tests of a run of `_s` units).
* A BP struct-assembly body (`u0_3247_s`, 1 415 straight-line instructions, 1 % of BP) builds a 366-bit value by 60 `set_slice` calls into an `L<6>` local; a `put`-style OR of disjoint parts would halve it (0.5 % of BP).
