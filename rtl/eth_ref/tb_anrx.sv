// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-ETH backplane auto-negotiation, resolution / arbitration / next pages (IEEE 802.3-2022 Clause 73): the testbench is the link partner and the line; the reference function under test
// (eth_an_rx.sv) is chosen by KIND: 0 resolution of technology and FEC (ETH-A12, A13: random pairs of technology ability fields and FEC bits, one pair per clock), 1 the arbitration state
// diagram (ETH-A14: a script of the inputs of Figure 73-11 with a 2 us clock: two negotiations, one with next pages, the break_link_timer, the link_fail_inhibit_timer, a nonce match, a
// receive idle, a restart), 2 the transmission of next pages (ETH-A15: 3 message pages, the partner continues for PCONT clocks). The Carcilator monitor eth_anrx_mon compares the outputs with
// the models and judges of crates/eth (`ResolutionJudge`, `ArbJudge`, `NextPageChecker`).
//
//   +FAULT=n  (eth_an_rx.sv) 220 A12  221 A13  222 / 223 A14  224 / 225 / 226 A15      +BREAK_PS +INH_PS (timers)      +NPAGES=n  +D11=n  +PCONT=n  +CYCLES=n
`timescale 1ps/1ps

module tb;
  parameter int KIND = 0;
  parameter longint WATCH_MS = 3000;

  logic clk = 1'b0;
  longint fps;
  initial begin
    fps = (KIND == 1) ? 2000000 : 3200;
    forever #(fps / 2) clk = ~clk;
  end

  logic [7:0] fault;
  integer fv, cycles, d11, pcont, tick_n;
  logic ext_a, ext_b;
  wire ext_done = ext_a | ext_b;
  initial begin
    fault = 8'd0; cycles = 30000; d11 = 0; pcont = 100; tick_n = 0; ext_a = 1'b0; ext_b = 1'b0;
    if ($value$plusargs("FAULT=%d", fv)) fault = fv[7:0];
    if ($value$plusargs("CYCLES=%d", fv)) cycles = fv;
    if ($value$plusargs("D11=%d", fv)) d11 = fv;
    if ($value$plusargs("PCONT=%d", fv)) pcont = fv;
  end
  always @(posedge clk) tick_n <= tick_n + 1;

  reg [63:0] in0;
  wire [63:0] out0;
  reg [31:0] r1, r2, r3;
  function automatic [31:0] xs(input [31:0] x);
    reg [31:0] y;
    begin
      y = x ^ (x << 13);
      y = y ^ (y >> 17);
      y = y ^ (y << 5);
      xs = y;
    end
  endfunction

  // KIND 0: resolution
  wire r_valid; wire [4:0] r_hcd; wire [1:0] r_fec;
  reg [23:0] r_local, r_lp; reg [3:0] r_fl, r_fp;
  eth_an_res res (.clk(clk), .fault(fault), .loc(r_local), .lp(r_lp), .fec_l(r_fl), .fec_p(r_fp), .valid(r_valid), .hcd(r_hcd), .fec(r_fec));
  initial begin r1 = 32'h1234567; r2 = 32'h7654321; r3 = 32'hDEADBEEF; r_local = 0; r_lp = 0; r_fl = 0; r_fp = 0; end
  always @(posedge clk) begin
    r1 = xs(r1); r2 = xs(r2); r3 = xs(r3);
    case (tick_n % 3)
      0: begin r_local <= r1[23:0]; r_lp <= r2[23:0]; end
      1: begin r_local <= r1[23:0] & r3[23:0]; r_lp <= r2[23:0] & xs(r3); end
      default: begin r_local <= r1[23:0] & r3[23:0] & r2[23:0]; r_lp <= r2[23:0] & r1[23:0] & xs(r3); end
    endcase
    r_fl <= r3[3:0] ^ r1[7:4]; r_fp <= r2[11:8] & r1[15:12] | r3[19:16];
  end

  // KIND 1: arbitration
  reg a_ab, a_ack, a_cons, a_nonce, a_fin, a_nprx, a_nptx, a_idle, a_ok, a_rst;
  wire [3:0] a_state;
  eth_an_arb arb (.clk(clk), .fault(fault), .ability_match(a_ab), .acknowledge_match(a_ack), .consistency_match(a_cons), .nonce_match(a_nonce), .ack_finished(a_fin), .np_rx(a_nprx), .np_tx(a_nptx),
                  .an_receive_idle(a_idle), .hcd_link_ok(a_ok), .restart(a_rst), .state(a_state));
  task wt(input longint n);
    begin #(n * fps); end
  endtask
  task clr;
    begin a_ab = 0; a_ack = 0; a_cons = 0; a_nonce = 0; a_fin = 0; a_nprx = 0; a_nptx = 0; a_idle = 0; a_ok = 0; a_rst = 0; end
  endtask
  initial begin
    clr;
    if (KIND == 1) begin
      wt(5);
      // a negotiation to AN GOOD, then the link fails: TRANSMIT DISABLE for break_link_timer
      a_ab = 1; wt(3); a_ack = 1; a_cons = 1; wt(3); a_fin = 1; wt(3); a_ab = 0; a_ack = 0; a_cons = 0; a_fin = 0; wt(10);
      a_ok = 1; wt(20); a_ok = 0; wt(40000);
      // a second negotiation with next pages, the link never comes up: link_fail_inhibit_timer
      a_ab = 1; wt(3); a_ack = 1; a_cons = 1; wt(3); a_nptx = 1; a_fin = 1; wt(3); a_ack = 0; a_cons = 0; a_fin = 0; wt(3);
      a_ab = 1; wt(3); a_ab = 0; a_nptx = 0; a_fin = 1; wt(3); a_fin = 0; wt(300000);
      // a nonce match (the partner is this device): TRANSMIT DISABLE; then a receive idle in ACKNOWLEDGE DETECT; an inconsistent acknowledge
      a_ab = 1; a_nonce = 1; wt(3); a_ab = 0; a_nonce = 0; wt(40000);
      a_ab = 1; wt(3); a_ab = 0; a_idle = 1; wt(3); a_idle = 0; wt(40000);
      a_ab = 1; wt(3); a_ab = 0; a_ack = 1; wt(3); a_ack = 0; wt(40000);
      // a restart in AN GOOD
      a_ab = 1; wt(3); a_ack = 1; a_cons = 1; wt(3); a_fin = 1; wt(3); a_ab = 0; a_ack = 0; a_cons = 0; a_fin = 0; a_ok = 1; wt(20); a_rst = 1; wt(3); a_rst = 0; a_ok = 0; wt(40000);
      ext_a = 1'b1;
    end
  end

  // KIND 2: next pages
  wire [47:0] n_page; wire n_valid;
  reg n_pnp;
  eth_an_np np (.clk(clk), .fault(fault), .base_d11(d11[0]), .partner_np(n_pnp), .page(n_page), .valid(n_valid));
  initial n_pnp = 1'b1;
  always @(posedge clk) begin
    if (tick_n >= pcont) n_pnp <= 1'b0;
    if (KIND == 2 && tick_n >= pcont + 20) ext_b <= 1'b1;
    if (KIND == 0 && tick_n >= cycles) ext_b <= 1'b1;
  end

  always @* begin
    case (KIND)
      0: in0 = {8'd0, r_fp, r_fl, r_lp, r_local};
      1: in0 = {54'd0, a_rst, a_ok, a_idle, a_nptx, a_nprx, a_fin, a_nonce, a_cons, a_ack, a_ab};
      default: in0 = {62'd0, n_pnp, d11[0]};
    endcase
  end
  assign out0 = (KIND == 0) ? {56'd0, r_fec, r_hcd, r_valid} : (KIND == 1) ? {60'd0, a_state} : {15'd0, n_valid, n_page};

  wire [31:0] viol;
  wire done;
  eth_anrx_mon #(.KIND(KIND)) mon (.clk(clk), .in0(in0), .out0(out0), .ext_done(ext_done), .viol(viol), .done(done));

  initial begin
    #(WATCH_MS * 1000000000);
    $display("ETH E2E FAIL: watchdog (%0d ms) viol=%0d", WATCH_MS, viol);
    $finish;
  end
endmodule
