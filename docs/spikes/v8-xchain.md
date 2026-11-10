# v8-xchain: is our X LRM-exact? (VeeR-EL2 four-state never leaves X), 2026-11-09

Branch lane/v8-xchain from lane/v8-f4perf 2e669b43. Method: the interpreter (`--interp`, four-state default) on a
copy of RTLMeter's `tb_top.sv` with `$display` monitors (probe files are scratch under
`/mnt/ssd/carc-lanes/v8-xchain/el2`, RTLMeter sources untouched), then the native build on the same monitor.
iverilog cannot compile EL2 (packages, interfaces, unpacked structs), so the four-state reference for the chain is
the LRM text plus a reducer (`tests/lrm/xprop/el2_chain.sv`) that iverilog, the interpreter and native all run.

## 1. The chain (v8-f4perf's guess was wrong)

v8-f4perf blamed the halt/run request inputs the testbench leaves undriven until `rst_l = #25`. Those are not the
cause: their synchronisers are reset (`sync h=0 r=0 mh=0` on every cycle). The X comes from the JTAG pins.

| # | node | our value | LRM rule | verdict |
|---|---|---|---|---|
| 0 | `tb_top`: `assign jtag_trst_n = 1'b0` (tck/tms/tdi likewise 0) | the variable is X, then 0 after the time-0 settle | 6.8 (a `logic` is X until written); 4.7/9.4.2: the X->0 change is a negedge only for a process already waiting | right, see 1 below |
| 1 | `rvjtag_tap`: `always @(posedge tck or negedge trst) if (!trst) state/dr <= reset` | never fires: `state`, `dr` stay X | 9.4.2 Table 9-2: X->0 is a negedge, but the process has not started when the net settles, so it misses it (a race the LRM leaves open) | right (iverilog agrees: `q=x`); native agrees on EL2 |
| 2 | `wr_en`/`rd_en`/`addr` = `dr` bits | X | continuous assignment of X | right |
| 3 | `dmi_jtag_to_core_sync`: `always @(posedge clk or negedge rst_n) if (!rst_n) wren <= '0; else wren <= {wren[1:0], wr_en}` | reads 0 while `porst_l` is low (t=1..11), `wren[0]` = X after the first clock past 11, `c_wr_en = wren[1] & ~wren[2]` = X at the third | 12.4 (`if` on a known condition), 11.4.8 (X & 1 = X; no dominating 0 exists) | right |
| 4 | `dmcontrol_wren = (addr == 7'h10) & dmi_reg_en & dmi_reg_wr_en` | X | 11.4.5 (`==` with X bit and no known mismatch is X), 11.4.8 | right |
| 5 | `rvdffs`: `din = en ? din_new : dout` into `dmcontrol_reg[31]` | X (en = X, din X, dout 0) | 11.4.11: X condition merges bitwise, 0 vs x is x | right |
| 6 | `dbg_halt_req = dmcontrol_wren_Q & dmcontrol_reg[31]` | X | 11.4.8 (X & X) | right |
| 7 | tlu `debug_halt_req = (dbg_halt_req_final \| mpc_debug_halt_req_sync \| (reset_delayed & ~mpc_reset_run_req)) & ~internal_dbg_halt_mode_f & ~ext_int_freeze_d1` | X (every other term is a known 0 or 1) | 11.4.8 (X \| 0 \| 0 = X; X & 1 & 1 = X) | right |
| 8 | `enter_debug_halt_req`, `debug_halt_req_ns`, `halt_ff` flop (`debug_halt_req_f`) | X at t=45, the first clock after release | 11.4.8, flop captures X | right |
| 9 | `take_halt = (debug_halt_req_f \| pmu_fw_halt_req_f) & ~synchronous_flush_r & ~mret_r & ~halt_taken_f & ~dec_tlu_flush_noredir_r_d1 & ~take_reset` | X (the other factors are all 1) | 11.4.8 | right |
| 10 | `tlu_flush_lower_r = ... \| take_halt \| ...`, then flush path/pc | X, then ifu/lsu addresses and valids X | 11.4.8 | right |

Every node was printed in the interpreter at the clock where it first goes X and every other term of each
expression is a known value that does not dominate, so no step is X-pessimism of ours. The reducer
(`el2_chain.sv`, TAP + synchroniser + `en ? din : dout` + flop) gives the same values in iverilog, the interpreter and
native, and with the pins driven by a 1->0 pulse of `trst_n` the X never appears (`chain-driven-pins-stay-known`).

1. The one soft spot is node 1. A constant `assign x = 0` to a `logic` is an X->0 update at time 0. Whether the
   `always @(negedge x)` that is also starting at time 0 sees it is a race the LRM does not resolve (4.7). Carcilator's
   interpreter (and iverilog) settle continuous assignments first, so the process misses the edge (`docs/fourstate.md`);
   Verilator has no X, so the pin never moves. **Testbench fix** (RTLMeter source untouched, a copy):
   `initial begin jtag_trst_n = 1'b1; #1 jtag_trst_n = 1'b0; end` instead of `assign jtag_trst_n = 1'b0;`. With it the
   TAP is reset and EL2 hello finishes, identical to Verilator (section 4).
2. Open engine mismatch found on the way (not fixed): for the simplest shape
   `logic t; int n = 0; always @(negedge t) n++; assign t = 1'b0;` the interpreter and iverilog give `n=0`, native's
   event kernel gives `n=1` (it arms the waiter before the comb region runs); the static path agrees with the
   interpreter (`settle_const`: constants give no edge) and so does native for the richer shape in the same probe
   (`S1..S6`). Both outcomes are LRM-legal (race), but the two engines must agree; the fix is to arm explicit-sensitivity
   waiters after the time-0 comb region in `design.rs` (`Spawn::AlwaysSens`), which was not attempted. It does not
   matter for EL2 (native shows the same X there, `n1` run).

## 2. Operators and statements audited (498 probe rules, `tests/lrm/xprop/`)

`ops.sv` (94 rules, scalar and 4-bit vectors), `wide.sv` (324: the same rules at widths 2, 8, 63, 64, 65, 127, 128, 129,
200), `edges.sv` (37: Table 9-2 for all 16 transitions, `if`/`!` with X in clocked code, async reset from X,
`iff`, `wait`, `#x`, unconnected ports, initial values, array index X, net `?:`, wire resolution, `%h/%b/%d/%o` of x/z),
`misc.sv` (37: 4- to 2-state conversion, extension, enum/struct defaults, `repeat`, LSB-only edges, `**`),
`port_default.sv` (2), `el2_chain.sv` (4). Covered and already right in both engines: bitwise dominating 0/1,
`&&`/`||`/`->`/`<->` with a known dominating operand, reduction ops, `==`/`!=` (known mismatch beats X), `===`,
`<` and arithmetic (all X), division/modulo by 0, shifts by X, `?:` bitwise merge, concatenation, bit/part select
with X index (read X, write dropped), `if (x)`, `case`/`casez`/`casex` (X selector, wildcard rules), loops with an X
condition, `$countones`/`$onehot` ignoring X, `$isunknown`.

Red-first findings, all fixed in both engines (interpreter `BitVec`, native `BitVec` and two-plane `Q`, folded
constants in `carc-number`):

| rule | was | now |
|---|---|---|
| 11.4.6 `==?`/`!=?`/`inside`: "compared as for the logical equality" | the loop ran from bit 0 and returned X at the first X/Z left bit, hiding a known mismatch higher up (`4'b1x00 ==? 4'b0000` was X; `inside` likewise) | a known mismatch anywhere is 0 (1 for `!=?`), X only if no mismatch (18 red wide rules, 1 red scalar) |
| 12.7.2 `repeat (v)` with an x/z count | the unknown bits were read as 0 (`repeat (4'b1x01)` ran 9 times) | zero times |
| 23.3.3.3 unconnected input of net kind | X (`input logic a`, `input wire [1:0] w`) | `'z` (variables keep X, `input var logic`) |
| 23.2.2.4 `.p()` explicit empty on an input with a default | the default was used | unconnected (z); an omitted port still uses it |

`carc-interp/tests/golden.rs` (Verilator V3Number rows) skips the `wild_eq`/`wild_neq` rows where V3Number's first-X
shortcut differs from the LRM, like the relational rows it already skips.

## 3. Verdict for EL2

X is LRM-correct for the unmodified testbench, so it cannot match Verilator in four-state: the TAP flops are never
reset (node 1) and the X reaches the pc (node 10). It is not X-pessimism of ours. The cure is in the testbench (above).

## 4. Results (four-state default, native-only, event kernel, CPUs 28-31 shared at load 15-45)

| design / test | unmodified RTLMeter testbench | result |
|---|---|---|
| VeeR-EL2 default hello | does not finish (2000 s timeout, X pc, section 1) | **with the TRST_N pulse fix: finishes, stdout identical to Verilator** (`Hello World from VeeR EL2 / TEST_PASSED / minstret = 330, mcycle = 726`), native 26 s CPU (85 cycles/s); the interpreter gives the same (about 3 min) |
| VeeR-EL2 dhry (5.98 M cycles) / cmark (5.28 M cycles) | not run (same stall) | with the fix: did not finish in 14000 s wall (about 6000 s CPU under contention). At the measured 85 cycles/s they need about 19 h / 17 h. Speed, not X (the cause is the dynamic path, v8-f4perf section 1.1) |
| XuanTie-E902 hello | finishes, stdout identical to Verilator (33 s) | pass |
| XuanTie-E902 cmark (974 k cycles) | no X problem seen | did not finish in 14000 s wall (11531 s CPU, no output yet): event-kernel speed again |
| Vortex mini hello | finishes; the program output and the post-hook match | stdout differs from Verilator only by 634 `%Error ... Assertion failed` lines: 633 during the 100 ns reset (all state still X, immediate assertions whose expression is X fail, LRM 16.3) and 1 at 83565 (`VX_dp_ram.sv:226 read after write hazard`). Removing the `%Error` lines leaves the output identical. Verilator is two-state and never evaluates those X |
| Vortex mini sgemm (4.19 M cycles, 3 iterations) | first iteration prints the same 633 reset-time assertion lines | did not finish in 14000 s wall (11776 s CPU); about 150 cycles/s measured on hello puts it at about 8 h |
| OpenTitan default hello (102.7 k cycles) | | four-state native build 4448 s on the second attempt (the first exceeded the 7200 s harness budget under load); hello did not finish within 62 min of CPU (event kernel, no output yet, run abandoned) |

The X findings for these designs are exactly the two classes above: unmodified-testbench X that the LRM keeps
(EL2 TAP, Vortex reset-time assertions) and nothing else; no design showed X-pessimism of ours after the
fixes. The remaining gap to Verilator on the large tests is event-kernel speed (v8-f4perf), not value propagation.

## 5. Gates

fmt clean; clippy `-D warnings` clean (workspace minus the four excluded crates); `cargo test --release` for
carc-number, carc-interp, carcilator-rt, carc-elab all ok, `carcilator --test lrm_xprop` 6/6 (interp and native for
498 rules); scheduling-filter regress (401 tests): interp compat 268 pass (baseline 267, 0 pass->fail), native compat 285
(baseline 283, 0 pass->fail); LRM defaults (no `--verilator-compat`) interp 243 and native 255 pass: the 25-29
losses against the Verilator-compat baseline are the `t_tri_*` / strength / timing goldens that are Verilator's
two-state results (for example `t_tri_pullup` expects 1 from a pulled-up Z the harness reads as a bit).
