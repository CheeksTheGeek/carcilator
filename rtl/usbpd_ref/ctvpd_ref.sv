// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// A Charge-Through VCONN-Powered USB Device (USB Type-C R2.5 4.5.2.2.22 .. 4.5.2.2.25) for the E2E runs: the host-side CC pin presents Rp 3.0 A while the ports are isolated,
// both Charge-Through CC pins are Rd; a Source (SNK.Rp on exactly one Charge-Through pin) seen for tCCDebounce with VBUS is connected through (the Rp of the host port off, the CC
// of the Charge-Through port passed through, the Rd of the other pin off, VBUS connected); when VBUS is gone and the passed CC is open the isolation and the terminations are
// back; without VCONN everything is released for tVPDDisable. The digital interface is that of crates/usbpd/src/ctvpd.rs: `*_cc` is 0 open, 1 Rp 3.0 A, 2 Rd, 3 passed through;
// `c*_snk` is what a Charge-Through pin senses (0 open, 1 .. 3 the Rp level); VBUS in mV. One clock is 333.333 ns, three are a microsecond. Each +fault is one defect that exactly
// one rule of crates/usbpd reports:
//   110 the host CC presents Rd for 1 ms (UPD-X1)   111 a Charge-Through pin is open for 8 ms (UPD-X2)   112 the Source is connected through after 50 ms (UPD-X3)
//   113 VBUS is connected 12 ms after the Rp of the host port went off (UPD-X4)   114 Rp and Rd come back 8 ms after the Source is gone (UPD-X5)
//   115 the ports are released 14 ms after the loss of VCONN (UPD-X6)   116 the host CC is driven again 10 ms after the release (UPD-X6)   117 the connection through after 250 ms (UPD-X3)
`timescale 1ps/1ps

module ctvpd_ref (
  input  wire        clk,
  input  wire [7:0]  fault,
  input  wire [1:0]  c1_snk,
  input  wire [1:0]  c2_snk,
  input  wire [15:0] ct_vbus,
  input  wire        vconn,
  output reg  [1:0]  h_cc,
  output reg  [1:0]  c1_cc,
  output reg  [1:0]  c2_cc,
  output reg         vbus_pass
);
  localparam [2:0] S_U = 0, S_W = 1, S_A = 2, S_D = 3, S_G = 4;
  reg [2:0]  st;
  integer    t3, now, since, key_since, a_t, g_since, d_t, rel_t;
  reg        passed_pin;
  reg [2:0]  key;
  reg        a_h, a_c, a_o, a_v, gone, d_rel, d_back;
  wire       rp1 = (c1_snk != 0), rp2 = (c2_snk != 0);
  wire       one_rp = rp1 ^ rp2;
  wire       none = !rp1 && !rp2;

  initial begin
    st = S_U; t3 = 0; now = 0; since = 0; key_since = 0; a_t = 0; g_since = 0; d_t = 0; rel_t = 0; passed_pin = 0; key = 7;
    a_h = 0; a_c = 0; a_o = 0; a_v = 0; gone = 0; d_rel = 0; d_back = 0;
    h_cc = 1; c1_cc = 2; c2_cc = 2; vbus_pass = 0;
  end

  always @(posedge clk) begin
    t3 = t3 + 1;
    if (t3 == 3) begin t3 = 0; now = now + 1; end
    if (!vconn && st != S_D && st != S_G) begin st = S_D; d_t = now; d_rel = 0; d_back = 0; end
    case (st)
      S_U: begin
        if (one_rp) begin st = S_W; passed_pin = rp2; key_since = now; key = 3'd1 + passed_pin; end
      end
      S_W: begin
        if (none) begin
          if (key != 3'd0) begin key = 3'd0; key_since = now; end
          if (now - key_since >= 15000) st = S_U;
        end else if (one_rp) begin
          if (key != 3'd1 + (rp2 ? 1 : 0)) begin key = 3'd1 + (rp2 ? 1 : 0); key_since = now; passed_pin = rp2; end
          if (now - key_since >= ((fault == 8'd112) ? 50000 : (fault == 8'd117) ? 250000 : 150000) && ct_vbus >= 4000) begin
            st = S_A; a_t = now; a_h = 0; a_c = 0; a_o = 0; a_v = 0; gone = 0;
          end
        end else key = 7;
      end
      S_A: begin
        // the steps: the Rp of the host port off, the CC passed through, the Rd of the other pin off, VBUS connected
        if (!a_h && now >= a_t) begin a_h = 1; h_cc = 0; end
        if (a_h && !a_c && now >= a_t + 1000) begin a_c = 1; h_cc = 3; if (passed_pin) c2_cc = 3; else c1_cc = 3; end
        if (a_c && !a_o && now >= a_t + 2000) begin a_o = 1; if (passed_pin) c1_cc = 0; else c2_cc = 0; end
        if (a_o && !a_v && now >= a_t + ((fault == 8'd113) ? 13000 : 3000)) begin a_v = 1; vbus_pass = 1; end
        // the Source is gone: VBUS below vSinkDisconnect and the passed CC open
        if (a_v && ct_vbus < 3670 && (passed_pin ? !rp2 : !rp1)) begin
          if (!gone) begin gone = 1; g_since = now; end
          if (now - g_since >= ((fault == 8'd114) ? 8000 : 1000)) begin
            st = S_U; h_cc = 1; c1_cc = 2; c2_cc = 2; vbus_pass = 0; key = 7;
          end
        end else gone = 0;
      end
      S_D: begin
        // released within tVPDDetach (14 ms with fault 115), driven again after tVPDDisable
        if (!d_rel && now >= d_t + ((fault == 8'd115) ? 14000 : 1000)) begin d_rel = 1; h_cc = 0; c1_cc = 0; c2_cc = 0; vbus_pass = 0; rel_t = now; end
        if (d_rel && fault == 8'd116 && !d_back && now >= rel_t + 10000) begin d_back = 1; h_cc = 1; end
        if (d_rel && now >= rel_t + 30000) st = S_G;
      end
      default: begin end
    endcase
    // defects of the isolated state: a pin that is not Rd for 8 ms, the host CC presenting Rd for 1 ms
    if (fault == 8'd110 && (st == S_U) && now >= 100000 && now < 101000) h_cc = 2; else if (fault == 8'd110 && st == S_U && h_cc == 2) h_cc = 1;
    if (fault == 8'd111 && (st == S_U) && now >= 100000 && now < 108000) c2_cc = 0; else if (fault == 8'd111 && st == S_U && c2_cc == 0) c2_cc = 2;
  end
endmodule
