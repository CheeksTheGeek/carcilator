# v9-nvp: NVDLA blocker 2 is a missing time-0 negedge on a constant-tied async clear; hello, gnet, conv, relu and pool pass with it

Lane v9-nvp (branch `lane/v9-nvp`, main v114 + the v9-nvz z-vs-x fix). CPUs 0-7,16-23, scratch `/mnt/ssd/carc-lanes/v9-nvp`.
**NVDLA harness builds used: 2 of 2** (build 1: 9167 s, probes; build 2: 8138 s, `--x-initial-edge`, 18.5 GB peak each).
Four-state LRM default throughout (`RTLMETER_COMPAT=0`), `axi_memory.v` initialised (`+nvx_fix` of v9-nvx, now hard-wired).

## 1. Result in one table

| test | ours (wall) | Verilator (wall) | cycles ours / Verilator | iterations | memory post-hook |
|---|---|---|---|---|---|
| hello | 3.6 s | 3.1 s | 2401 / 2400 | 1 / 1 | ok |
| gnet | 335.5 s | 64.6 s | 48410 / 48409 | 1 / 1 | ok |
| conv | 42.1 s | 73.3 s | 68673 / 68672 | 9 / 9 | ok |
| relu | 46.5 s | 81.8 s | 80941 / 80940 | 34 / 34 | ok |
| pool | 52.8 s | 82.0 s | 81725 / 81724 | 28 / 28 | ok |

(The harness counts one cycle more than Verilator's own counter; the same offset as every other design.) The only
stdout differences from Verilator are three `MSEQ: ERROR: Unsupported command in master sequencer.` lines at time 0
(`csb_master_seq.v:253-255`, `default:` of a `case(cs)` that runs at time 0 with `cs` still x and `reset` high;
`--x-initial-edge` fires every always block once) and `$readmem` range warnings in conv. gnet is 5x slower than the
other tests per cycle (0.14 kcycles/s against 1.5-1.7): not investigated here.

## 2. The mechanism (build 1 probes + a standalone reduction)

Build 1 carried `$display` probes on every declared signal of `NV_NVDLA_pdp` (rdma, core, wdma, nan), `NV_NVDLA_MCIF_write`,
`NV_NVDLA_MCIF_read` and `NV_NVDLA_glb` (7042 signals, `%b` so x/z show, every change for 3000 cycles after the first AXI read,
full snapshots at +3000 and +20000; generator `gen_probe.py`, analyser `analyze.py`, kept in scratch). What they show:

* The hello test does not use the PDP at all: the client is **SDP** (`sdp2mcif_rd_req_*`, `sdp2mcif_wr_req_*`). The PDP never
  moves; its X control signals in the snapshot are the idle state of unreset data registers, not a stall.
* 64 reads go out (`80200000`..`80200fc0`, one per cycle). The first read response arrives and pops the first read-context
  entry correctly; **the second pop returns `xxxxxxx`** (`NV_NVDLA_MCIF_read.u_cq`, `cq_rd1_pd`), which makes `last_odd`,
  `cq_rd1_prdy`, `dma1_vld` and `mcif2sdp_rd_rsp_valid` X at window cycle 98-101. The SDP never gets its data, so its write
  command (`sdp2mcif_wr_req`, seen at window cycle 39, `bpt1.in_cmd_vld`) waits for write data forever
  (`src_cmd1_camp_vld = vld & (dfifo1_wr_count > beats)` is 0) and the master sequencer never sees `dla_intr`.
* The context queue is a linked list in a RAM: the second pop reads the next-pointer from `adr_ram` (`nv_ram_rwst_256x8`) and the
  data from `ram` (`nv_ram_rws_256x7`). `array[0]` of `adr_ram` held 1 (the link) but its `dout` stayed x for good, and in the
  reduction (`NV_NVDLA_MCIF_READ_cq` alone under a 40-line testbench, same stimulus as recorded) the RAM was **never written**:
  `we_lat` stayed 0 while `we` was 1.

Why the RAM never writes (`nv_ram_rwst_256x8.v:147-149`, `nv_ram_rws_256x7.v` alike, so every `nv_ram_*` of NVDLA):

```
NV_BLKBOX_SRC0_X testInst_mbist_ramaccess_rst_ (.Y(pre_mbist_ramaccess_rst_));      // assign Y = 1'b0
AN2D4PO4 UJ_DFTQUALIFIER_mbist_ramaccess_rst_ (.Z(mbist_ramaccess_rst_), .A1(pre_...), .A2(DFT_clamp)); // assign Z = A1 & A2
```

`mbist_ramaccess_rst_` is the constant 0. In `nv_ram_*_logic.v` it is the async clear (`CDN`/`clr_`) of two flops,
`mbist_en_flop` (`p_SDFCNQD1PO4`) and `debug_mode_synchronizer` (`sync2d_c_pp`), and the enable `E` of the clock gate
`CLK_GATE_clk` (`CKLNQD12PO4`: `always @(negedge CP) qd <= TE | E; assign Q = CP & qd;`). With `E` = 0 that clock never pulses, so
the flops are cleared **only by the negedge of their async clear at time 0** (a posedge of `CP` would also clear them, but it
never comes). Without the edge `mbist_en_r` and `debug_mode_sync` stay x; `UJ_clk_gate_core.qd <= TE | E` with
`TE = ... | mbist_en_r | debug_mode_sync | scan_en` stays x, so the RAM clock `gated_clk_core` is x at every posedge,
`we_lat`/`weclk` never go high, no word is ever written and every read returns x. The case muxes of the wrapper
(`case(muxed_we_w0_S) ... default: {tick_x_or_0}`) turn the x selects into **0**, not x, because the harness defines
`SYNTHESIS` (`simulate_x_tick.vh:20`, `tick_x_or_0 = 1'b0`): that is why nothing is X until the first RAM *read*.
The only X that survives is the RAM output (`RD = output_valid ? dout : 8'bx`, `dout` from an array that was never written).

Side by side on the same `cq` reducer (clk starts at 1, as `tb_top`): iverilog `mbist_en_r=0 dbg=0` at t=5, array written, no X;
Carcilator interpreter and native `mbist_en_r=x dbg=x` forever, `we_lat=0`, X at the second pop.

## 3. LRM verdict: a race the LRM leaves open, not a genuine unreset X, not testbench-fixable

* IEEE 1800-2023 6.6 (line 6126 of the text): the default initialisation value of a net is z.
* 4.9.1: a continuous assignment is evaluated at time zero to propagate constant values, so `mbist_ramaccess_rst_` goes z -> 0 as an
  update event.
* 9.4.2 Table 9-2: z -> 0 and x -> 0 are a **negedge**.
* 4.7 / 9.2: whether the `always @(posedge CP or negedge CDN)` of the flop is already parked on its event control when that update runs
  is not ordered by the LRM (processes and time-0 events interleave nondeterministically).

So both outcomes are LRM-legal. Event-driven simulators arm the always blocks first: iverilog delivers the edge for the gate-instance
shape (`tests/sv/tied_async_reset_time0_edge.sv`: `q=0`), but not for a plain `assign rst_n2 = 1'b0;` (`q2=x`): the choice is
shape-dependent even there. Carcilator's documented rule ("a net only constants drive is its initial value, no edge",
`docs/divergences.md`, "Edges the time-0 settle makes") picks the other side for both shapes, in the interpreter and in native
(`x/x`). The design was written for an event-driven simulator (VCS, `x_or_0` ticks); **Verilator is two-state**: the flops start at 0
and the RAM works, so RTLMeter never needed the edge. The testbench cannot legitimately fix it: the tie-offs are inside the design's
RAM wrappers, not in `tb_top`/`axi_memory`. (`+nvx_fix`, the `axi_memory` initialisation, remains a legitimate testbench fix: LRM 6.8, those
are testbench variables.)

## 4. The switch that is already there, and what was changed

* `--x-initial-edge` (Verilator's own switch for exactly this, "trigger an edge on an X to 0/1 transition at time 0") makes the reducer
  (`tests/sv/tied_async_reset_time0_edge.sv`) print `q=0 q2=0` in the interpreter and in native, makes the `cq` reducer match iverilog line for line in both
  engines, and is what build 2 used.
* **Harness** (`tools/bench/rtlmeter_carc.py`): `x_initial_edge(cfg)`, on for `NVDLA:*` (same per-design-switch pattern as
  `--legacy-change-init` for OpenPiton and `--comb-nba-blocking` for BlackParrot), `X_INITIAL_EDGE=none|all|nvdla`.
  **Testbench copy** `tools/bench/v9/NVDLA_axi_memory.v` (the `axi_memory.v` response outputs initialised) wired in
  `tools/bench/v9/sweep.py` through `FILE_SUBST`.
* Reducer `crates/carc-codegen-native/tests/sv/tied_async_reset_time0_edge.sv` (not wired into `xspec.rs`: there is no code fix for it
  to be red against; with the switch: interpreter == native == 0/0, default x/x).

## 5. What is not done, and the narrow fix to make instead of a switch

I did not change the generator or the runtime: the rule is a documented divergence, spread over the interpreter, the native
trigger samplers (`stat.rs` 12339-12427, `sparse.rs`, `evalsplit.rs`, one `xie` flag per round) and the kernel (`fire_initial_edges`),
and a four-state default change cannot be validated here (no regressions in a lane). The switch fires **every** sensitivity once
(`posedge clk` bodies run once at time 0), which is why the `MSEQ: ERROR` lines appear.

Proposed rule for the integrator, in the LRM-default four-state mode only (not `--two-state`, not `--verilator-compat`): *an edge
term of a process that is armed at time 0, whose net is driven only by constants, sees the pre-settle value z and therefore the
constant as an edge of Table 9-2*. That is the iverilog/VCS behaviour for the gate-instance shape, touches only terms on
constant-only nets (the generator already has `equal_const_nets`, `stat.rs:15379`), needs the first-round flag per term instead
of the global `xie`, and must be applied in the interpreter's time-0 arming as well, or `CARC_XB_CHECK` diverges. Risk: any design
with a clock or reset tied to a constant (`posedge` of a net tied to 1) gets one time-0 edge in the default mode; sweep OpenTitan,
BlackParrot and OpenPiton before landing. Until then the harness switch above gives NVDLA its five passing tests.

## 6. Other findings

* The `--x-initial-edge` run prints three time-0 `MSEQ: ERROR` lines (section 1); harmless, and gone with the narrow rule.
* The v9-nvz z-vs-x fix is in this branch and was exercised by both builds; it did not change blocker 2 (as predicted in v9-nvz section 4).
* Probe cost: 7042 hierarchical signals in one `always` block cost about +10 % build time (build 1 9167 s against 8138 s for build 2
  without probes) and 570 extra dynamic units (602 of 703685 in build 1, 32 in build 2).
