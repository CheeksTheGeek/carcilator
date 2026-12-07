// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-ONFI testbench: SystemVerilog reference host (onfi_host_ref.sv) -> ONFI bus <- the Rust target model (onfi_nand) + the Rust
// checker (onfi_mon).
//   +FAULT=n            host-side fault (see onfi_host_ref.sv), the checker must report exactly the named rule
//   +ONFI_DEV_FAULT=x   device-side fault (twb trea trhz tchz tfeat trst trloh tdqsd tdqsre tdqsck tdqsq tqh tdqshz), see crates/onfi-carc/src/nand.rs
//   +ONFI_SEED=n +ONFI_N=n
// Output: "ONFI E2E PASS" or "ONFI E2E FAIL ...".
`timescale 1ps/1ps

module tb;
  parameter int MODE = 0;
  parameter int N = 6;
  parameter longint WATCH_US = 400000;
  parameter int IFACE = 0;          // 0 SDR, 1 NV-DDR, 2 NV-DDR2, 3 NV-DDR3 (VccQ 1.2 V power-up)
  parameter longint NV_PER = 0;     // NV-DDR host clock period, ps (0: the mode's tCK(avg)); the checker is told the same period
  parameter int WAKE_HALF = 500;    // half period of the wake clock, ps (modes with a DQS edge spacing below 1 ns need a faster one)

  parameter int WAKE_FAST = 0;      // half period of the wake clock during a NV-DDR2/3 data output burst, ps (0: WAKE_HALF)

  logic wake = 1'b0;
  wire burst;
  // wake clock: the target's output timers run at most one wake period late. The DQ valid window of a fast NV-DDR3 mode (modes 18..22:
  // half a period minus tDQSQ = 0.25 ns, as little as 27 ps) is shorter than a slow wake period, then the target's "valid" and "unknown
  // again" updates would land in one evaluation and the valid data would never be seen on the bus: the clock is fast during a burst only.
  always begin
    if (burst === 1'b1 && WAKE_FAST > 0) #(WAKE_FAST) wake = ~wake;
    else #(WAKE_HALF) wake = ~wake;
  end

  // exact wake: the target and the monitor say when they next need an evaluation (`wake_at`, ps); `kick` changes at exactly that time, so the
  // host edges and the target's outputs need not sit on the wake grid above (a request in the past or 0 is ignored)
  wire [63:0] t_wk, m_wk;
  logic [31:0] t_kick = 32'd0, m_kick = 32'd0;
  integer t_kn = 0, m_kn = 0;
  always @(t_wk) if (t_wk > $time) begin t_kn = t_kn + 1; t_kick <= #(t_wk - $time) t_kn; end
  always @(m_wk) if (m_wk > $time) begin m_kn = m_kn + 1; m_kick <= #(m_wk - $time) m_kn; end

  wire ce_n, cle, ale, we_n, re_n, wp_n;
  wire [7:0] h_dq, d_dq;
  wire h_oe, d_oe, d_dqs, d_dqs_oe, rb_n;
  wire h_dqs, h_dqs_oe;
  wire done, fail;
  wire [31:0] viol;

  logic [7:0] fault;
  integer fv, seed;
  initial begin
    fault = 8'd0;
    if ($value$plusargs("FAULT=%d", fv)) fault = fv[7:0];
    seed = 1;
    if ($value$plusargs("ONFI_SEED=%d", fv)) seed = fv;
  end

  // the resolved bus: the host's drive, else the target's (with its unknown bits), else floating (X)
  wire [7:0] dq_n;
  genvar gi;
  generate
    for (gi = 0; gi < 8; gi = gi + 1) begin : g_dq
      assign dq_n[gi] = h_oe ? h_dq[gi] : (d_oe ? d_dq[gi] : 1'bx);
    end
  endgenerate
  wire [7:0] dq = dq_n;
  // the DQS line: the host's drive, else the target's, else floating (X)
  wire dqs_bus = h_dqs_oe ? h_dqs : (d_dqs_oe ? d_dqs : 1'bx);

  onfi_host #(.MODE(MODE), .N(N), .SEED(1), .START_PS(2000000), .IFACE(IFACE), .NV_PER(NV_PER))
    host (.ce_n(ce_n), .cle(cle), .ale(ale), .we_n(we_n), .re_n(re_n), .wp_n(wp_n), .dq_o(h_dq), .dq_oe(h_oe),
          .dq_i(dq), .dqs_o(h_dqs), .dqs_oe(h_dqs_oe), .dqs_i(dqs_bus), .rb_n(rb_n), .fault(fault), .seed_i(seed[31:0]), .done(done), .fail(fail), .burst(burst));

  onfi_nand #(.WAKE_PS(2 * WAKE_HALF), .FAULT_PS(5000), .VCCQ_1V2(IFACE == 3 ? 1 : 0), .HOST_PERIOD_PS(NV_PER))
    tgt (.wake(wake), .kick(t_kick), .wake_at(t_wk), .ce_n(ce_n), .cle(cle), .ale(ale), .we_n(we_n), .re_n(re_n), .wp_n(wp_n), .dq(dq), .dqs(dqs_bus),
          .h_dq_oe(h_oe), .h_dqs_oe(h_dqs_oe), .dq_o(d_dq), .dq_oe(d_oe), .dqs_o(d_dqs), .dqs_oe(d_dqs_oe), .rb_n(rb_n));

  // the monitor sees the target's X mask through the bus: bits of dq that are X while the target drives
  wire [7:0] xm;
  generate
    for (gi = 0; gi < 8; gi = gi + 1) begin : g_xm
      assign xm[gi] = (dq[gi] === 1'bx) ? 1'b1 : 1'b0;
    end
  endgenerate

  onfi_mon #(.WAKE_PS(2 * WAKE_HALF), .VCCQ_1V2(IFACE == 3 ? 1 : 0), .HOST_PERIOD_PS(NV_PER))
    mon (.wake(wake), .kick(m_kick), .wake_at(m_wk), .ce_n(ce_n), .cle(cle), .ale(ale), .we_n(we_n), .re_n(re_n), .wp_n(wp_n), .dq(dq), .dqs(dqs_bus),
         .h_dq_oe(h_oe), .h_dqs_oe(h_dqs_oe), .d_dq_oe(d_oe), .d_dq_x(xm), .d_dqs_oe(d_dqs_oe), .d_rb_n(rb_n), .viol(viol));

  initial begin
    #(WATCH_US * 1000000);
    $display("ONFI E2E FAIL: watchdog (%0d us) done=%b viol=%0d", WATCH_US, done, viol);
    $finish;
  end

  always @(posedge done) begin
    #2000000;
    if (!fail && viol == 0) $display("ONFI E2E PASS");
    else $display("ONFI E2E FAIL: scoreboard fail=%b checker violations=%0d", fail, viol);
    $finish;
  end
endmodule
