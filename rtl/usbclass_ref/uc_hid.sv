// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// HID (HID 1.11): interface 0 is a boot keyboard (interrupt IN 1: a script of six 8-byte reports, the boot protocol requests, the LED
// output report, Set_Idle / Get_Idle with the 4 ms idle rate unit), interface 1 a report-ID device (interrupt IN 2: six 4-byte
// Input reports with ID 1, Feature report 2 of two bytes, Output report 3 of the LEDs). The report descriptors and HID descriptors come
// from the ROM (generated from the Rust model, tests/rom.rs). Class requests: Get_Report, Set_Report, Get_Idle, Set_Idle,
// Get_Protocol, Set_Protocol (6.2 of the specification text is HID 1.11 7.2).
// +FAULT: 1 keyboard report of 7 bytes (HID-9), 2 a keycode above the Logical Maximum (HID-10), 3 reserved byte not zero (HID-10),
// 4 the idle rate is ignored (HID-11), 5 Get_Idle wrong (HID-8), 6 Get_Protocol wrong (HID-8), 7 Set_Protocol accepted by the non-boot
// interface (HID-12), 8 Set_Protocol STALLed by the boot keyboard (HID-12), 9 the Feature report is not what Set_Report stored (HID-8).
`timescale 1ps/1ps

module uc_hid (
`include "uc_ports.svh"
);
`include "rom/uc_hid_rom.svh"
  localparam VARIANT = 0;
`include "uc_desc.svh"

  assign n_if = 3'd2;
  assign alt_max = 8'd0;
  assign ep_if_in = 6'b00_01_00;      // endpoint 1 on interface 0, endpoint 2 on interface 1
  assign ep_if_out = 6'd0;
  assign in_iso = 3'd0;
  assign out_iso = 3'd0;
  assign in_hb = 6'd0;
  assign out_st = 6'd0;

  logic        protocol;
  logic [7:0]  idle;
  logic [15:0] idle_ms, since;
  logic [7:0]  leds;
  logic [7:0]  feat0, feat1;
  logic [3:0]  kseq, gseq;
  logic        lk_v;
  logic [3:0]  lk_seq;
  logic [3:0]  cl_sel;               // what a class IN data stage returns
  logic [7:0]  cwb [0:3];

  function automatic [7:0] key_byte(input [3:0] k, input [3:0] i);
    case (i)
      4'd0: key_byte = {4'd0, k};
      4'd1: key_byte = (fault == 4'd3) ? 8'h01 : 8'h00;
      4'd2: key_byte = (fault == 4'd2) ? 8'hFF : (8'd4 + {4'd0, k});
      default: key_byte = 8'h00;
    endcase
  endfunction

  function automatic [7:0] pad_byte(input [3:0] k, input [3:0] i);
    case (i)
      4'd0: pad_byte = 8'd1;
      4'd1: pad_byte = {4'd0, k};
      4'd2: pad_byte = {4'd0, k} * 8'd7;
      4'd3: pad_byte = -{4'd0, k};
      default: pad_byte = 8'h00;
    endcase
  endfunction

  wire [3:0] kshow = (kseq < 4'd6) ? kseq : lk_seq;
  wire       k_fresh  = (kseq < 4'd6);
  wire       k_repeat = (kseq >= 4'd6) && lk_v && ((fault == 4'd4) || (idle_ms != 16'd0 && since >= idle_ms));
  wire [10:0] k_len = (fault == 4'd1) ? 11'd7 : 11'd8;

  always_comb begin
    in_st = 6'd0; in_len = 33'd0;
    in_st[1:0] = (k_fresh || k_repeat) ? 2'd3 : 2'd1;
    in_len[10:0] = k_len;
    in_st[3:2] = (gseq < 4'd6) ? 2'd3 : 2'd1;
    in_len[21:11] = 11'd4;
  end

  assign rd_data = (rd_ep == 2'd0) ? key_byte(kshow, rd_idx[3:0]) : pad_byte(gseq, rd_idx[3:0]);

  // ---------------------------------------------------------------------------------------------------------------------------
  // class requests
  // ---------------------------------------------------------------------------------------------------------------------------
  wire [7:0] ifc = s_idx[7:0];
  wire [7:0] vty = s_val[15:8];
  wire [7:0] vid = s_val[7:0];

  always_comb begin
    case (cl_sel)
      4'd1: cls_rdb = lk_v ? key_byte(lk_seq, cls_rdi[3:0]) : 8'h00;
      4'd2: cls_rdb = leds;
      4'd3: cls_rdb = pad_byte(gseq, cls_rdi[3:0]);
      4'd4: cls_rdb = (cls_rdi[1:0] == 2'd0) ? 8'd2 : (cls_rdi[1:0] == 2'd1) ? ((fault == 4'd9) ? 8'h00 : feat0) : ((fault == 4'd9) ? 8'h00 : feat1);
      4'd5: cls_rdb = (cls_rdi[0] == 1'b0) ? 8'd3 : leds;
      4'd6: cls_rdb = (fault == 4'd5) ? (idle + 8'd1) : idle;
      4'd7: cls_rdb = (fault == 4'd6) ? {7'd0, ~protocol} : {7'd0, protocol};
      default: cls_rdb = 8'h00;
    endcase
  end

  always @(posedge clk) begin
    if (rst || bus_rst_p) begin
      protocol <= 1'b1; idle <= 8'd0; idle_ms <= 16'd0; since <= 16'd0; leds <= 8'd0; feat0 <= 8'd0; feat1 <= 8'd0;
      kseq <= 4'd0; gseq <= 4'd0; lk_v <= 1'b0; lk_seq <= 4'd0; cl_sel <= 4'd0;
      if (rst) begin cls_st <= 2'd0; cls_len <= 12'd0; end
    end else begin
      if (ms_p && since != 16'hFFFF) since <= since + 16'd1;
      // acknowledged reports
      if (in_ack_p) begin
        if (in_ack_ep == 2'd0) begin
          if (k_fresh) begin lk_seq <= kseq; lk_v <= 1'b1; kseq <= kseq + 4'd1; end
          since <= 16'd0;
        end else if (in_ack_ep == 2'd1) begin
          if (gseq < 4'd6) gseq <= gseq + 4'd1;
        end
      end
      // Set_Report data
      if (cw_valid && cw_idx < 11'd4) cwb[cw_idx[1:0]] <= cw_data;
      if (cw_commit_p) begin
        if (s_idx[7:0] == 8'd0 && vty == 8'd2 && vid == 8'd0) leds <= cwb[0] & 8'h1F;
        else if (s_idx[7:0] == 8'd1 && vty == 8'd3 && vid == 8'd2) begin feat0 <= cwb[1]; feat1 <= cwb[2]; end
        else if (s_idx[7:0] == 8'd1 && vty == 8'd2 && vid == 8'd3) leds <= cwb[1] & 8'h0F;
      end
      if (cls_p) begin
        cls_st <= 2'd1; cls_len <= 12'd0;
        if (s_bm[4:0] == 5'd1 && ifc <= 8'd1 && s_idx[15:8] == 8'd0) begin
          case (s_req)
            8'h01: begin   // Get_Report
              if (s_bm[7]) begin
                if (ifc == 8'd0 && vty == 8'd1 && vid == 8'd0) begin cl_sel <= 4'd1; cls_len <= 12'd8; if (fault == 4'd1 && lk_v) cls_len <= 12'd7; cls_st <= 2'd3; end
                else if (ifc == 8'd0 && vty == 8'd2 && vid == 8'd0) begin cl_sel <= 4'd2; cls_len <= 12'd1; cls_st <= 2'd3; end
                else if (ifc == 8'd1 && vty == 8'd1 && vid == 8'd1) begin cl_sel <= 4'd3; cls_len <= 12'd4; cls_st <= 2'd3; end
                else if (ifc == 8'd1 && vty == 8'd3 && vid == 8'd2) begin cl_sel <= 4'd4; cls_len <= 12'd3; cls_st <= 2'd3; end
                else if (ifc == 8'd1 && vty == 8'd2 && vid == 8'd3) begin cl_sel <= 4'd5; cls_len <= 12'd2; cls_st <= 2'd3; end
              end
            end
            8'h09: begin   // Set_Report: the data stage length is the report's
              if (!s_bm[7]) begin
                if (ifc == 8'd0 && vty == 8'd2 && vid == 8'd0 && s_len == 16'd1) cls_st <= 2'd2;
                else if (ifc == 8'd1 && vty == 8'd3 && vid == 8'd2 && s_len == 16'd3) cls_st <= 2'd2;
                else if (ifc == 8'd1 && vty == 8'd2 && vid == 8'd3 && s_len == 16'd2) cls_st <= 2'd2;
              end
            end
            8'h0A: begin   // Set_Idle
              idle <= vty; idle_ms <= {6'd0, vty, 2'd0}; since <= 16'd0; cls_st <= 2'd2;
            end
            8'h02: begin cl_sel <= 4'd6; cls_len <= 12'd1; cls_st <= 2'd3; end   // Get_Idle
            8'h0B: begin   // Set_Protocol
              if (ifc == 8'd0 && fault == 4'd8) cls_st <= 2'd1;
              else if ((ifc == 8'd1 && fault != 4'd7) || s_val > 16'd1) cls_st <= 2'd1;
              else begin
                if (ifc == 8'd0) protocol <= s_val[0];
                cls_st <= 2'd2;
              end
            end
            8'h03: begin   // Get_Protocol
              if (ifc != 8'd1) begin cl_sel <= 4'd7; cls_len <= 12'd1; cls_st <= 2'd3; end
            end
            default: ;
          endcase
        end
      end
    end
  end
endmodule
