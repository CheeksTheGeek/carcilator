// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// OTG 2.0 B-device controller (SRP, HNP, ADP probing): the RTL twin of the Rust `OtgDevice` (crates/usb/src/otg_sim.rs). One tick = 100 us
// (TICK_PS = 100000000). The bench plays the A-device and the bus. Interface "defined here":
//   a (bench -> RTL): [0] vbus (VOTG_SESS_VLD) [1] SE0 [2] D+ high (the A-device's pull-up) [3] bus idle [4] b_hnp_enable [5] SRP request
//                     [6] host-role request [7] never connect (empty port) [31:16] VBUS capacitance in nF (the ADP measurement)
//   b (RTL -> bench): [0] D+ pull-up [1] ADP probe [2] SRP failed [3] bus reset (as host) [4] data-line sample [5] HNP failed [6] connected
// fault: 1 SRP without the initial conditions (OTG-1), 2 SRP pulse of 12 ms (OTG-2), 3 SRP declared failed after 4.5 s (OTG-3),
//        4 connect 1.2 s after VBUS valid (OTG-4), 5 HNP request after 2 ms of idle (OTG-8), 6 HNP request after 200 ms (OTG-8),
//        7 data line sampled at once (OTG-11), 8 bus reset 200 ms after the A-device pull-up (OTG-12), 9 HNP declared failed after 100 ms
//        (OTG-14), 10 ADP probes every 1.7 s (OTG-15), 11 SRP on an ADP change of 150 nF (OTG-16), 12 no SRP on an ADP change (OTG-16).
`timescale 1ps/1ps

module otg_b #(
  parameter int TICK_PS = 100000000
) (
  input  logic        clk,
  input  logic        rst,
  input  logic [31:0] a,
  output logic [31:0] b,
  input  logic [3:0]  fault
);
  localparam logic [3:0] IDLE = 4'd0, PULSE = 4'd1, SRPWAIT = 4'd2, SVLD = 4'd3, PERIPH = 4'd4, HNPOFF = 4'd5, RSTWAIT = 4'd6,
                         RST = 4'd7, HOST = 4'd8, BACK = 4'd9;

  wire vbus = a[0];
  wire se0 = a[1];
  wire dp_high = a[2];
  wire idle = a[3];
  wire hnp_en = a[4];
  wire req_srp = a[5];
  wire req_host = a[6];
  wire no_connect = a[7];
  wire [15:0] cap = a[31:16];

  logic [3:0] st;
  int cnt, ssend, se0c, adp_cnt, hnp_idle;
  logic [15:0] c0, c1, c2;
  int ncaps;
  logic probe_pending, adp_req;

  logic [3:0] n_st;
  int n_cnt, n_ssend, n_se0c, n_adp_cnt, n_hnp_idle, n_ncaps;
  logic [15:0] n_c0, n_c1, n_c2;
  logic n_probe_pending, n_adp_req;
  logic o_bpull, o_probe, o_fail, o_breset, o_sample, o_hfail, o_conn;
  int d, thr, at;

  always_comb begin
    n_st = st; n_cnt = cnt; n_adp_cnt = adp_cnt; n_hnp_idle = hnp_idle; n_ncaps = ncaps;
    n_c0 = c0; n_c1 = c1; n_c2 = c2; n_probe_pending = probe_pending; n_adp_req = adp_req;
    n_ssend = vbus ? 0 : ssend + 1;
    n_se0c = se0 ? se0c + 1 : 0;
    o_probe = 1'b0; o_fail = 1'b0; o_sample = 1'b0; o_hfail = 1'b0;
    d = 0; thr = 0; at = 0;
    // Moore outputs
    o_conn = (st == PERIPH) || (st == HNPOFF) || (st == RSTWAIT) || (st == RST) || (st == HOST) || (st == BACK);
    o_bpull = (st == PULSE) || (st == PERIPH) || (st == BACK);
    o_breset = (st == RST);
    if (st == BACK && cnt < 5) o_bpull = 1'b0;
    case (st)
      IDLE: begin
        if (vbus) begin
          n_st = SVLD; n_cnt = 0;
        end else begin
          n_adp_cnt = adp_cnt + 1;
          if (probe_pending) begin
            n_probe_pending = 1'b0;
            n_c2 = c1; n_c1 = c0; n_c0 = cap;
            n_ncaps = (ncaps < 3) ? ncaps + 1 : 3;
            if (ncaps + 1 >= 3) begin
              d = (cap > c1) ? int'(cap) - int'(c1) : int'(c1) - int'(cap);
              thr = (fault == 4'd11) ? 100 : 500;
              if (d > thr && fault != 4'd12) n_adp_req = 1'b1;
            end
          end
          if (n_adp_cnt >= ((fault == 4'd10) ? 17000 : 20000)) begin
            n_adp_cnt = 0; o_probe = 1'b1; n_probe_pending = 1'b1;
          end
          if ((req_srp || n_adp_req) && (fault == 4'd1 || (n_ssend >= 15500 && n_se0c >= 10500))) begin
            n_st = PULSE; n_cnt = 0; n_adp_req = 1'b0;
          end
        end
      end
      PULSE: begin
        n_cnt = cnt + 1;
        if (n_cnt >= ((fault == 4'd2) ? 120 : 70)) begin n_st = SRPWAIT; n_cnt = 0; end
      end
      SRPWAIT: begin
        n_cnt = cnt + 1;
        if (vbus) begin n_st = SVLD; n_cnt = 0; end
        else if (n_cnt >= ((fault == 4'd3) ? 45000 : 55000)) begin o_fail = 1'b1; n_st = IDLE; n_cnt = 0; end
      end
      SVLD: begin
        n_cnt = cnt + 1;
        if (!vbus) n_st = IDLE;
        else if (!no_connect && n_cnt >= ((fault == 4'd4) ? 12000 : 50)) begin n_st = PERIPH; n_cnt = 0; end
      end
      PERIPH: begin
        if (!vbus) n_st = IDLE;
        else begin
          n_hnp_idle = (hnp_en && idle && req_host) ? hnp_idle + 1 : 0;
          at = (fault == 4'd5) ? 20 : (fault == 4'd6) ? 2000 : 100;
          if (n_hnp_idle >= at) begin n_st = HNPOFF; n_cnt = 0; n_hnp_idle = 0; end
        end
      end
      HNPOFF: begin
        if (cnt == ((fault == 4'd7) ? 0 : 1)) o_sample = 1'b1;
        n_cnt = cnt + 1;
        if (dp_high && n_cnt >= 2) begin n_st = RSTWAIT; n_cnt = 0; end
        else if (!dp_high && n_cnt >= ((fault == 4'd9) ? 1000 : 1600)) begin o_hfail = 1'b1; n_st = PERIPH; n_cnt = 0; end
      end
      RSTWAIT: begin
        n_cnt = cnt + 1;
        if (n_cnt >= ((fault == 4'd8) ? 2000 : 100)) begin n_st = RST; n_cnt = 0; end
      end
      RST: begin
        n_cnt = cnt + 1;
        if (n_cnt >= 200) begin n_st = HOST; n_cnt = 0; end
      end
      HOST: begin
        n_cnt = cnt + 1;
        if (n_cnt >= 500) begin n_st = BACK; n_cnt = 0; end
      end
      BACK: begin
        n_cnt = cnt + 1;
        if (!dp_high && n_cnt >= 5) begin n_st = PERIPH; n_cnt = 0; end
      end
      default: ;
    endcase
  end

  always_ff @(posedge clk) begin
    if (rst) begin
      st <= IDLE; cnt <= 0; ssend <= 0; se0c <= 0; adp_cnt <= 0; hnp_idle <= 0; ncaps <= 0;
      c0 <= 16'd0; c1 <= 16'd0; c2 <= 16'd0; probe_pending <= 1'b0; adp_req <= 1'b0;
      b <= 32'd0;
    end else begin
      st <= n_st; cnt <= n_cnt; ssend <= n_ssend; se0c <= n_se0c; adp_cnt <= n_adp_cnt; hnp_idle <= n_hnp_idle; ncaps <= n_ncaps;
      c0 <= n_c0; c1 <= n_c1; c2 <= n_c2; probe_pending <= n_probe_pending; adp_req <= n_adp_req;
      b <= {25'd0, o_conn, o_hfail, o_sample, o_breset, o_fail, o_probe, o_bpull};
    end
  end
endmodule
