// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-EXT testbench: the reference source ext_src.sv (ALLM, EMP transport, VRR / FVA) with its ALLM sink and the Rust monitor hdmi2_ext_mon (ExtChecker) on the packet stream
// and the transmitted frame timing. Clock 1 MHz (the pixel clock of the small raster 32 x 20). One build serves every configuration: everything is a plusarg.
//   +SEED=n         every random choice of the source (ALLM_Mode frames, MVRR values, payload epochs); two seeds give different streams
//   +EXT_FAULT=n    the defect of ext_src.sv (table at the end of that file)
//   +EXT_SINK_DELAY=clocks  the sink's reaction time to ALLM_Mode (default 100 clocks)
//   +SCEN=n         0 ALLM + EMP only, 1 VRR, 2 VRR + FVA, 3 M_CONST;  +FRAMES=n  +MR=n (largest MVRR)
//   the sink capabilities the monitor holds the source to (read by the Rust module): +ALLM= +FVA= +VRRMIN= +VRRMAX= +CNMVRR= +CINEMA= +MDELTA= +BPS= +TARGET_PS= +VIC=
// Output: "HDMI E2E PASS [...] counters" / "HDMI E2E FAIL [...]" and "HDMI RULES [...] ids" (printed by the monitor), or a watchdog failure.
`timescale 1ps/1ps

module tb;
  parameter int FAULT_FROM = 12;
  parameter longint WATCH_US = 400000000;

  logic clk = 1'b0;
  always #500000 clk = ~clk;     // 1 MHz
  logic rst_n = 1'b0;
  initial #5000000 rst_n = 1'b1;

  integer sv, fv, dv, scen, mr, frames_n, xv;
  logic [31:0] seed;
  logic [7:0] fault;
  integer sink_delay;
  initial begin
    seed = 32'd0; fault = 8'd0; sink_delay = 100; scen = 1; mr = 200; frames_n = 40;
    if ($value$plusargs("SEED=%d", sv)) seed = sv[31:0];
    if ($value$plusargs("EXT_FAULT=%d", fv)) fault = fv[7:0];
    if ($value$plusargs("EXT_SINK_DELAY=%d", dv)) sink_delay = dv;
    if ($value$plusargs("SCEN=%d", xv)) scen = xv;
    if ($value$plusargs("MR=%d", xv)) mr = xv;
    if ($value$plusargs("FRAMES=%d", xv)) frames_n = xv;
  end

  wire vact, vs, line_tick, pkt_vld, pkt_sop, done, allm_o, ll;
  wire [15:0] l2a;
  wire [7:0] pkt_byte;

  ext_src #(.FAULT_FROM(FAULT_FROM)) src (
    .clk(clk), .rst_n(rst_n), .seed(seed), .fault(fault), .scen(scen), .mr(mr), .frames_n(frames_n), .vact(vact), .vs(vs), .line_tick(line_tick), .l2a(l2a),
    .pkt_vld(pkt_vld), .pkt_sop(pkt_sop), .pkt_byte(pkt_byte), .done(done), .allm_o(allm_o));

  ext_sink_pa snk (.clk(clk), .delay(sink_delay), .pkt_vld(pkt_vld), .pkt_sop(pkt_sop), .pkt_byte(pkt_byte), .ll(ll));

  // let the run continue a little after the source is done so that the sink's reaction to the last HF-VSIF is observed
  logic script_done = 1'b0;
  integer settle = 0;
  always @(posedge clk) begin
    if (done === 1'b1) begin
      settle <= settle + 1;
      if (settle == ((sink_delay > 20000) ? sink_delay + 2000 : 300)) script_done <= 1'b1;
    end
  end

  wire [31:0] viol;
  hdmi2_ext_mon mon (.clk(clk), .vact(vact), .vs(vs), .line_tick(line_tick), .l2a(l2a), .pkt_vld(pkt_vld), .pkt_sop(pkt_sop), .pkt_byte(pkt_byte), .ll(ll), .done(script_done), .viol(viol));

  initial begin
    #(WATCH_US * 1000000);
    $display("HDMI E2E FAIL: watchdog (%0d us) done=%b viol=%0d", WATCH_US, done, viol);
    $finish;
  end
endmodule

// ext_sink with the reaction time as an input (set by +EXT_SINK_DELAY): low-latency mode = ALLM_Mode of the last HF-VSIF after `delay` clocks (HDMI 2.1 10.11: within 1 s)
module ext_sink_pa (
  input  logic        clk,
  input  integer      delay,
  input  logic        pkt_vld,
  input  logic        pkt_sop,
  input  logic [7:0]  pkt_byte,
  output logic        ll
);
  integer bi, cnt;
  logic [7:0] hb0, o1, o2, o3, p5;
  logic mode, pend, tgt;
  initial begin ll = 1'b0; bi = 0; cnt = 0; mode = 1'b0; pend = 1'b0; tgt = 1'b0; end
  always @(posedge clk) begin
    if (pkt_vld) begin
      if (pkt_sop) bi = 0;
      case (bi)
        0: hb0 = pkt_byte;
        4: o1 = pkt_byte;
        5: o2 = pkt_byte;
        6: o3 = pkt_byte;
        8: begin
          p5 = pkt_byte;
          if (hb0 == 8'h81 && o1 == 8'hD8 && o2 == 8'h5D && o3 == 8'hC4 && p5[1] != mode) begin
            mode = p5[1];
            pend = 1'b1; tgt = mode; cnt = 0;
          end
        end
        default: ;
      endcase
      bi = bi + 1;
    end
    if (pend) begin
      cnt = cnt + 1;
      if (cnt >= delay) begin ll <= tgt; pend = 1'b0; end
    end
  end
endmodule
