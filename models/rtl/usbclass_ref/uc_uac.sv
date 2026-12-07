// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// USB Audio Class 2.0: a speaker with a clock source (entity 4: sampling frequency control 44.1 / 48 / 96 kHz with GET_RANGE, clock
// validity), a stereo 16-bit stream interface (interface 1, alternate setting 1: isochronous OUT 1 asynchronous data endpoint, isochronous
// IN 2 feedback endpoint) and a feedback value in 16.16 format (4 bytes, per microframe) at high speed or 10.14 format (3 bytes, per
// frame) at full speed (USB 2.0 5.12.4.2). The descriptors are the ROM generated from the Rust model.
// +FAULT: 1 GET_CUR returns another rate than SET_CUR set (UAC-7), 2 GET_RANGE with a wNumSubRanges that does not match its length
// (UAC-6), 3 the feedback is twice the nominal value (UAC-8), 4 the feedback has the wrong number of bytes (UAC-8), 5 the clock
// validity control returns 2 (UAC-6).
// HB 1: the high-bandwidth speaker (high speed): one sampling frequency, 3.072 MHz (GET_RANGE of one subrange), 384 audio frames (1536 bytes) per
// microframe on an endpoint with wMaxPacketSize 0C00h (two transactions of at most 1024 bytes: the host sends MDATA and DATA1, USB 2.0 5.9.2;
// every transaction is a packet for this function, the bytes of both count for the feedback and the statistics).
`timescale 1ps/1ps

module uc_uac #(
  parameter HB = 0
) (
`include "uc_ports.svh"
);
`include "rom/uc_uac_rom.svh"
  localparam VARIANT = HB;
`include "uc_desc.svh"

  assign n_if = 3'd2;
  assign alt_max = 8'b0000_0100;
  assign ep_if_in = 6'b00_01_00;
  assign ep_if_out = 6'b00_00_01;
  assign in_hb = 6'd0;
  assign in_iso = 3'b010;
  assign out_iso = 3'b001;

  logic [31:0] rate;
  logic [3:0]  cl_sel;
  logic [7:0]  cwb [0:3];
  logic [31:0] nrate;
  logic [31:0] rx_bytes, packets;

  wire as_on = (alt_if[3:2] == 2'd1);
  wire [31:0] rate_rep = (fault == 4'd1) ? (rate + 32'd1) : rate;

  // the feedback value: samples per (micro)frame, 16.16 (high speed) or 10.14 (full speed)
  wire [47:0] fb_hs = ({16'd0, rate} << 16) / 48'd8000;
  wire [47:0] fb_fs = ({16'd0, rate} << 14) / 48'd1000;
  wire [31:0] fb_v  = hs ? fb_hs[31:0] : fb_fs[31:0];
  wire [31:0] fb_w  = (fault == 4'd3) ? (fb_v << 1) : fb_v;
  wire [10:0] fb_n  = hs ? ((fault == 4'd4) ? 11'd3 : 11'd4) : ((fault == 4'd4) ? 11'd4 : 11'd3);

  always_comb begin
    in_st = 6'd0; in_len = 33'd0; out_st = 6'd0;
    if (as_on) begin
      out_st[1:0] = 2'd3;
      in_st[3:2] = 2'd3;
      in_len[21:11] = fb_n;
    end
  end
  assign rd_data = fb_w[8 * rd_idx[1:0] +: 8];

  // the sampling frequency range: three fixed rates
  function automatic [7:0] range_byte(input [5:0] i);
    reg [31:0] r;
    reg [2:0] j;
    begin
      range_byte = 8'h00;
      if (HB != 0) begin
        // one subrange: 3.072 MHz, minimum = maximum, resolution 0
        r = 32'd3072000;
        if (i == 6'd0) range_byte = (fault == 4'd2) ? 8'd2 : 8'd1;
        else if (i >= 6'd2 && i < 6'd10) range_byte = r[8 * ((i - 6'd2) % 6'd4) +: 8];
      end else if (i == 6'd0) range_byte = (fault == 4'd2) ? 8'd4 : 8'd3;
      else if (i >= 6'd2 && i < 6'd38) begin
        j = (i - 6'd2) / 6'd12;
        r = (j == 3'd0) ? 32'd44100 : (j == 3'd1) ? 32'd48000 : 32'd96000;
        case ((i - 6'd2) % 6'd12)
          6'd0: range_byte = r[7:0];   6'd1: range_byte = r[15:8];   6'd2: range_byte = r[23:16];  6'd3: range_byte = r[31:24];
          6'd4: range_byte = r[7:0];   6'd5: range_byte = r[15:8];   6'd6: range_byte = r[23:16];  6'd7: range_byte = r[31:24];
          default: range_byte = 8'h00;
        endcase
      end
    end
  endfunction

  always_comb begin
    case (cl_sel)
      4'd1: cls_rdb = rate_rep[8 * cls_rdi[1:0] +: 8];
      4'd2: cls_rdb = range_byte(cls_rdi[5:0]);
      4'd3: cls_rdb = (cls_rdi[0] == 1'b0) ? ((fault == 4'd5) ? 8'd2 : 8'd1) : 8'h00;
      default: cls_rdb = 8'h00;
    endcase
  end

  wire [7:0] ent = s_idx[15:8];
  wire [7:0] cn  = s_val[15:8];

  always @(posedge clk) begin
    if (rst || bus_rst_p) begin
      rate <= (HB != 0) ? 32'd3072000 : 32'd48000; cl_sel <= 4'd0; rx_bytes <= 32'd0; packets <= 32'd0;
      if (rst) begin cls_st <= 2'd0; cls_len <= 12'd0; end
    end else begin
      if (out_commit_p && out_commit_ep == 2'd0) begin rx_bytes <= rx_bytes + {21'd0, out_commit_len}; packets <= packets + 32'd1; end
      if (cw_valid && cw_idx < 11'd4) cwb[cw_idx[1:0]] <= cw_data;
      if (cw_commit_p) begin
        nrate = {cwb[3], cwb[2], cwb[1], cwb[0]};
        // a rate outside the GET_RANGE is a request error (UAC2 5.2.5.1.1): the status stage STALLs
        if ((HB == 0 && (nrate == 32'd44100 || nrate == 32'd48000 || nrate == 32'd96000)) || (HB != 0 && nrate == 32'd3072000)) rate <= nrate;
        else cls_st <= 2'd1;
      end
      if (cls_p) begin
        cls_st <= 2'd1; cls_len <= 12'd0;
        if (s_bm[4:0] == 5'd1 && ent == 8'd4) begin
          case ({s_req, cn})
            {8'h01, 8'd1}: if (s_len == 16'd4 && !s_bm[7]) cls_st <= 2'd2;
            {8'h81, 8'd1}: begin cl_sel <= 4'd1; cls_len <= 12'd4; cls_st <= 2'd3; end
            {8'h82, 8'd1}: begin cl_sel <= 4'd2; cls_len <= (HB != 0) ? 12'd14 : 12'd38; cls_st <= 2'd3; end
            {8'h81, 8'd2}: begin cl_sel <= 4'd3; cls_len <= 12'd1; cls_st <= 2'd3; end
            default: ;
          endcase
        end
      end
    end
  end
endmodule
