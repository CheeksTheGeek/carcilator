// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// UFS device, independent SystemVerilog reference (the "min" subset), written from JESD220 UFS 4.0 clauses 10 (UPIU), 11.3 (SCSI) and 14
// (flags, attributes, descriptors); no Rust model code is shared. It sits on the UniPro T_CO_SAP word stream (one 32-bit word per clock, a
// UPIU per message with EOM on its last word, byte 0 in bits 7:0 of word 0).
// Subset: NOP; QUERY (read descriptor DEVICE / UNIT, flags 01 04 05 06 09 0B, attributes 02 03 07 08 0A 0C 2A); COMMAND on LU 0 and 1
// (TEST UNIT READY, INQUIRY, READ CAPACITY (10), READ (10), WRITE (10)) with unit attention, DATA IN, READY TO TRANSFER (one outstanding),
// DATA OUT and RESPONSE with residual flags; any other command fails with CHECK CONDITION / ILLEGAL REQUEST. No task management, no reset
// handling beyond power-on, one request at a time.
`timescale 1ps/1ps

module ufs_ref_dev (
  input  wire        clk,
  input  wire        rst_n,
  input  wire        h_v,
  input  wire [31:0] h_d,
  input  wire        h_l,
  output reg         d_v,
  output reg  [31:0] d_d,
  output reg         d_l
);
  reg [31:0] mem0 [0:262143];   // LU 0: 256 blocks of 4096 bytes
  reg [31:0] mem1 [0:65535];    // LU 1: 64 blocks
  reg [31:0] rxb  [0:8191];     // the received UPIU
  reg [7:0]  pb   [0:255];      // small payload buffer
  reg [31:0] txh  [0:7];        // header of the UPIU being sent

  function [31:0] be32(input [31:0] x);
    be32 = {x[7:0], x[15:8], x[23:16], x[31:24]};
  endfunction

  // ------------------------------------------------------------------------------------------------------------------ receive
  reg [13:0] rx_n;
  reg        rx_pend;
  reg        consume;
  always @(posedge clk) begin
    if (h_v) begin
      rxb[rx_n] <= h_d;
      if (h_l) begin rx_n <= 14'd0; rx_pend <= 1'b1; end
      else rx_n <= rx_n + 14'd1;
    end
    if (consume) rx_pend <= 1'b0;
  end

  // ------------------------------------------------------------------------------------------------------------------ transmit
  reg        job_go;
  reg [1:0]  job_kind;          // 0 header only, 1 payload from pb, 2 from mem0, 3 from mem1
  reg [15:0] job_words;
  reg [31:0] job_base;
  reg        tx_busy;
  reg [15:0] tx_idx;
  reg [1:0]  tx_kind;
  reg [15:0] tx_total;
  reg [31:0] tx_base;
  wire [15:0] pidx = tx_idx - 16'd8;
  wire [31:0] pb_word = {pb[{pidx[5:0], 2'd3}], pb[{pidx[5:0], 2'd2}], pb[{pidx[5:0], 2'd1}], pb[{pidx[5:0], 2'd0}]};
  always @(posedge clk) begin
    d_v <= 1'b0; d_l <= 1'b0;
    if (job_go) begin
      tx_busy <= 1'b1; tx_idx <= 16'd0; tx_kind <= job_kind; tx_total <= 16'd8 + job_words; tx_base <= job_base;
    end else if (tx_busy) begin
      d_v <= 1'b1;
      if (tx_idx < 16'd8) d_d <= txh[tx_idx[2:0]];
      else if (tx_kind == 2'd1) d_d <= pb_word;
      else if (tx_kind == 2'd2) d_d <= mem0[tx_base + {16'd0, pidx}];
      else d_d <= mem1[tx_base + {16'd0, pidx}];
      d_l <= (tx_idx == tx_total - 16'd1);
      if (tx_idx == tx_total - 16'd1) tx_busy <= 1'b0;
      tx_idx <= tx_idx + 16'd1;
    end
  end

  // ------------------------------------------------------------------------------------------------------------------ fields of the received UPIU
  wire [5:0]  w_type = rxb[0][5:0];
  wire [7:0]  w_tag  = rxb[0][31:24];
  wire [7:0]  w_lun  = rxb[0][23:16];
  wire [7:0]  w_b4   = rxb[1][7:0];
  wire [7:0]  w_b7   = rxb[1][31:24];
  wire [7:0]  q_func = rxb[1][23:16];
  wire [7:0]  q_op   = rxb[3][7:0];
  wire [7:0]  q_idn  = rxb[3][15:8];
  wire [7:0]  q_idx  = rxb[3][23:16];
  wire [7:0]  q_sel  = rxb[3][31:24];
  wire [15:0] q_len  = {rxb[4][23:16], rxb[4][31:24]};
  wire [31:0] q_val  = be32(rxb[5]);
  wire [31:0] w_edtl = be32(rxb[3]);
  wire [7:0]  w_op   = rxb[4][7:0];
  wire [31:0] w_lba  = {rxb[4][23:16], rxb[4][31:24], rxb[5][7:0], rxb[5][15:8]};
  wire [15:0] w_nblk = {rxb[5][31:24], rxb[6][7:0]};
  wire [15:0] w_alloc = {rxb[4][31:24], rxb[5][7:0]};

  // ------------------------------------------------------------------------------------------------------------------ flags and attributes
  reg        f_init, f_bkops, f_life, f_fwdis, w_fwdis;
  reg [31:0] init_cnt;
  reg [7:0]  a_icc, a_rtt, a_extiid, a_maxin, a_maxout, a_refclk;
  reg        w_extiid;

  // the query outcome, a pure function of the request and of the state above
  reg [7:0]  qc_code;
  reg        qc_flag;
  reg [31:0] qc_val;
  reg [15:0] qc_n;
  reg        qc_do_flag, qc_do_attr;
  reg        flag_known, attr_known, desc_known;
  reg        flag_cur;
  reg        op_bad;
  always @* begin
    qc_code = 8'h00; qc_flag = 1'b0; qc_val = 32'd0; qc_n = 16'd0; qc_do_flag = 1'b0; qc_do_attr = 1'b0;
    flag_known = (q_idn == 8'h01 || q_idn == 8'h04 || q_idn == 8'h05 || q_idn == 8'h06 || q_idn == 8'h09 || q_idn == 8'h0b);
    attr_known = (q_idn == 8'h02 || q_idn == 8'h03 || q_idn == 8'h07 || q_idn == 8'h08 || q_idn == 8'h0a || q_idn == 8'h0c || q_idn == 8'h2a);
    desc_known = (q_idn == 8'h00 || q_idn == 8'h02);
    case (q_idn) 8'h01: flag_cur = f_init; 8'h04: flag_cur = f_bkops; 8'h05: flag_cur = f_life; 8'h0b: flag_cur = f_fwdis; default: flag_cur = 1'b0; endcase
    op_bad = (q_op > 8'h08) || (q_func == 8'h01 && (q_op == 8'h02 || q_op == 8'h04 || q_op >= 8'h06)) || (q_func == 8'h81 && (q_op == 8'h01 || q_op == 8'h03 || q_op == 8'h05));
    if (q_func != 8'h01 && q_func != 8'h81) qc_code = 8'hff;
    else if (op_bad) qc_code = 8'hfe;
    else begin
      case (q_op)
        8'h05, 8'h06, 8'h07, 8'h08: begin
          if (!flag_known) qc_code = 8'hfd;
          else if (q_idx != 8'h00) qc_code = 8'hfc;
          else if (q_sel != 8'h00) qc_code = 8'hfb;
          else if (q_op == 8'h05) begin
            if (q_idn == 8'h06) qc_code = 8'hf6; else qc_flag = flag_cur;
          end else begin
            if (q_idn == 8'h09) qc_code = 8'hf7;
            else if (q_idn == 8'h01 && q_op != 8'h06) qc_code = 8'hf7;
            else if (q_idn == 8'h0b && w_fwdis) qc_code = 8'hf8;
            else qc_do_flag = 1'b1;
          end
        end
        8'h03, 8'h04: begin
          if (!attr_known) qc_code = 8'hfd;
          else if (q_idx != 8'h00) qc_code = 8'hfc;
          else if (q_sel != 8'h00) qc_code = 8'hfb;
          else if (q_op == 8'h03) begin
            case (q_idn)
              8'h02: qc_val = 32'h11; 8'h03: qc_val = {24'd0, a_icc}; 8'h07: qc_val = {24'd0, a_maxin}; 8'h08: qc_val = {24'd0, a_maxout};
              8'h0a: qc_val = {24'd0, a_refclk}; 8'h0c: qc_val = {24'd0, a_rtt}; default: qc_val = {24'd0, a_extiid};
            endcase
          end else begin
            if (q_idn == 8'h02) qc_code = 8'hf7;
            else if (q_idn == 8'h2a && w_extiid) qc_code = 8'hf8;
            else if ((q_idn == 8'h03 && q_val > 32'h0f) || (q_idn == 8'h0c && (q_val > 32'd4 || q_val == 32'd0)) || (q_idn == 8'h2a && q_val > 32'd1) ||
                     (q_idn == 8'h07 && q_val > 32'h20) || (q_idn == 8'h08 && q_val > 32'h20) || (q_idn == 8'h0a && q_val > 32'd3)) qc_code = 8'hfa;
            else qc_do_attr = 1'b1;
          end
        end
        8'h01: begin
          if (!desc_known) qc_code = 8'hfd;
          else if ((q_idn == 8'h00 && q_idx != 8'h00) || (q_idn == 8'h02 && q_idx > 8'h01)) qc_code = 8'hfc;
          else if (q_sel != 8'h00) qc_code = 8'hfb;
          else if (q_len == 16'd0) qc_code = 8'hf9;
          else if (q_idn == 8'h00) qc_n = (q_len < 16'h59) ? q_len : 16'h59;
          else qc_n = (q_len < 16'h2d) ? q_len : 16'h2d;
        end
        8'h02: qc_code = 8'hf7;
        default: qc_code = 8'h00;
      endcase
    end
  end

  // ------------------------------------------------------------------------------------------------------------------ control
  localparam S_IDLE = 4'd0, S_DELAY = 4'd1, S_LAUNCH = 4'd2, S_WAITTX = 4'd3, S_RESP = 4'd4, S_DIN = 4'd5, S_READ = 4'd6, S_RTT = 4'd7, S_WDATA = 4'd8, S_WCOPY = 4'd9;
  reg [3:0]  st, st_after;
  reg [15:0] delay;
  reg [1:0]  n_kind;
  reg [15:0] n_words;
  reg [31:0] n_base;
  reg [1:0]  ua;
  // the command being processed
  reg [7:0]  c_tag, c_lun, c_b4, c_b7, c_status, c_key;
  reg [31:0] c_edtl, c_lba, c_total, c_off, c_resid, c_cnt;
  reg [15:0] c_dlen;
  reg        c_o, c_u, c_d, c_lu1, c_sense, c_small;
  reg [15:0] cp_i;
  reg [31:0] cp_base;
  reg [31:0] cap;
  reg [31:0] q_chunk;
  integer i;

  initial begin
    rx_n = 0; rx_pend = 0; consume = 0; job_go = 0; tx_busy = 0; d_v = 0; d_l = 0; d_d = 0;
    st = S_IDLE; st_after = S_IDLE; delay = 0; ua = 2'b11;
    f_init = 0; f_bkops = 1; f_life = 0; f_fwdis = 0; w_fwdis = 0; init_cnt = 0;
    a_icc = 0; a_rtt = 2; a_extiid = 0; a_maxin = 8'h20; a_maxout = 8'h20; a_refclk = 8'h03; w_extiid = 0;
    for (i = 0; i < 256; i = i + 1) pb[i] = 8'h00;
  end

  // device initialization: fDeviceInit clears 1 ms (100000 clocks of 10 ns) after it was set
  always @(posedge clk) begin
    if (init_cnt != 0) begin
      init_cnt <= init_cnt - 32'd1;
      if (init_cnt == 32'd1) f_init <= 1'b0;
    end
  end

  task clear_pb;
    begin for (i = 0; i < 128; i = i + 1) pb[i] = 8'h00; end
  endtask

  task fill_desc(input [7:0] idn, input [7:0] idx);
    begin
      clear_pb;
      if (idn == 8'h00) begin
        pb[0] = 8'h59; pb[1] = 8'h00; pb[6] = 8'd2; pb[7] = 8'd4; pb[10] = 8'd1; pb[11] = 8'h7f; pb[13] = 8'd1;
        pb[16] = 8'h04; pb[17] = 8'h00; pb[20] = 8'd1; pb[21] = 8'd2; pb[26] = 8'h16; pb[27] = 8'h1a; pb[28] = 8'd4; pb[33] = 8'd32;
      end else begin
        pb[0] = 8'h2d; pb[1] = 8'h02; pb[2] = idx; pb[3] = 8'd1; pb[10] = 8'd12;
        // qLogicalBlockCount, bytes 0Bh..12h big endian: LU0 256 = 0x100, LU1 64 = 0x40
        if (idx == 8'd0) pb[17] = 8'h01; else pb[18] = 8'h40;
      end
    end
  endtask

  task fill_sense(input [7:0] key, input [7:0] asc);
    begin
      clear_pb;
      pb[1] = 8'd18; pb[2] = 8'h70; pb[4] = key; pb[9] = 8'd10; pb[14] = asc;
    end
  endtask

  task job(input [1:0] kind, input [15:0] words, input [31:0] base, input [3:0] after, input [15:0] dly);
    begin
      n_kind <= kind; n_words <= words; n_base <= base; st_after <= after; delay <= dly; st <= S_DELAY;
    end
  endtask

  // RESPONSE UPIU (Table 10.15) from the c_* registers
  task resp_hdr;
    begin
      txh[0] <= {c_tag, c_lun, 1'b0, c_o, c_u, c_d, 4'b0, 8'h21};
      txh[1] <= {c_status, 8'h00, c_b7[7:4], 4'h0, c_b4};
      txh[2] <= c_sense ? {8'h14, 8'h00, 8'h00, 8'h00} : 32'd0;
      txh[3] <= be32(c_resid);
      txh[4] <= 32'd0; txh[5] <= 32'd0; txh[6] <= 32'd0; txh[7] <= 32'd0;
    end
  endtask

  // DATA IN / READY TO TRANSFER header (Tables 10.23, 10.25)
  task xfer_hdr(input [7:0] code, input [31:0] dsl, input [31:0] off, input [31:0] cnt);
    begin
      txh[0] <= {c_tag, c_lun, 8'h00, code};
      txh[1] <= {8'h00, 8'h00, c_b7[7:4], 4'h0, c_b4[7:4], 4'h0};
      txh[2] <= {dsl[7:0], dsl[15:8], 8'h00, 8'h00};
      txh[3] <= be32(off); txh[4] <= be32(cnt);
      txh[5] <= 32'd0; txh[6] <= 32'd0; txh[7] <= 32'd0;
    end
  endtask

  always @(posedge clk) begin
    job_go <= 1'b0;
    consume <= 1'b0;
    case (st)
      S_IDLE: if (rx_pend) begin
        consume <= 1'b1;
        n_kind <= 2'd0; n_words <= 16'd0; n_base <= 32'd0;
        case (w_type)
          6'h00: begin                                                             // NOP OUT -> NOP IN
            txh[0] <= {w_tag, 8'h00, 8'h00, 8'h20};
            for (i = 1; i < 8; i = i + 1) txh[i] <= 32'd0;
            job(2'd0, 16'd0, 32'd0, S_IDLE, 16'd20);
          end
          6'h16: begin                                                             // QUERY REQUEST -> QUERY RESPONSE
            txh[0] <= {w_tag, 8'h00, 8'h00, 8'h36};
            txh[1] <= {qc_code, q_func, 16'h0000};
            txh[2] <= {qc_n[7:0], qc_n[15:8], 8'h00, 8'h00};
            txh[3] <= rxb[3];
            txh[4] <= (q_op == 8'h01 && qc_code == 8'h00) ? {qc_n[7:0], qc_n[15:8], 16'h0000} : 32'd0;
            txh[5] <= (q_op == 8'h03 && qc_code == 8'h00) ? be32(qc_val) : (q_op == 8'h05 && qc_code == 8'h00 && qc_flag) ? 32'h0100_0000 : 32'd0;
            txh[6] <= 32'd0; txh[7] <= 32'd0;
            if (q_op == 8'h01 && qc_code == 8'h00) fill_desc(q_idn, q_idx);
            if (qc_do_flag) begin
              case (q_idn)
                8'h01: begin f_init <= 1'b1; init_cnt <= 32'd100000; end
                8'h04: f_bkops <= (q_op == 8'h06) ? 1'b1 : (q_op == 8'h07) ? 1'b0 : ~f_bkops;
                8'h05: f_life <= (q_op == 8'h06) ? 1'b1 : (q_op == 8'h07) ? 1'b0 : ~f_life;
                8'h0b: begin f_fwdis <= (q_op == 8'h06) ? 1'b1 : (q_op == 8'h07) ? 1'b0 : ~f_fwdis; w_fwdis <= 1'b1; end
                default: ;
              endcase
            end
            if (qc_do_attr) begin
              case (q_idn)
                8'h03: a_icc <= q_val[7:0]; 8'h07: a_maxin <= q_val[7:0]; 8'h08: a_maxout <= q_val[7:0]; 8'h0a: a_refclk <= q_val[7:0];
                8'h0c: a_rtt <= q_val[7:0]; default: begin a_extiid <= q_val[7:0]; w_extiid <= 1'b1; end
              endcase
            end
            job((q_op == 8'h01 && qc_code == 8'h00) ? 2'd1 : 2'd0, (q_op == 8'h01 && qc_code == 8'h00) ? ((qc_n + 16'd3) >> 2) : 16'd0, 32'd0, S_IDLE, 16'd100);
          end
          6'h01: begin                                                             // COMMAND
            c_tag <= w_tag; c_lun <= w_lun; c_b4 <= w_b4; c_b7 <= w_b7; c_edtl <= w_edtl; c_lba <= w_lba; c_off <= 32'd0;
            c_o <= 1'b0; c_u <= 1'b0; c_d <= 1'b0; c_resid <= 32'd0; c_status <= 8'h00; c_sense <= 1'b0; c_small <= 1'b0; c_lu1 <= (w_lun == 8'd1);
            cap <= (w_lun == 8'd0) ? 32'd256 : 32'd64;
            c_total <= {16'd0, w_nblk} << 12;
            if (w_b4[3:0] != 4'h0 || w_lun > 8'd1) begin
              c_status <= 8'h02; c_sense <= 1'b1; fill_sense(8'h05, 8'h24); st <= S_RESP; delay <= 16'd50;
            end else if (((w_lun == 8'd0 && ua[0]) || (w_lun == 8'd1 && ua[1])) && w_op != 8'h12) begin
              if (w_lun == 8'd0) ua[0] <= 1'b0; else ua[1] <= 1'b0;
              c_status <= 8'h02; c_sense <= 1'b1; fill_sense(8'h06, 8'h29); st <= S_RESP; delay <= 16'd50;
            end else case (w_op)
              8'h00: begin st <= S_RESP; delay <= 16'd50; end                                                     // TEST UNIT READY
              8'h12: begin                                                                                        // INQUIRY
                clear_pb;
                pb[2] = 8'h06; pb[3] = 8'h02; pb[4] = 8'd31; pb[7] = 8'h02;
                pb[8] = "C"; pb[9] = "A"; pb[10] = "R"; pb[11] = "C"; pb[12] = "M"; pb[13] = "D"; pb[14] = "L"; pb[15] = "S";
                for (i = 16; i < 32; i = i + 1) pb[i] = " ";
                pb[16] = "U"; pb[17] = "F"; pb[18] = "S"; pb[19] = " "; pb[20] = "R"; pb[21] = "E"; pb[22] = "F";
                pb[32] = "1"; pb[33] = "."; pb[34] = "0"; pb[35] = "0";
                c_dlen <= (w_alloc < 16'd36) ? w_alloc : 16'd36;
                c_small <= 1'b1; st <= S_DIN; delay <= 16'd50;
              end
              8'h25: begin                                                                                        // READ CAPACITY (10)
                clear_pb;
                pb[3] = (w_lun == 8'd0) ? 8'd255 : 8'd63; pb[6] = 8'h10;
                c_dlen <= 16'd8; c_small <= 1'b1; st <= S_DIN; delay <= 16'd50;
              end
              8'h28: begin                                                                                        // READ (10)
                if ({16'd0, w_nblk} + w_lba > ((w_lun == 8'd0) ? 32'd256 : 32'd64)) begin
                  c_status <= 8'h02; c_sense <= 1'b1; fill_sense(8'h05, 8'h21); st <= S_RESP; delay <= 16'd50;
                end else begin
                  c_total <= ({16'd0, w_nblk} << 12) < w_edtl ? ({16'd0, w_nblk} << 12) : w_edtl;
                  if (({16'd0, w_nblk} << 12) < w_edtl) begin c_u <= 1'b1; c_resid <= w_edtl - ({16'd0, w_nblk} << 12); end
                  else if (({16'd0, w_nblk} << 12) > w_edtl) begin c_o <= 1'b1; c_resid <= ({16'd0, w_nblk} << 12) - w_edtl; end
                  st <= S_READ; delay <= 16'd50;
                end
              end
              8'h2a: begin                                                                                        // WRITE (10)
                if ({16'd0, w_nblk} + w_lba > ((w_lun == 8'd0) ? 32'd256 : 32'd64)) begin
                  c_status <= 8'h02; c_sense <= 1'b1; fill_sense(8'h05, 8'h21); st <= S_RESP; delay <= 16'd50;
                end else begin
                  c_total <= ({16'd0, w_nblk} << 12) < w_edtl ? ({16'd0, w_nblk} << 12) : w_edtl;
                  if (({16'd0, w_nblk} << 12) < w_edtl) begin c_u <= 1'b1; c_resid <= w_edtl - ({16'd0, w_nblk} << 12); end
                  else if (({16'd0, w_nblk} << 12) > w_edtl) begin c_o <= 1'b1; c_resid <= ({16'd0, w_nblk} << 12) - w_edtl; end
                  st <= S_RTT; delay <= 16'd50;
                end
              end
              default: begin c_status <= 8'h02; c_sense <= 1'b1; fill_sense(8'h05, 8'h20); st <= S_RESP; delay <= 16'd50; end
            endcase
          end
          default: ;
        endcase
      end
      // ---- wait for a latency, then go to the state whose code is in st_after (S_DELAY runs only for the jobs above)
      S_DELAY: begin
        if (delay != 16'd0) delay <= delay - 16'd1;
        else begin st <= S_LAUNCH; end
      end
      S_LAUNCH: begin
        job_kind <= n_kind; job_words <= n_words; job_base <= n_base; job_go <= 1'b1; st <= S_WAITTX;
      end
      S_WAITTX: if (!tx_busy && !job_go) st <= st_after;
      // ---- RESPONSE
      S_RESP: begin
        if (delay != 16'd0) delay <= delay - 16'd1;
        else begin
          resp_hdr;
          if (c_sense) begin n_kind <= 2'd1; n_words <= 16'd5; end else begin n_kind <= 2'd0; n_words <= 16'd0; end
          st_after <= S_IDLE; st <= S_LAUNCH;
        end
      end
      // ---- DATA IN of a small buffer (INQUIRY, READ CAPACITY), then RESPONSE
      S_DIN: begin
        if (delay != 16'd0) delay <= delay - 16'd1;
        else begin
          if ({16'd0, c_dlen} < c_edtl) begin c_u <= 1'b1; c_resid <= c_edtl - {16'd0, c_dlen}; end
          else if ({16'd0, c_dlen} > c_edtl) begin c_o <= 1'b1; c_resid <= {16'd0, c_dlen} - c_edtl; end
          xfer_hdr(8'h22, {16'd0, c_dlen}, 32'd0, {16'd0, c_dlen});
          n_kind <= 2'd1; n_words <= (c_dlen + 16'd3) >> 2; st_after <= S_RESP; delay <= 16'd0; st <= S_LAUNCH;
        end
      end
      // ---- READ: DATA IN UPIUs of at most 16 KiB (bMaxDataInSize 20h x 512), then the RESPONSE
      S_READ: begin
        if (delay != 16'd0) delay <= delay - 16'd1;
        else if (c_off >= c_total) begin st <= S_RESP; delay <= 16'd0; end
        else begin
          q_chunk = (c_total - c_off > 32'd16384) ? 32'd16384 : (c_total - c_off);
          xfer_hdr(8'h22, q_chunk, c_off, q_chunk);
          n_kind <= c_lu1 ? 2'd3 : 2'd2; n_words <= q_chunk[17:2]; n_base <= (c_lba << 10) + (c_off >> 2);
          c_off <= c_off + q_chunk; st_after <= S_READ; delay <= 16'd0; st <= S_LAUNCH;
        end
      end
      // ---- WRITE: one READY TO TRANSFER UPIU at a time (at most 16 KiB), then the DATA OUT UPIU, then the RESPONSE
      S_RTT: begin
        if (delay != 16'd0) delay <= delay - 16'd1;
        else if (c_off >= c_total) begin st <= S_RESP; delay <= 16'd20; end
        else begin
          q_chunk = (c_total - c_off > 32'd16384) ? 32'd16384 : (c_total - c_off);
          c_cnt <= q_chunk;
          xfer_hdr(8'h31, 32'd0, c_off, q_chunk);
          n_kind <= 2'd0; n_words <= 16'd0; n_base <= 32'd0; st_after <= S_WDATA; delay <= 16'd0; st <= S_LAUNCH;
        end
      end
      S_WDATA: if (rx_pend) begin
        consume <= 1'b1;
        if (w_type == 6'h02) begin
          // 10.7.13 rule 1: a DATA OUT UPIU must repeat the Data Buffer Offset and Data Transfer Count of its READY TO TRANSFER UPIU and carry that many bytes;
          // otherwise the command ends with CHECK CONDITION, ABORTED COMMAND and Flags.D = 1
          if (be32(rxb[3]) == c_off && be32(rxb[4]) == c_cnt && {rxb[2][23:16], rxb[2][31:24]} == c_cnt[15:0]) begin
            cp_i <= 16'd0; cp_base <= (c_lba << 10) + (be32(rxb[3]) >> 2); st <= S_WCOPY;
          end else begin
            c_status <= 8'h02; c_sense <= 1'b1; c_d <= 1'b1; c_o <= 1'b0; c_u <= 1'b0; c_resid <= 32'd0; fill_sense(8'h0b, 8'h00); st <= S_RESP; delay <= 16'd20;
          end
        end
      end
      S_WCOPY: begin
        if (cp_i < c_cnt[17:2]) begin
          if (c_lu1) mem1[cp_base + {16'd0, cp_i}] <= rxb[8 + cp_i]; else mem0[cp_base + {16'd0, cp_i}] <= rxb[8 + cp_i];
          cp_i <= cp_i + 16'd1;
        end else begin
          c_off <= c_off + c_cnt; st <= S_RTT; delay <= 16'd0;
        end
      end
      default: st <= S_IDLE;
    endcase
  end
endmodule
