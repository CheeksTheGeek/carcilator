// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// USB Video Class 1.1: a camera with one uncompressed YUY2 format and one 32 x 16 frame (1024 bytes), probe / commit control on the
// VideoStreaming interface (34 bytes), and the frames as payload transfers of at most 256 bytes: a 6-byte payload header (length,
// bmHeaderInfo EOH | PTS | FID | EOF, PTS = frame x 1000 + offset) and pixels (i x 3 + frame x 17). BULK 0: isochronous IN 1 in
// alternate settings 1 (384 bytes) and 2 (512 bytes) of interface 1, one payload per transaction; BULK 1: bulk IN 1, one payload per
// transfer (a payload of a multiple of wMaxPacketSize would need a zero-length packet: the payloads here do not).
// The payloads start after the commit (UVC 1.1 4.3.1.1).
// +FAULT: 1 GET_CUR of the probe answers frame 2 (UVC-6), 2 the probe control is 33 bytes (UVC-6), 3 dwMaxVideoFrameSize wrong
// (UVC-6), 4 FID never toggles (UVC-9), 5 a frame one byte short (UVC-9), 6 a payload header length that disagrees with its flags
// (UVC-8), 7 payloads of 300 bytes (UVC-10).
// BULK 2: the high-bandwidth isochronous camera (high speed): alternate setting 1 has wMaxPacketSize 1400h (three transactions of 1024 bytes per
// microframe, USB 2.0 5.9.2), payloads of 3072 bytes (header + 3066 pixels) sent as DATA2, DATA1, DATA0, frames of exactly two payloads (146 x 21
// YUY2, 6132 bytes); fault 7 does not exist for it (a payload over dwMaxPayloadTransferSize would need a fourth transaction).
`timescale 1ps/1ps

module uc_uvc #(
  parameter BULK = 0
) (
`include "uc_ports.svh"
);
`include "rom/uc_uvc_rom.svh"
  localparam VARIANT = BULK;
`include "uc_desc.svh"

  localparam HBV = (BULK == 2);
  localparam IS_BULK = (BULK == 1);
  assign n_if = 3'd2;
  assign alt_max = IS_BULK ? 8'd0 : HBV ? 8'b0000_0100 : 8'b0000_1000;
  assign ep_if_in = 6'b00_00_01;
  assign ep_if_out = 6'd0;
  assign in_iso = IS_BULK ? 3'd0 : 3'b001;
  assign out_iso = 3'd0;
  assign out_st = 6'd0;

  localparam [31:0] INTERVAL = 32'd333333;
  localparam [12:0] FRAME = HBV ? 13'd6132 : 13'd1024;

  logic [31:0] fno;
  logic [12:0] pos;
  logic [1:0]  tr;              // the transaction of the payload (a high-bandwidth payload is up to three of 1024 bytes)
  logic        committed;
  logic [15:0] pr_hint;
  logic [7:0]  pr_fmt, pr_frame;
  logic [31:0] pr_int;
  logic [7:0]  pb [0:33];
  logic [3:0]  cl_sel;
  logic        get_changes;     // the GET_CUR being answered is the probe's (fault 1 changes its frame)
  logic        late_stall;

  wire [12:0] fb   = (fault == 4'd5) ? (FRAME - 13'd1) : FRAME;
  wire [12:0] plm  = HBV ? 13'd3066 : (fault == 4'd7) ? 13'd294 : 13'd250;
  wire [12:0] rest = fb - pos;
  wire [12:0] n    = (rest > plm) ? plm : rest;
  wire        last = (pos + n >= fb);
  wire        fid  = (fault != 4'd4) && fno[0];
  wire [31:0] pts  = fno * 32'd1000 + {19'd0, pos};
  wire        alt_on = IS_BULK || (alt_if[3:2] != 2'd0);
  wire        active = alt_on && committed;
  wire [12:0] total = 13'd6 + n;                      // the payload: a 6-byte header and n bytes of pixels
  wire [12:0] ntr   = (total + 13'd1023) >> 10;       // transactions of the payload
  wire [12:0] left  = total - {1'b0, tr, 10'd0};      // bytes of the payload not sent before this transaction

  function automatic [7:0] pixel(input [31:0] f, input [31:0] i);
    reg [31:0] v;
    begin
      v = i * 32'd3 + f * 32'd17;
      pixel = v[7:0];
    end
  endfunction

  always_comb begin
    in_st = 6'd0; in_len = 33'd0; in_hb = 6'd0;
    if (IS_BULK) in_st[1:0] = committed ? 2'd3 : 2'd1;
    else in_st[1:0] = active ? 2'd3 : 2'd0;
    in_len[10:0] = HBV ? ((left > 13'd1024) ? 11'd1024 : left[10:0]) : (11'd6 + n[10:0]);
    in_hb[1:0] = HBV ? (ntr[1:0] - 2'd1 - tr) : 2'd0;
  end

  wire [12:0] pidx = {1'b0, tr, 10'd0} + {2'd0, rd_idx};   // the byte of the payload this byte of the transaction is
  logic [7:0] hb;
  always_comb begin
    case (pidx[2:0])
      3'd0: hb = (fault == 4'd6) ? 8'd7 : 8'd6;
      3'd1: hb = 8'h80 | 8'h04 | {7'd0, fid} | {6'd0, last, 1'b0};
      3'd2: hb = pts[7:0];
      3'd3: hb = pts[15:8];
      3'd4: hb = pts[23:16];
      3'd5: hb = pts[31:24];
      default: hb = 8'h00;
    endcase
  end
  assign rd_data = (pidx < 13'd6) ? hb : pixel(fno, {19'd0, pos} + {19'd0, pidx} - 32'd6);

  // ---------------------------------------------------------------------------------------------------------------------------
  // the probe control (VS_PROBE_CONTROL 1, VS_COMMIT_CONTROL 2) on the VideoStreaming interface (1)
  // ---------------------------------------------------------------------------------------------------------------------------
  wire [7:0]  cn    = s_val[15:8];
  wire        defd  = (pr_fmt == 8'd0);
  wire [15:0] c_hint  = defd ? 16'd1 : pr_hint;
  wire [7:0]  c_fmt   = defd ? 8'd1 : pr_fmt;
  wire [7:0]  c_frame = (fault == 4'd1 && s_req == 8'h81) ? 8'd2 : (defd ? 8'd1 : pr_frame);
  wire [31:0] c_int   = defd ? INTERVAL : pr_int;
  wire [31:0] c_mf    = (fault == 4'd3) ? ({19'd0, FRAME} + 32'd1) : {19'd0, FRAME};

  always_comb begin
    case (cl_sel)
      4'd1: begin
        case (cls_rdi[5:0])
          6'd0: cls_rdb = c_hint[7:0];  6'd1: cls_rdb = c_hint[15:8];
          6'd2: cls_rdb = c_fmt;        6'd3: cls_rdb = c_frame;
          6'd4: cls_rdb = c_int[7:0];   6'd5: cls_rdb = c_int[15:8];  6'd6: cls_rdb = c_int[23:16];  6'd7: cls_rdb = c_int[31:24];
          6'd18: cls_rdb = c_mf[7:0];   6'd19: cls_rdb = c_mf[15:8];  6'd20: cls_rdb = c_mf[23:16];  6'd21: cls_rdb = c_mf[31:24];
          6'd22: cls_rdb = 8'd0;        6'd23: cls_rdb = HBV ? 8'h0C : 8'd1;        // dwMaxPayloadTransferSize 256, or 3072 for the high-bandwidth camera
          default: cls_rdb = 8'h00;
        endcase
      end
      4'd2: cls_rdb = (cls_rdi[1:0] == 2'd0) ? ((fault == 4'd2) ? 8'd33 : 8'd34) : 8'd0;
      4'd3: cls_rdb = 8'd3;
      default: cls_rdb = 8'h00;
    endcase
  end

  always @(posedge clk) begin
    if (rst || bus_rst_p) begin
      fno <= 32'd0; pos <= 13'd0; tr <= 2'd0; committed <= 1'b0; pr_hint <= 16'd0; pr_fmt <= 8'd0; pr_frame <= 8'd0; pr_int <= 32'd0; cl_sel <= 4'd0;
      if (rst) begin cls_st <= 2'd0; cls_len <= 12'd0; end
    end else begin
      if (setif_p && setif_if == 2'd1) begin pos <= 13'd0; tr <= 2'd0; end
      if (in_ack_p && in_ack_ep == 2'd0) begin
        if (!HBV || (tr + 13'd1 >= ntr)) begin
          tr <= 2'd0;
          pos <= last ? 13'd0 : (pos + n);
          if (last) fno <= fno + 32'd1;
        end else tr <= tr + 2'd1;
      end
      // SET_CUR data
      if (cw_valid && cw_idx < 11'd34) pb[cw_idx[5:0]] <= cw_data;
      if (cw_commit_p) begin
        // the data has arrived: a probe or commit for another format or frame is a request error (late STALL of the status stage)
        if (pb[2] != 8'd1 || pb[3] != 8'd1) cls_st <= 2'd1;
        else if (cn == 8'd1) begin
          pr_hint <= {pb[1], pb[0]}; pr_fmt <= pb[2]; pr_frame <= pb[3];
          pr_int <= ({pb[7], pb[6], pb[5], pb[4]} == 32'd0) ? INTERVAL : {pb[7], pb[6], pb[5], pb[4]};
        end else if (cn == 8'd2) committed <= 1'b1;
      end
      if (cls_p) begin
        cls_st <= 2'd1; cls_len <= 12'd0;
        if (s_bm[4:0] == 5'd1 && s_idx[7:0] == 8'd1 && (cn == 8'd1 || cn == 8'd2)) begin
          case (s_req)
            8'h01: if (s_len == 16'd34 && !s_bm[7]) cls_st <= 2'd2;
            8'h81, 8'h82, 8'h83, 8'h84, 8'h87: if (cn == 8'd1 || committed) begin cl_sel <= 4'd1; cls_len <= (fault == 4'd2) ? 12'd33 : 12'd34; cls_st <= 2'd3; end
            8'h85: begin cl_sel <= 4'd2; cls_len <= 12'd2; cls_st <= 2'd3; end
            8'h86: begin cl_sel <= 4'd3; cls_len <= 12'd1; cls_st <= 2'd3; end
            default: ;
          endcase
        end
      end
    end
  end
endmodule
