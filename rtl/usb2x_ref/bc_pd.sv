// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// Portable device charger detection (Battery Charging 1.2, Figure 3-15 Good Battery Algorithm): the RTL twin of the Rust `BcDevice`
// (crates/usb/src/bc.rs). One tick = 1 ms (TICK_PS = 1_000_000_000). The analog comparators are digital inputs "defined here":
// dp_low = D+ below VLGC, dm_above / dp_above = D- / D+ above VDAT_REF.
//   a (bench -> RTL): [0] vbus (VOTG_SESS_VLD) [1] dp_low [2] dm_above [3] dp_above [4] configured [5] bus idle [6] restart
//   b (RTL -> bench): [0] IDP_SRC + RDM_DWN (DCD) [1] VDP_SRC + IDM_SINK [2] VDM_SRC + IDP_SINK [3] D+ pull-up (connect) [4] declare pulse
//                     [6:5] port type (1 SDP, 2 CDP, 3 DCP) [8:7] current (0 ISUSP, 1 unit load, 2 configured) [9] D- sample [10] D+ sample
// fault: 1 contact debounce 5 ms (BC-1), 2 DCD timeout 100 ms (BC-2), 3 D- checked after 20 ms (BC-3), 4 D+ checked after 20 ms (BC-4),
//        5 VDP_SRC stays on in Secondary Detection (BC-8), 6 a DCP loses D+ before the connect (BC-9), 7 a CDP is declared a DCP (BC-10),
//        8 detection restarts after 100 ms (BC-11), 9 Secondary Detection also for an SDP (BC-12), 10 connect after 1.2 s (USB-C1),
//        11 configured current before the host configured (USB-C5), 12 unit load from VBUS valid (USB-C3), 13 no drop to suspend current (USB-C6).
`timescale 1ps/1ps

module bc_pd #(
  parameter int TICK_PS = 1000000000
) (
  input  logic        clk,
  input  logic        rst,
  input  logic [31:0] a,
  output logic [31:0] b,
  input  logic [3:0]  fault
);
  localparam logic [2:0] OFF = 3'd0, DCD = 3'd1, PRIM = 3'd2, SEC = 3'd3, DECIDE = 3'd4, CONNECT = 3'd5, UP = 3'd6, WAIT = 3'd7;

  wire vbus = a[0];
  wire dp_low = a[1];
  wire dm_above = a[2];
  wire dp_above = a[3];
  wire configured = a[4];
  wire idle = a[5];
  wire restart = a[6];

  logic [2:0] st;
  int cnt, low, since_vbus, susp_cnt;
  logic [1:0] kind;
  logic primary_hi, prev_restart;

  logic [2:0] n_st;
  int n_cnt, n_low, n_susp_cnt;
  logic [1:0] n_kind;
  logic n_primary_hi;
  logic o_dcd, o_vdp, o_vdm, o_pull, o_decl_v, o_sdm, o_sdp;
  logic [1:0] o_decl, o_draw;
  int n_since;
  int dbnc, tmo;

  always_comb begin
    n_since = vbus ? since_vbus + 1 : 0;
    dbnc = (fault == 4'd1) ? 5 : 12;
    tmo = (fault == 4'd2) ? 100 : 600;
    n_st = st; n_cnt = cnt; n_low = low; n_susp_cnt = susp_cnt; n_kind = kind; n_primary_hi = primary_hi;
    o_dcd = 1'b0; o_vdp = 1'b0; o_vdm = 1'b0; o_pull = 1'b0; o_decl_v = 1'b0; o_decl = 2'd0; o_draw = 2'd0; o_sdm = 1'b0; o_sdp = 1'b0;
    // Moore outputs
    case (st)
      DCD: o_dcd = 1'b1;
      PRIM: o_vdp = 1'b1;
      SEC: begin o_vdm = 1'b1; o_vdp = (fault == 4'd5); end
      DECIDE, CONNECT, UP: o_vdp = (kind == 2'd3) && (fault != 4'd6);
      default: ;
    endcase
    o_pull = (st == UP);
    if (st == UP && idle && susp_cnt > 2 && fault != 4'd13) o_draw = 2'd0;
    else if (st == UP && configured) o_draw = 2'd2;
    else if (st == UP && fault == 4'd11) o_draw = 2'd2;
    else if (st == UP) o_draw = 2'd1;
    else if ((st == DCD || st == PRIM || st == SEC || st == CONNECT || st == DECIDE) && fault == 4'd12) o_draw = 2'd1;
    // next state
    case (st)
      OFF: if (vbus) begin n_st = DCD; n_cnt = 0; n_low = 0; end
      DCD: begin
        n_cnt = cnt + 1;
        n_low = dp_low ? low + 1 : 0;
        if (n_low >= dbnc || n_cnt >= tmo) begin n_st = PRIM; n_cnt = 0; end
      end
      PRIM: begin
        n_cnt = cnt + 1;
        if (n_cnt >= ((fault == 4'd3) ? 20 : 45)) begin
          o_sdm = 1'b1;
          n_primary_hi = dm_above;
          n_cnt = 0;
          n_st = (dm_above || fault == 4'd9) ? SEC : DECIDE;
          if (!dm_above) n_kind = 2'd1;
        end
      end
      SEC: begin
        n_cnt = cnt + 1;
        if (n_cnt >= ((fault == 4'd4) ? 20 : 45)) begin
          o_sdp = 1'b1;
          n_kind = dp_above ? 2'd3 : 2'd2;
          if (!primary_hi) n_kind = 2'd1;
          n_cnt = 0;
          n_st = DECIDE;
        end
      end
      DECIDE: begin
        o_decl_v = 1'b1;
        o_decl = (fault == 4'd7 && kind == 2'd2) ? 2'd3 : kind;
        n_cnt = 0;
        n_st = CONNECT;
      end
      CONNECT: begin
        n_cnt = cnt + 1;
        if ((fault == 4'd10) ? (n_since >= 1200 && 1'b1) : (n_cnt >= 3)) begin n_st = UP; n_susp_cnt = 0; end
        else if (fault == 4'd10) n_cnt = cnt + 1;
      end
      UP: begin
        n_susp_cnt = idle ? susp_cnt + 1 : 0;
        if (restart && !prev_restart) begin n_st = WAIT; n_cnt = 0; end
      end
      WAIT: begin
        n_cnt = cnt + 1;
        if (n_cnt >= ((fault == 4'd8) ? 100 : 210)) begin n_st = DCD; n_cnt = 0; n_low = 0; end
      end
      default: ;
    endcase
    if (!vbus) n_st = OFF;
  end

  always_ff @(posedge clk) begin
    if (rst) begin
      st <= OFF; cnt <= 0; low <= 0; since_vbus <= 0; susp_cnt <= 0; kind <= 2'd0; primary_hi <= 1'b0; prev_restart <= 1'b0;
      b <= 32'd0;
    end else begin
      st <= n_st; cnt <= n_cnt; low <= n_low; since_vbus <= n_since; susp_cnt <= n_susp_cnt; kind <= n_kind;
      primary_hi <= n_primary_hi; prev_restart <= restart;
      b <= {22'd0, o_sdp, o_sdm, o_draw, o_decl, o_decl_v, o_pull, o_vdm, o_vdp, o_dcd};
    end
  end
endmodule
