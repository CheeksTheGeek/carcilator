// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// CDC-NCM (NCM 1.1) with NTB16: interface 0 is the communications interface (interrupt IN 3: the NetworkConnection and
// ConnectionSpeedChange notifications after the data interface is selected), interface 1 the data interface (alternate setting 1:
// bulk OUT 2, bulk IN 2). The device is an Ethernet loopback: an NTB16 received on bulk OUT 2 is parsed (NTH16, NDP16, up to three
// datagrams) and answered on bulk IN 2 by one NTB16 holding the same datagrams, built with NDP alignment 4, payload divisor 4 and
// remainder 2 (NCM 1.1 3.3.4, Table 7-3), wSequence counting from 0 after the data interface was selected. An NTB whose length is a
// multiple of wMaxPacketSize is followed by a zero-length packet (the packet-level device model of the Rust crate does the same).
// Class requests: SET_ETHERNET_PACKET_FILTER, GET_NTB_PARAMETERS, GET / SET_NTB_FORMAT (NTB16 only), GET / SET_NTB_INPUT_SIZE.
// +FAULT: 1 the first IN NTB has wSequence 1 (NCM-6), 2 wBlockLength one too many (NCM-3), 3 the NDP has no terminating entry (NCM-4),
// 4 datagram payloads misaligned (NCM-5), 5 no ConnectionSpeedChange (NCM-8), 6 GET_NTB_INPUT_SIZE returns a size 4 above the one set
// (NCM-9), 7 bmNtbFormatsSupported without NTB16 (NCM-2).
`timescale 1ps/1ps

module uc_ncm (
`include "uc_ports.svh"
);
`include "rom/uc_ncm_rom.svh"
  localparam VARIANT = 0;
`include "uc_desc.svh"

  assign n_if = 3'd2;
  assign alt_max = 8'b0000_0100;       // interface 1: alternate settings 0 and 1
  assign ep_if_in = 6'b00_01_00;       // endpoint 2 on interface 1, endpoint 3 on interface 0
  assign ep_if_out = 6'b00_01_00;
  assign in_iso = 3'd0;
  assign out_iso = 3'd0;
  assign in_hb = 6'd0;

  localparam [31:0] IN_MAX = 32'd4096;

  logic [7:0]  rbuf [0:4095];
  logic [11:0] rx_off;
  logic [15:0] fidx [0:2];
  logic [15:0] flen [0:2];
  logic [15:0] ppos [0:2];
  logic [1:0]  nfr;
  logic        ntb_v, zlp_due, zlp_done;
  logic [15:0] total, ptr, seq;
  logic [2:0]  nq;
  logic [1:0]  nq_sent;
  logic [31:0] in_size;
  logic [3:0]  cl_sel;
  logic [7:0]  cwb [0:3];
  logic        data_alt;
  logic [31:0] nsz;
  logic        parse_p;

  wire [10:0] mps = hs ? 11'd512 : 11'd64;
  assign data_alt = (alt_if[3:2] == 2'd1);

  // ---------------------------------------------------------------------------------------------------------------------------
  // the NTB16 being sent: NTH (12 bytes), NDP at 12, then the datagrams
  // ---------------------------------------------------------------------------------------------------------------------------
  wire [15:0] ndp_len = (fault == 4'd3) ? (16'd8 + 16'd4 * {14'd0, nfr}) : (16'd8 + 16'd4 * ({14'd0, nfr} + 16'd1));
  wire [15:0] seq_w   = (fault == 4'd1 && seq == 16'd0) ? 16'd1 : seq;   // fault 1: the first NTB after the data interface was selected has wSequence 1
  wire [15:0] wblock  = (fault == 4'd2) ? (total + 16'd1) : total;

  function automatic [7:0] ntb_byte(input [15:0] j);
    reg [15:0] e;
    reg [1:0] k;
    begin
      ntb_byte = 8'h00;
      if (j < 16'd12) begin
        case (j[3:0])
          4'd0: ntb_byte = 8'h4E;  4'd1: ntb_byte = 8'h43;  4'd2: ntb_byte = 8'h4D;  4'd3: ntb_byte = 8'h48;
          4'd4: ntb_byte = 8'd12;
          4'd6: ntb_byte = seq_w[7:0];  4'd7: ntb_byte = seq_w[15:8];
          4'd8: ntb_byte = wblock[7:0];  4'd9: ntb_byte = wblock[15:8];
          4'd10: ntb_byte = 8'd12;
          default: ntb_byte = 8'h00;
        endcase
      end else if (j < 16'd12 + ndp_len) begin
        e = j - 16'd12;
        if (e < 16'd8) begin
          case (e[2:0])
            3'd0: ntb_byte = 8'h4E;  3'd1: ntb_byte = 8'h43;  3'd2: ntb_byte = 8'h4D;  3'd3: ntb_byte = 8'h30;
            3'd4: ntb_byte = ndp_len[7:0];  3'd5: ntb_byte = ndp_len[15:8];
            default: ntb_byte = 8'h00;
          endcase
        end else begin
          k = (e - 16'd8) >> 2;
          if (k < nfr) begin
            case (e[1:0])
              2'd0: ntb_byte = ppos[k][7:0];  2'd1: ntb_byte = ppos[k][15:8];
              2'd2: ntb_byte = flen[k][7:0];  2'd3: ntb_byte = flen[k][15:8];
            endcase
          end
        end
      end else begin
        if (nfr > 2'd0 && j >= ppos[0] && j < ppos[0] + flen[0]) ntb_byte = rbuf[fidx[0] + (j - ppos[0])];
        else if (nfr > 2'd1 && j >= ppos[1] && j < ppos[1] + flen[1]) ntb_byte = rbuf[fidx[1] + (j - ppos[1])];
        else if (nfr > 2'd2 && j >= ppos[2] && j < ppos[2] + flen[2]) ntb_byte = rbuf[fidx[2] + (j - ppos[2])];
      end
    end
  endfunction

  wire [15:0] left = total - ptr;
  wire        ntb_last = (left <= {5'd0, mps});

  function automatic [7:0] notif_byte(input [1:0] n, input [4:0] i);
    case (n)
      2'd0: begin
        case (i)
          5'd0: notif_byte = 8'hA1;  5'd2: notif_byte = 8'd1;
          default: notif_byte = 8'h00;
        endcase
      end
      default: begin
        case (i)
          5'd0: notif_byte = 8'hA1;  5'd1: notif_byte = 8'h2A;  5'd6: notif_byte = 8'd8;
          5'd9: notif_byte = 8'hCA;  5'd10: notif_byte = 8'h9A;  5'd11: notif_byte = 8'h3B;
          5'd13: notif_byte = 8'hCA; 5'd14: notif_byte = 8'h9A; 5'd15: notif_byte = 8'h3B;
          default: notif_byte = 8'h00;
        endcase
      end
    endcase
  endfunction

  // the notification being sent: 0 NetworkConnection (8 bytes), 1 ConnectionSpeedChange (16 bytes)
  wire [10:0] nlen = (nq_sent == 2'd0) ? 11'd8 : 11'd16;

  always_comb begin
    in_st = 6'd0; in_len = 33'd0; out_st = 6'd0;
    if (data_alt) begin
      out_st[3:2] = 2'd3;
      if (ntb_v) begin
        in_st[3:2] = 2'd3;
        in_len[21:11] = zlp_due ? 11'd0 : (ntb_last ? left[10:0] : mps);
      end else in_st[3:2] = 2'd1;
    end
    in_st[5:4] = (nq != 3'd0) ? 2'd3 : 2'd1;
    in_len[32:22] = nlen;
  end

  assign rd_data = (rd_ep == 2'd2) ? notif_byte(nq_sent, rd_idx[4:0]) : ntb_byte(ptr + {5'd0, rd_idx});

  // ---------------------------------------------------------------------------------------------------------------------------
  // class requests
  // ---------------------------------------------------------------------------------------------------------------------------
  function automatic [7:0] param_byte(input [4:0] i);
    case (i)
      5'd0: param_byte = 8'd28;
      5'd2: param_byte = (fault == 4'd7) ? 8'd2 : 8'd1;
      5'd5: param_byte = 8'h10;
      5'd8: param_byte = 8'd4;   5'd10: param_byte = 8'd2;  5'd12: param_byte = 8'd4;
      5'd17: param_byte = 8'h10;
      5'd20: param_byte = 8'd4;  5'd22: param_byte = 8'd2;  5'd24: param_byte = 8'd4;
      5'd26: param_byte = 8'd8;
      default: param_byte = 8'h00;
    endcase
  endfunction

  wire [31:0] in_size_rep = (fault == 4'd6) ? (in_size + 32'd4) : in_size;
  always_comb begin
    case (cl_sel)
      4'd1: cls_rdb = param_byte(cls_rdi[4:0]);
      4'd3: cls_rdb = in_size_rep[8 * cls_rdi[1:0] +: 8];
      default: cls_rdb = 8'h00;
    endcase
  end

  logic [11:0] ndp;
  logic [11:0] ea;
  logic [15:0] cur, pad;
  logic [11:0] tot;
  integer      k;

  always @(posedge clk) begin
    if (rst) begin
      rx_off <= 12'd0; nfr <= 2'd0; ntb_v <= 1'b0; zlp_due <= 1'b0; zlp_done <= 1'b0; total <= 16'd0; ptr <= 16'd0; seq <= 16'd0; nq <= 3'd0; nq_sent <= 2'd0;
      in_size <= IN_MAX; cl_sel <= 4'd0; cls_st <= 2'd0; cls_len <= 12'd0; parse_p <= 1'b0;
    end else begin
      if (bus_rst_p || cfg_p) begin
        rx_off <= 12'd0; ntb_v <= 1'b0; nq <= 3'd0; nq_sent <= 2'd0; seq <= 16'd0; zlp_due <= 1'b0; ptr <= 16'd0;
        if (bus_rst_p) in_size <= IN_MAX;
      end
      if (setif_p && setif_if == 2'd1) begin
        seq <= 16'd0; ntb_v <= 1'b0; ptr <= 16'd0; zlp_due <= 1'b0; rx_off <= 12'd0;
        if (setif_alt == 2'd1) begin nq <= (fault == 4'd5) ? 3'd1 : 3'd2; nq_sent <= 2'd0; end
        else nq <= 3'd0;
      end
      // the bytes of the NTB arriving on bulk OUT 2
      if (wr_valid && wr_ep == 2'd1) rbuf[rx_off + {1'b0, wr_idx}] <= wr_data;
      if (out_commit_p && out_commit_ep == 2'd1) begin
        if (out_commit_len == mps) rx_off <= rx_off + {1'b0, out_commit_len};
        else begin
          // the transfer ended with a short packet: parse it
          rx_off <= 12'd0;
          tot = rx_off + {1'b0, out_commit_len};
          if (rbuf[0] == 8'h4E && rbuf[1] == 8'h43 && rbuf[2] == 8'h4D && rbuf[3] == 8'h48) begin
            ndp = {rbuf[11][3:0], rbuf[10]};
            nfr <= 2'd0;
            for (k = 0; k < 3; k = k + 1) begin
              ea = ndp + 12'd8 + 12'd4 * k;
              fidx[k] <= {rbuf[ea + 12'd1], rbuf[ea]};
              flen[k] <= {rbuf[ea + 12'd3], rbuf[ea + 12'd2]};
            end
            // count the entries before the terminating zero entry
            ea = ndp + 12'd8;
            if ({rbuf[ea + 12'd1], rbuf[ea]} == 16'd0 && {rbuf[ea + 12'd3], rbuf[ea + 12'd2]} == 16'd0) nfr <= 2'd0;
            else begin
              ea = ndp + 12'd12;
              if ({rbuf[ea + 12'd1], rbuf[ea]} == 16'd0 && {rbuf[ea + 12'd3], rbuf[ea + 12'd2]} == 16'd0) nfr <= 2'd1;
              else begin
                ea = ndp + 12'd16;
                if ({rbuf[ea + 12'd1], rbuf[ea]} == 16'd0 && {rbuf[ea + 12'd3], rbuf[ea + 12'd2]} == 16'd0) nfr <= 2'd2;
                else nfr <= 2'd3;
              end
            end
            ntb_v <= 1'b0;
            zlp_due <= 1'b0; zlp_done <= 1'b0; ptr <= 16'd0;
            parse_p <= 1'b1;
          end
        end
      end
      // the IN NTB is laid out one clock after the parse (the positions of the datagrams)
      if (parse_p) begin
        parse_p <= 1'b0;
        cur = 16'd24 + 16'd4 * {14'd0, nfr};
        for (k = 0; k < 3; k = k + 1) begin
          if (k < nfr) begin
            pad = ((fault == 4'd4 ? 16'd3 : 16'd2) + 16'd4 - ((cur + 16'd14) & 16'd3)) & 16'd3;
            ppos[k] <= cur + pad;
            cur = cur + pad + flen[k];
          end
        end
        total <= cur;
        ntb_v <= (nfr != 2'd0);
      end
      // acknowledged IN packets
      if (in_ack_p) begin
        if (in_ack_ep == 2'd1) begin
          if (zlp_due) begin
            ntb_v <= 1'b0; zlp_due <= 1'b0; seq <= seq_w + 16'd1; ptr <= 16'd0;
          end else if (ntb_last) begin
            if ((total[5:0] == 6'd0 && !hs) || (total[8:0] == 9'd0 && hs)) begin
              // a multiple of wMaxPacketSize: a zero-length packet ends the transfer
              zlp_due <= 1'b1; ptr <= ptr + {5'd0, left[10:0]};
            end else begin ntb_v <= 1'b0; seq <= seq_w + 16'd1; ptr <= 16'd0; end
          end else ptr <= ptr + {5'd0, mps};
        end else if (in_ack_ep == 2'd2) begin
          nq <= nq - 3'd1; nq_sent <= nq_sent + 2'd1;
        end
      end
      // class requests
      if (cw_valid && cw_idx < 11'd4) cwb[cw_idx[1:0]] <= cw_data;
      if (cw_commit_p && s_req == 8'h86) begin
        nsz = {cwb[3], cwb[2], cwb[1], cwb[0]};
        in_size <= (nsz < 32'd2048) ? 32'd2048 : (nsz > IN_MAX) ? IN_MAX : nsz;
      end
      if (cls_p) begin
        cls_st <= 2'd1; cls_len <= 12'd0;
        if (s_idx[7:0] == 8'd0) begin
          case ({s_bm, s_req})
            {8'h21, 8'h43}: if (s_len == 16'd0) cls_st <= 2'd2;
            {8'hA1, 8'h80}: begin cl_sel <= 4'd1; cls_len <= 12'd28; cls_st <= 2'd3; end
            {8'hA1, 8'h83}: begin cl_sel <= 4'd2; cls_len <= 12'd2; cls_st <= 2'd3; end
            {8'h21, 8'h84}: if (s_val == 16'd0) cls_st <= 2'd2;
            {8'h21, 8'h86}: if (s_len >= 16'd4) cls_st <= 2'd2;
            {8'hA1, 8'h85}: begin cl_sel <= 4'd3; cls_len <= 12'd4; cls_st <= 2'd3; end
            default: ;
          endcase
        end
      end
    end
  end
endmodule
