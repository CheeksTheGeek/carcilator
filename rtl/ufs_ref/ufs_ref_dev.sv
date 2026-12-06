// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// UFS device, independent SystemVerilog reference, written from JESD220 UFS 4.0 clauses 7 (reset, power modes), 10 (UPIU), 11.3 (SCSI), 12.4
// (Normal RPMB) and 14 (flags, attributes, descriptors); no Rust model code is shared. It sits on the UniPro T_CO_SAP word stream (one 32-bit
// word per clock, a UPIU per message with EOM on its last word, byte 0 in bits 7:0 of word 0).
// Implemented: NOP; QUERY (descriptors DEVICE / UNIT / INTERCONNECT / GEOMETRY, six flags, seven attributes with the access properties of
// Tables 14.25 - 14.28); COMMAND on LU 0 and 1 (TEST UNIT READY, INQUIRY, REQUEST SENSE, REPORT LUNS, READ CAPACITY (10, 16), READ / WRITE
// (6, 10, 16), SYNCHRONIZE CACHE, VERIFY, MODE SENSE (10), START STOP UNIT) and on the well known logical units with their command lists; unit
// attention; DATA IN, READY TO TRANSFER (one outstanding), DATA OUT with the 10.7.13 rule 1 check, RESPONSE with residual flags; TASK MANAGEMENT
// (ABORT TASK, ABORT / CLEAR TASK SET, LOGICAL UNIT RESET, QUERY TASK, QUERY TASK SET); REJECT; RST_n detection (tRSTW 1 us, tRSTF 100 ns) and the
// reset defaults of Table 7.3; the power modes Active, UFS-Sleep, UFS-PowerDown, UFS-DeepSleep; Normal RPMB of region 0 (key programming, counter,
// authenticated write / read, result read) with HMAC SHA-256 computed here; a queue of eight received UPIUs (batches). Commands are processed one at
// a time (one READY TO TRANSFER outstanding). Not implemented: Secure Write Protect, RPMB Purge, Advanced RPMB, multi-frame RPMB messages.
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
  reg [31:0] rxb  [0:65535];    // eight received UPIUs of 8192 words
  reg [7:0]  pb   [0:1023];     // small payload buffer
  reg [31:0] txh  [0:7];        // header of the UPIU being sent
  reg [31:0] rqw  [0:127];      // RPMB request frame
  reg [31:0] rpw  [0:127];      // RPMB response frame
  reg [31:0] rdat [0:1023];     // RPMB data area: 16 blocks of 256 bytes
  reg [31:0] kw   [0:7];        // RPMB authentication key
  reg [31:0] sm   [0:127];      // SHA-256 message words
  reg [31:0] sw   [0:63];       // SHA-256 message schedule
  reg [31:0] sk   [0:63];       // SHA-256 constants
  reg [31:0] sh   [0:7];        // SHA-256 chaining value

  function [31:0] be32(input [31:0] x);
    be32 = {x[7:0], x[15:8], x[23:16], x[31:24]};
  endfunction
  function [31:0] rotr(input [31:0] x, input [4:0] n);
    rotr = (x >> n) | (x << (6'd32 - {1'b0, n}));
  endfunction

  // ------------------------------------------------------------------------------------------------------------------ reset (7.1.2, Table 7.1)
  reg [15:0] low_cnt;
  reg        rst_ev;
  always @(posedge clk) begin
    rst_ev <= 1'b0;
    if (!rst_n) begin if (low_cnt != 16'hffff) low_cnt <= low_cnt + 16'd1; end
    else begin
      if (low_cnt >= 16'd100) rst_ev <= 1'b1;     // a pulse of 1 us or more is detected, one of 100 ns or less is filtered
      low_cnt <= 16'd0;
    end
  end

  // ------------------------------------------------------------------------------------------------------------------ receive (a queue of eight UPIUs)
  reg [12:0] rx_n;
  reg [2:0]  rx_slot, rd_slot, cur_slot;
  reg [3:0]  q_cnt;
  reg        consume;
  reg        deep;
  wire       rx_pend = (q_cnt != 4'd0);
  wire       rx_eom  = h_v && h_l && !deep;
  always @(posedge clk) begin
    if (rst_ev) begin rx_n <= 13'd0; rx_slot <= 3'd0; rd_slot <= 3'd0; q_cnt <= 4'd0; end
    else begin
      if (h_v && !deep) begin
        rxb[{rx_slot, rx_n}] <= h_d;
        if (h_l) begin rx_n <= 13'd0; rx_slot <= rx_slot + 3'd1; end
        else rx_n <= rx_n + 13'd1;
      end
      q_cnt <= q_cnt + {3'd0, rx_eom} - {3'd0, consume};
      if (consume) rd_slot <= rd_slot + 3'd1;
    end
  end

  // ------------------------------------------------------------------------------------------------------------------ transmit
  reg        job_go;
  reg [2:0]  job_kind;          // 0 header only, 1 payload from pb, 2 from mem0, 3 from mem1, 4 from rpw
  reg [15:0] job_words;
  reg [31:0] job_base;
  reg        tx_busy;
  reg [15:0] tx_idx;
  reg [2:0]  tx_kind;
  reg [15:0] tx_total;
  reg [31:0] tx_base;
  wire [15:0] pidx = tx_idx - 16'd8;
  wire [31:0] pb_word = {pb[{pidx[7:0], 2'd3}], pb[{pidx[7:0], 2'd2}], pb[{pidx[7:0], 2'd1}], pb[{pidx[7:0], 2'd0}]};
  always @(posedge clk) begin
    d_v <= 1'b0; d_l <= 1'b0;
    if (rst_ev) tx_busy <= 1'b0;
    else if (job_go) begin
      tx_busy <= 1'b1; tx_idx <= 16'd0; tx_kind <= job_kind; tx_total <= 16'd8 + job_words; tx_base <= job_base;
    end else if (tx_busy) begin
      d_v <= 1'b1;
      if (tx_idx < 16'd8) d_d <= txh[tx_idx[2:0]];
      else if (tx_kind == 3'd1) d_d <= pb_word;
      else if (tx_kind == 3'd2) d_d <= mem0[tx_base + {16'd0, pidx}];
      else if (tx_kind == 3'd3) d_d <= mem1[tx_base + {16'd0, pidx}];
      else d_d <= rpw[pidx[6:0]];
      d_l <= (tx_idx == tx_total - 16'd1);
      if (tx_idx == tx_total - 16'd1) tx_busy <= 1'b0;
      tx_idx <= tx_idx + 16'd1;
    end
  end

  // ------------------------------------------------------------------------------------------------------------------ fields of the UPIU at the head of the queue
  wire [31:0] r0 = rxb[{rd_slot, 13'd0}];
  wire [31:0] r1 = rxb[{rd_slot, 13'd1}];
  wire [31:0] r2 = rxb[{rd_slot, 13'd2}];
  wire [31:0] r3 = rxb[{rd_slot, 13'd3}];
  wire [31:0] r4 = rxb[{rd_slot, 13'd4}];
  wire [31:0] r5 = rxb[{rd_slot, 13'd5}];
  wire [31:0] r6 = rxb[{rd_slot, 13'd6}];
  wire [31:0] r7 = rxb[{rd_slot, 13'd7}];
  wire [7:0]  w_type8 = r0[7:0];
  wire [5:0]  w_type = r0[5:0];
  wire [7:0]  w_flags = r0[15:8];
  wire [7:0]  w_tag  = r0[31:24];
  wire [7:0]  w_lun  = r0[23:16];
  wire [7:0]  w_b4   = r1[7:0];
  wire [7:0]  w_b7   = r1[31:24];
  wire [7:0]  q_func = r1[23:16];
  wire [7:0]  q_op   = r3[7:0];
  wire [7:0]  q_idn  = r3[15:8];
  wire [7:0]  q_idx  = r3[23:16];
  wire [7:0]  q_sel  = r3[31:24];
  wire [15:0] q_len  = {r4[23:16], r4[31:24]};
  wire [31:0] q_val  = be32(r5);
  wire [31:0] w_edtl = be32(r3);
  wire [7:0]  w_op   = r4[7:0];
  wire [7:0]  c1 = r4[15:8], c2 = r4[23:16], c3 = r4[31:24], c4 = r5[7:0], c5 = r5[15:8], c6 = r5[23:16], c7 = r5[31:24], c8 = r6[7:0], c9 = r6[15:8], c10 = r6[23:16], c11 = r6[31:24], c12 = r7[7:0], c13 = r7[15:8];
  wire [15:0] w_alloc = {c3, c4};

  // ------------------------------------------------------------------------------------------------------------------ flags and attributes (Table 7.3, 14.25 - 14.28)
  reg        f_init, f_bkops, f_life, f_fwdis, w_fwdis;
  reg [31:0] init_cnt;
  reg [7:0]  a_icc, a_rtt, a_extiid, a_maxin, a_maxout, a_refclk, a_pm;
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
  reg [15:0] desc_size;
  always @* begin
    qc_code = 8'h00; qc_flag = 1'b0; qc_val = 32'd0; qc_n = 16'd0; qc_do_flag = 1'b0; qc_do_attr = 1'b0;
    flag_known = (q_idn == 8'h01 || q_idn == 8'h04 || q_idn == 8'h05 || q_idn == 8'h06 || q_idn == 8'h09 || q_idn == 8'h0b);
    attr_known = (q_idn == 8'h02 || q_idn == 8'h03 || q_idn == 8'h07 || q_idn == 8'h08 || q_idn == 8'h0a || q_idn == 8'h0c || q_idn == 8'h2a);
    desc_known = (q_idn == 8'h00 || q_idn == 8'h02 || q_idn == 8'h04 || q_idn == 8'h07);
    case (q_idn) 8'h00: desc_size = 16'h59; 8'h02: desc_size = 16'h2d; 8'h04: desc_size = 16'd6; default: desc_size = 16'h57; endcase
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
              8'h02: qc_val = {24'd0, a_pm}; 8'h03: qc_val = {24'd0, a_icc}; 8'h07: qc_val = {24'd0, a_maxin}; 8'h08: qc_val = {24'd0, a_maxout};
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
          else if ((q_idn != 8'h02 && q_idx != 8'h00) || (q_idn == 8'h02 && q_idx > 8'h01)) qc_code = 8'hfc;
          else if (q_sel != 8'h00) qc_code = 8'hfb;
          else if (q_len == 16'd0) qc_code = 8'hf9;
          else qc_n = (q_len < desc_size) ? q_len : desc_size;
        end
        8'h02: qc_code = 8'hf7;
        default: qc_code = 8'h00;
      endcase
    end
  end

  // ------------------------------------------------------------------------------------------------------------------ control
  localparam S_IDLE = 5'd0, S_DELAY = 5'd1, S_LAUNCH = 5'd2, S_WAITTX = 5'd3, S_RESP = 5'd4, S_DIN = 5'd5, S_READ = 5'd6, S_RTT = 5'd7, S_WDATA = 5'd8, S_WCOPY = 5'd9,
             S_DEEP = 5'd10, S_RPMB = 5'd11, S_HMAC = 5'd12, S_RPMBDONE = 5'd13, S_TMOUT = 5'd14;
  reg [4:0]  st, st_after;
  reg [15:0] delay;
  reg [2:0]  n_kind;
  reg [15:0] n_words;
  reg [31:0] n_base;
  reg [1:0]  ua;            // logical units 0 and 1: unit attention condition pending
  reg [3:0]  wua;           // well known logical units 81h, D0h, B0h, C4h
  // the command being processed
  reg [7:0]  c_tag, c_lun, c_b4, c_b7, c_status, c_key, c_resp;
  reg [31:0] c_edtl, c_lba, c_total, c_off, c_resid, c_cnt;
  reg [15:0] c_dlen;
  reg        c_o, c_u, c_d, c_lu1, c_sense, c_small, c_r, c_w, c_rpmb;
  reg [15:0] cp_i;
  reg [31:0] cp_base;
  reg [31:0] q_chunk, dn;
  reg [31:0] c_nblk;
  reg [7:0]  c_wl;          // index of the well known logical unit of the command (0 none)
  // power modes (Table 7.10) and task management
  reg [7:0]  pm_post;
  reg [31:0] pm_cnt;
  reg [31:0] busy_cnt;
  reg        deep_pend;
  reg [7:0]  tm_service;
  reg [7:0]  tm_tag, tm_lun, tm_func, tm_b4, tm_b7;
  reg        wr_open;       // a write waits for its DATA OUT UPIU
  integer i;

  // RPMB
  reg        rk_set;
  reg [31:0] rk_counter;
  reg        rp_valid;
  reg [15:0] rr_typ, rr_addr, rr_cnt, rr_res;
  reg [31:0] rr_counter;
  reg [3:0]  rs;            // RPMB micro states
  reg [3:0]  hm_step;       // HMAC micro states
  reg        hm_go, hm_ok, hm_cmp, hm_wait;
  reg [1:0]  hm_what;       // 0 verify the request MAC, 1 seal the response
  reg [3:0]  rs_after;

  // SHA-256
  reg [7:0]  sha_st;
  reg        sha_go, sha_done;
  reg [6:0]  sha_t;
  reg [6:0]  sha_blk, sha_nblk;
  reg [31:0] va, vb, vc, vd, ve, vf, vg, vh, t1, t2;

  initial begin
    sk[0] = 32'h428a2f98;
    sk[1] = 32'h71374491;
    sk[2] = 32'hb5c0fbcf;
    sk[3] = 32'he9b5dba5;
    sk[4] = 32'h3956c25b;
    sk[5] = 32'h59f111f1;
    sk[6] = 32'h923f82a4;
    sk[7] = 32'hab1c5ed5;
    sk[8] = 32'hd807aa98;
    sk[9] = 32'h12835b01;
    sk[10] = 32'h243185be;
    sk[11] = 32'h550c7dc3;
    sk[12] = 32'h72be5d74;
    sk[13] = 32'h80deb1fe;
    sk[14] = 32'h9bdc06a7;
    sk[15] = 32'hc19bf174;
    sk[16] = 32'he49b69c1;
    sk[17] = 32'hefbe4786;
    sk[18] = 32'h0fc19dc6;
    sk[19] = 32'h240ca1cc;
    sk[20] = 32'h2de92c6f;
    sk[21] = 32'h4a7484aa;
    sk[22] = 32'h5cb0a9dc;
    sk[23] = 32'h76f988da;
    sk[24] = 32'h983e5152;
    sk[25] = 32'ha831c66d;
    sk[26] = 32'hb00327c8;
    sk[27] = 32'hbf597fc7;
    sk[28] = 32'hc6e00bf3;
    sk[29] = 32'hd5a79147;
    sk[30] = 32'h06ca6351;
    sk[31] = 32'h14292967;
    sk[32] = 32'h27b70a85;
    sk[33] = 32'h2e1b2138;
    sk[34] = 32'h4d2c6dfc;
    sk[35] = 32'h53380d13;
    sk[36] = 32'h650a7354;
    sk[37] = 32'h766a0abb;
    sk[38] = 32'h81c2c92e;
    sk[39] = 32'h92722c85;
    sk[40] = 32'ha2bfe8a1;
    sk[41] = 32'ha81a664b;
    sk[42] = 32'hc24b8b70;
    sk[43] = 32'hc76c51a3;
    sk[44] = 32'hd192e819;
    sk[45] = 32'hd6990624;
    sk[46] = 32'hf40e3585;
    sk[47] = 32'h106aa070;
    sk[48] = 32'h19a4c116;
    sk[49] = 32'h1e376c08;
    sk[50] = 32'h2748774c;
    sk[51] = 32'h34b0bcb5;
    sk[52] = 32'h391c0cb3;
    sk[53] = 32'h4ed8aa4a;
    sk[54] = 32'h5b9cca4f;
    sk[55] = 32'h682e6ff3;
    sk[56] = 32'h748f82ee;
    sk[57] = 32'h78a5636f;
    sk[58] = 32'h84c87814;
    sk[59] = 32'h8cc70208;
    sk[60] = 32'h90befffa;
    sk[61] = 32'ha4506ceb;
    sk[62] = 32'hbef9a3f7;
    sk[63] = 32'hc67178f2;
  end

  initial begin
    rx_n = 0; rx_slot = 0; rd_slot = 0; cur_slot = 0; q_cnt = 0; consume = 0; job_go = 0; tx_busy = 0; d_v = 0; d_l = 0; d_d = 0; low_cnt = 0; rst_ev = 0; deep = 0;
    st = S_IDLE; st_after = S_IDLE; delay = 0; ua = 2'b11; wua = 4'b1111;
    f_init = 0; f_bkops = 1; f_life = 0; f_fwdis = 0; w_fwdis = 0; init_cnt = 0;
    a_icc = 0; a_rtt = 2; a_extiid = 0; a_maxin = 8'h20; a_maxout = 8'h20; a_refclk = 8'h03; w_extiid = 0; a_pm = 8'h11;
    pm_post = 8'h11; pm_cnt = 0; busy_cnt = 0; deep_pend = 0; wr_open = 0;
    rk_set = 0; rk_counter = 0; rp_valid = 0; rs = 0; hm_step = 0; hm_go = 0; hm_wait = 0; sha_st = 0; sha_go = 0; sha_done = 0;
    for (i = 0; i < 1024; i = i + 1) pb[i] = 8'h00;
    for (i = 0; i < 1024; i = i + 1) rdat[i] = 32'd0;
    for (i = 0; i < 8; i = i + 1) kw[i] = 32'd0;
  end

  // device initialization: fDeviceInit clears 1 ms (100000 clocks of 10 ns) after it was set
  always @(posedge clk) begin
    if (rst_ev) init_cnt <= 32'd0;
    else if (init_cnt != 0) begin
      init_cnt <= init_cnt - 32'd1;
      if (init_cnt == 32'd1) f_init <= 1'b0;
    end
  end

  // ------------------------------------------------------------------------------------------------------------------ SHA-256 (FIPS 180-4), message in sm[], sha_nblk blocks
  always @(posedge clk) begin
    sha_done <= 1'b0;
    case (sha_st)
      8'd0: if (sha_go) begin
        sh[0] <= 32'h6a09e667; sh[1] <= 32'hbb67ae85; sh[2] <= 32'h3c6ef372; sh[3] <= 32'ha54ff53a;
        sh[4] <= 32'h510e527f; sh[5] <= 32'h9b05688c; sh[6] <= 32'h1f83d9ab; sh[7] <= 32'h5be0cd19;
        sha_blk <= 7'd0; sha_t <= 7'd0; sha_st <= 8'd1;
      end
      8'd1: begin                                           // load the block
        if (sha_t < 7'd16) begin sw[sha_t[5:0]] <= sm[{sha_blk[2:0], 4'd0} + {25'd0, sha_t[3:0]}]; sha_t <= sha_t + 7'd1; end
        else begin sha_t <= 7'd16; sha_st <= 8'd2; end
      end
      8'd2: begin                                           // message schedule
        if (sha_t < 7'd64) begin
          sw[sha_t[5:0]] <= (rotr(sw[sha_t[5:0] - 6'd2], 5'd17) ^ rotr(sw[sha_t[5:0] - 6'd2], 5'd19) ^ (sw[sha_t[5:0] - 6'd2] >> 10)) + sw[sha_t[5:0] - 6'd7] +
                            (rotr(sw[sha_t[5:0] - 6'd15], 5'd7) ^ rotr(sw[sha_t[5:0] - 6'd15], 5'd18) ^ (sw[sha_t[5:0] - 6'd15] >> 3)) + sw[sha_t[5:0] - 6'd16];
          sha_t <= sha_t + 7'd1;
        end else begin
          va <= sh[0]; vb <= sh[1]; vc <= sh[2]; vd <= sh[3]; ve <= sh[4]; vf <= sh[5]; vg <= sh[6]; vh <= sh[7]; sha_t <= 7'd0; sha_st <= 8'd3;
        end
      end
      8'd3: begin                                           // 64 rounds
        if (sha_t < 7'd64) begin
          t1 = vh + (rotr(ve, 5'd6) ^ rotr(ve, 5'd11) ^ rotr(ve, 5'd25)) + ((ve & vf) ^ (~ve & vg)) + sk[sha_t[5:0]] + sw[sha_t[5:0]];
          t2 = (rotr(va, 5'd2) ^ rotr(va, 5'd13) ^ rotr(va, 5'd22)) + ((va & vb) ^ (va & vc) ^ (vb & vc));
          vh <= vg; vg <= vf; vf <= ve; ve <= vd + t1; vd <= vc; vc <= vb; vb <= va; va <= t1 + t2;
          sha_t <= sha_t + 7'd1;
        end else sha_st <= 8'd4;
      end
      8'd4: begin
        sh[0] <= sh[0] + va; sh[1] <= sh[1] + vb; sh[2] <= sh[2] + vc; sh[3] <= sh[3] + vd;
        sh[4] <= sh[4] + ve; sh[5] <= sh[5] + vf; sh[6] <= sh[6] + vg; sh[7] <= sh[7] + vh;
        sha_blk <= sha_blk + 7'd1; sha_t <= 7'd0;
        if (sha_blk + 7'd1 == sha_nblk) begin sha_done <= 1'b1; sha_st <= 8'd0; end
        else sha_st <= 8'd1;
      end
      default: sha_st <= 8'd0;
    endcase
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
      end else if (idn == 8'h04) begin
        pb[0] = 8'd6; pb[1] = 8'h04; pb[2] = 8'h02; pb[3] = 8'h00; pb[4] = 8'h05; pb[5] = 8'h00;       // UniPro 2.00, M-PHY 5.00 (Table 14.17)
      end else if (idn == 8'h07) begin
        pb[0] = 8'h57; pb[1] = 8'h07; pb[10] = 8'h0a; pb[11] = 8'h00;                                   // qTotalRawDeviceCapacity: 320 blocks of 4096 bytes in 512 byte units
        pb[12] = 8'd8; pb[21] = 8'h20; pb[22] = 8'h20; pb[23] = 8'd1;                                    // bMaxNumberLU, bMaxInBufferSize, bMaxOutBufferSize, bRPMB_ReadWriteSize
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

  task job(input [2:0] kind, input [15:0] words, input [31:0] base, input [4:0] after, input [15:0] dly);
    begin
      n_kind <= kind; n_words <= words; n_base <= base; st_after <= after; delay <= dly; st <= S_DELAY;
    end
  endtask

  // RESPONSE UPIU (Table 10.15) from the c_* registers
  task resp_hdr;
    begin
      txh[0] <= {c_tag, c_lun, 1'b0, c_o, c_u, c_d, 4'b0, 8'h21};
      txh[1] <= {c_status, c_resp, c_b7[7:4], 4'h0, c_b4};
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

  // a CHECK CONDITION response with sense key / ASC
  task cc(input [7:0] key, input [7:0] asc);
    begin
      c_status <= 8'h02; c_sense <= 1'b1; fill_sense(key, asc); st <= S_RESP; delay <= 16'd50;
    end
  endtask

  // a response with GOOD status and the data buffer pb (c_dlen bytes), residual flags from the Expected Data Transfer Length
  task good_data(input [15:0] len);
    begin
      c_dlen <= len; c_small <= 1'b1; st <= S_DIN; delay <= 16'd50;
    end
  endtask

  // reset of the device (Table 7.3): `power` = 1 for a power on reset
  task do_reset(input power);
    begin
      f_init <= 1'b0; f_bkops <= 1'b1; f_life <= 1'b0; a_icc <= 8'd0; a_pm <= 8'h11; pm_post <= 8'h11; pm_cnt <= 32'd0; busy_cnt <= 32'd0; deep_pend <= 1'b0;
      if (power) begin
        f_fwdis <= 1'b0; w_fwdis <= 1'b0; a_rtt <= 8'd2; a_maxin <= 8'h20; a_maxout <= 8'h20; a_refclk <= 8'h03; a_extiid <= 8'd0; w_extiid <= 1'b0;
      end
      ua <= 2'b11; wua <= 4'b1111; st <= S_IDLE; deep <= 1'b0; wr_open <= 1'b0; rp_valid <= 1'b0; rs <= 4'd0; hm_step <= 4'd0; hm_go <= 1'b0;
      consume <= 1'b0; job_go <= 1'b0;
    end
  endtask

  // index of a well known logical unit: 81h 0, D0h 1, B0h 2, C4h 3, others 4
  function [2:0] wl_of(input [7:0] l);
    begin
      case (l) 8'h81: wl_of = 3'd0; 8'hd0: wl_of = 3'd1; 8'hb0: wl_of = 3'd2; 8'hc4: wl_of = 3'd3; default: wl_of = 3'd4; endcase
    end
  endfunction

  // the opcodes of Table 11.1
  function known(input [7:0] o);
    begin
      known = (o == 8'h00 || o == 8'h03 || o == 8'h04 || o == 8'h08 || o == 8'h0a || o == 8'h12 || o == 8'h1b || o == 8'h1d || o == 8'h25 || o == 8'h28 || o == 8'h2a ||
               o == 8'h2f || o == 8'h34 || o == 8'h35 || o == 8'h3b || o == 8'h3c || o == 8'h42 || o == 8'h55 || o == 8'h5a || o == 8'h88 || o == 8'h8a || o == 8'h90 ||
               o == 8'h91 || o == 8'h9e || o == 8'ha0 || o == 8'ha2 || o == 8'hb5);
    end
  endfunction

  // the opcodes a well known logical unit accepts (Table 10.64)
  function wl_ok(input [2:0] w, input [7:0] o);
    begin
      case (w)
        3'd0: wl_ok = (o == 8'h12 || o == 8'h03 || o == 8'ha0);
        3'd1: wl_ok = (o == 8'h12 || o == 8'h03 || o == 8'h00 || o == 8'h1b || o == 8'h04 || o == 8'ha0);
        3'd2: wl_ok = (o == 8'h12 || o == 8'h03 || o == 8'h00 || o == 8'h08 || o == 8'h28 || o == 8'h88 || o == 8'h3c);
        default: wl_ok = (o == 8'h12 || o == 8'h03 || o == 8'h00 || o == 8'ha2 || o == 8'hb5);
      endcase
    end
  endfunction

  // ---- the command decode at the head of the queue, shared by READ and WRITE
  reg [31:0] x_lba;
  reg [31:0] x_n;
  reg        x_bad_group;
  always @* begin
    x_bad_group = 1'b0;
    case (w_op)
      8'h08, 8'h0a: begin x_lba = {11'd0, c1[4:0], c2, c3}; x_n = (c4 == 8'd0) ? 32'd256 : {24'd0, c4}; end
      8'h88, 8'h8a: begin x_lba = {c6, c7, c8, c9}; x_n = {c10, c11, c12, c13}; end
      default: begin x_lba = {c2, c3, c4, c5}; x_n = {16'd0, c7, c8}; x_bad_group = (c6[4:0] >= 5'd16); end
    endcase
  end

  // RESPONSE frame pieces of the RPMB response (word / byte helpers)
  task rp_set_fields(input [15:0] typ, input [15:0] cnt, input [15:0] addr, input [15:0] res, input [31:0] ctr);
    begin
      rpw[125] <= be32(ctr);
      rpw[126] <= {cnt[7:0], cnt[15:8], addr[7:0], addr[15:8]};
      rpw[127] <= {typ[7:0], typ[15:8], res[7:0], res[15:8]};
    end
  endtask

  // build the HMAC SHA-256 input in sm[] from bytes 228..511 of `which` (0 request, 1 response) with the key; `outer` 0 inner hash, 1 outer
  task hm_build(input which, input outer);
    begin
      for (i = 0; i < 8; i = i + 1) begin
        sm[i]     = kw[i] ^ (outer ? 32'h5c5c5c5c : 32'h36363636);
        sm[8 + i] = outer ? 32'h5c5c5c5c : 32'h36363636;
      end
      if (!outer) begin
        for (i = 0; i < 71; i = i + 1) sm[16 + i] = be32(which ? rpw[57 + i] : rqw[57 + i]);
        sm[87] = 32'h80000000;
        for (i = 88; i < 94; i = i + 1) sm[i] = 32'd0;
        sm[94] = 32'd0; sm[95] = 32'd2784;
        sha_nblk <= 7'd6;
      end else begin
        for (i = 0; i < 8; i = i + 1) sm[16 + i] = sh[i];
        sm[24] = 32'h80000000;
        for (i = 25; i < 30; i = i + 1) sm[i] = 32'd0;
        sm[30] = 32'd0; sm[31] = 32'd768;
        sha_nblk <= 7'd2;
      end
    end
  endtask

  always @(posedge clk) begin
    job_go <= 1'b0;
    consume <= 1'b0;
    sha_go <= 1'b0;
    if (rst_ev) do_reset(1'b0);
    else begin
    if (pm_cnt != 32'd0) begin
      pm_cnt <= pm_cnt - 32'd1;
      if (pm_cnt == 32'd1) a_pm <= pm_post;
    end
    if (busy_cnt != 32'd0) busy_cnt <= busy_cnt - 32'd1;
    case (st)
      S_IDLE: if (rx_pend && !consume && (busy_cnt == 32'd0 || w_type == 6'h00 || w_type == 6'h04)) begin
        consume <= 1'b1; cur_slot <= rd_slot;
        n_kind <= 3'd0; n_words <= 16'd0; n_base <= 32'd0;
        if (w_type8[7:6] != 2'b00 || w_type[5] || !(w_type == 6'h00 || w_type == 6'h01 || w_type == 6'h02 || w_type == 6'h04 || w_type == 6'h16)) begin
          // REJECT (Table 10.58): Response 01h, Basic Header Status 01h
          txh[0] <= {w_tag, w_lun, 8'h00, 8'h3f};
          txh[1] <= {8'h00, 8'h01, w_b7[7:4], 4'h0, w_b4[7:4], 4'h0};
          txh[2] <= 32'd0; txh[3] <= 32'h0000_0001; txh[4] <= 32'd0; txh[5] <= 32'd0; txh[6] <= 32'd0; txh[7] <= 32'd0;
          job(3'd0, 16'd0, 32'd0, S_IDLE, 16'd20);
        end else case (w_type)
          6'h00: begin                                                             // NOP OUT -> NOP IN
            txh[0] <= {w_tag, 8'h00, 8'h00, 8'h20};
            for (i = 1; i < 8; i = i + 1) txh[i] <= 32'd0;
            job(3'd0, 16'd0, 32'd0, S_IDLE, 16'd20);
          end
          6'h16: begin                                                             // QUERY REQUEST -> QUERY RESPONSE
            txh[0] <= {w_tag, 8'h00, 8'h00, 8'h36};
            txh[1] <= {qc_code, q_func, 16'h0000};
            txh[2] <= {qc_n[7:0], qc_n[15:8], 8'h00, 8'h00};
            txh[3] <= r3;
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
            job((q_op == 8'h01 && qc_code == 8'h00) ? 3'd1 : 3'd0, (q_op == 8'h01 && qc_code == 8'h00) ? ((qc_n + 16'd3) >> 2) : 16'd0, 32'd0, S_IDLE, 16'd100);
          end
          6'h04: begin                                                             // TASK MANAGEMENT REQUEST -> TASK MANAGEMENT RESPONSE (10.7.6)
            tm_func = r1[23:16]; tm_lun = r3[31:24]; tm_tag = r4[31:24];
            if (!(r1[23:16] == 8'h01 || r1[23:16] == 8'h02 || r1[23:16] == 8'h04 || r1[23:16] == 8'h08 || r1[23:16] == 8'h80 || r1[23:16] == 8'h81)) tm_service = 8'h05;
            else if (!(r3[31:24] == 8'h00 || r3[31:24] == 8'h01 || r3[31:24] == 8'h81 || r3[31:24] == 8'hd0 || r3[31:24] == 8'hb0 || r3[31:24] == 8'hc4)) tm_service = 8'h09;
            else tm_service = 8'h00;
            if (r3[31:24] == 8'h01 && r1[23:16] == 8'h08 && tm_service == 8'h00) ua[1] <= 1'b1;      // LOGICAL UNIT RESET: unit attention on that unit only
            if (r3[31:24] == 8'h00 && r1[23:16] == 8'h08 && tm_service == 8'h00) ua[0] <= 1'b1;
            txh[0] <= {w_tag, w_lun, 8'h00, 8'h24};
            txh[1] <= {8'h00, 8'h00, w_b7[7:4], 4'h0, w_b4[7:4], 4'h0};
            txh[2] <= 32'd0; txh[3] <= {tm_service, 24'd0}; txh[4] <= 32'd0; txh[5] <= 32'd0; txh[6] <= 32'd0; txh[7] <= 32'd0;
            job(3'd0, 16'd0, 32'd0, S_IDLE, 16'd20);
          end
          6'h01: begin                                                             // COMMAND
            c_tag <= w_tag; c_lun <= w_lun; c_b4 <= w_b4; c_b7 <= w_b7; c_edtl <= w_edtl; c_lba <= x_lba; c_off <= 32'd0; c_nblk <= x_n;
            c_o <= 1'b0; c_u <= 1'b0; c_d <= 1'b0; c_resid <= 32'd0; c_status <= 8'h00; c_sense <= 1'b0; c_small <= 1'b0; c_lu1 <= (w_lun == 8'd1); c_resp <= 8'h00;
            c_r <= w_flags[6]; c_w <= w_flags[5]; c_rpmb <= 1'b0; c_wl <= {5'd0, wl_of(w_lun)};
            if (w_b4[3:0] != 4'h0) begin
              // 10.7.10: an incorrect Command Set Type: RESPONSE with Response 01h and an empty data segment
              c_status <= 8'h02; c_resp <= 8'h01; st <= S_RESP; delay <= 16'd50;
            end else if (!(w_lun == 8'd0 || w_lun == 8'd1 || wl_of(w_lun) != 3'd4)) begin
              cc(8'h05, 8'h24);
            end else if (((w_lun == 8'd0 && ua[0]) || (w_lun == 8'd1 && ua[1]) || (wl_of(w_lun) != 3'd4 && wua[wl_of(w_lun)])) && w_op != 8'h12 && w_op != 8'ha0 && w_op != 8'h03) begin
              if (w_lun == 8'd0) ua[0] <= 1'b0; else if (w_lun == 8'd1) ua[1] <= 1'b0; else wua[wl_of(w_lun)] <= 1'b0;
              cc(8'h06, 8'h29);
            end else if ((a_pm == 8'h22 || a_pm == 8'h33) && w_op != 8'h03 && !(w_lun == 8'hd0 && w_op == 8'h1b)) begin
              cc(8'h02, 8'h00);
            end else if (wl_of(w_lun) != 3'd4 && !wl_ok(wl_of(w_lun), w_op)) begin
              cc(8'h05, 8'h20);
            end else if (!known(w_op)) begin
              cc(8'h05, 8'h20);
            end else case (w_op)
              8'h00, 8'h1d, 8'h2f, 8'h34, 8'h35, 8'h91, 8'h04, 8'h3b, 8'h42, 8'h55: begin st <= S_RESP; delay <= 16'd50; end   // TUR, SEND DIAGNOSTIC, VERIFY, PRE-FETCH, SYNCHRONIZE CACHE, FORMAT UNIT, ...
              8'h12: begin                                                                                        // INQUIRY
                clear_pb;
                pb[0] = (wl_of(w_lun) != 3'd4) ? 8'h1e : 8'h00;
                pb[2] = 8'h06; pb[3] = 8'h02; pb[4] = 8'd31; pb[7] = 8'h02;
                pb[8] = "C"; pb[9] = "A"; pb[10] = "R"; pb[11] = "C"; pb[12] = "M"; pb[13] = "D"; pb[14] = "L"; pb[15] = "S";
                for (i = 16; i < 32; i = i + 1) pb[i] = " ";
                pb[16] = "U"; pb[17] = "F"; pb[18] = "S"; pb[19] = " "; pb[20] = "R"; pb[21] = "E"; pb[22] = "F";
                pb[32] = "1"; pb[33] = "."; pb[34] = "0"; pb[35] = "0";
                good_data((w_alloc < 16'd36) ? w_alloc : 16'd36);
              end
              8'h25, 8'h9e: begin                                                                                 // READ CAPACITY (10), (16)
                if (wl_of(w_lun) != 3'd4) cc(8'h05, 8'h20);
                else begin
                  clear_pb;
                  if (w_op == 8'h25) begin
                    pb[3] = (w_lun == 8'd0) ? 8'd255 : 8'd63; pb[6] = 8'h10;
                    good_data(16'd8);
                  end else begin
                    pb[7] = (w_lun == 8'd0) ? 8'd255 : 8'd63; pb[10] = 8'h10;
                    good_data(((c10 == 8'd0 && c11 == 8'd0 && c12 == 8'd0 && c13 < 8'd32) ? {8'd0, c13} : 16'd32));
                  end
                end
              end
              8'ha0: begin                                                                                        // REPORT LUNS
                if (c2 > 8'd2) cc(8'h05, 8'h24);
                else begin
                  clear_pb;
                  // LU entries (00h, LUN) then the well known units (C1h, W-LUN & 7Fh)
                  i = 8;
                  if (c2 != 8'd1) begin pb[i + 1] = 8'd0; i = i + 8; pb[i + 1] = 8'd1; i = i + 8; end
                  if (c2 != 8'd0) begin
                    pb[i] = 8'hc1; pb[i + 1] = 8'h01; i = i + 8; pb[i] = 8'hc1; pb[i + 1] = 8'h50; i = i + 8;
                    pb[i] = 8'hc1; pb[i + 1] = 8'h30; i = i + 8; pb[i] = 8'hc1; pb[i + 1] = 8'h44; i = i + 8;
                  end
                  pb[3] = i - 8;
                  good_data(({c6, c7} != 16'd0) ? i[15:0] : ((i[15:0] < {c8, c9}) ? i[15:0] : {c8, c9}));
                end
              end
              8'h03: begin                                                                                        // REQUEST SENSE
                clear_pb;
                pb[0] = 8'h70; pb[7] = 8'd10;
                if ((w_lun == 8'd0 && ua[0]) || (w_lun == 8'd1 && ua[1]) || (wl_of(w_lun) != 3'd4 && wua[wl_of(w_lun)])) begin
                  if (w_lun == 8'd0) ua[0] <= 1'b0; else if (w_lun == 8'd1) ua[1] <= 1'b0; else wua[wl_of(w_lun)] <= 1'b0;
                  pb[2] = 8'h06; pb[12] = 8'h29;
                end
                good_data((c4 < 8'd18) ? {8'd0, c4} : 16'd18);
              end
              8'h5a: begin clear_pb; pb[1] = 8'd6; good_data(16'd8); end                                          // MODE SENSE (10)
              8'h1b: begin                                                                                        // START STOP UNIT (7.4)
                if (w_lun != 8'hd0) begin st <= S_RESP; delay <= 16'd50; end
                else if (c4[7:4] == 4'd4 && !c1[0] && (a_pm == 8'h11 || a_pm == 8'h00 || a_pm == 8'h22)) begin
                  deep_pend <= 1'b1; st <= S_RESP; delay <= 16'd10000;                                           // UFS-DeepSleep: answered when reached, then silent until a reset
                end else if ((c4[7:4] >= 4'd1 && c4[7:4] <= 4'd3) && ((a_pm == 8'h11 || a_pm == 8'h00 || a_pm == 8'h22) || (a_pm == 8'h33 && c4[7:4] != 4'd2))) begin
                  a_pm <= (c4[7:4] == 4'd1) ? 8'h10 : (c4[7:4] == 4'd2) ? 8'h20 : 8'h30;
                  pm_post <= (c4[7:4] == 4'd1) ? 8'h11 : (c4[7:4] == 4'd2) ? 8'h22 : 8'h33;
                  pm_cnt <= 32'd10000; busy_cnt <= 32'd10000;
                  st <= S_RESP; delay <= c1[0] ? 16'd50 : 16'd10000;
                end else cc(8'h05, 8'h24);
              end
              8'h08, 8'h28, 8'h88: begin                                                                          // READ (6, 10, 16)
                if (wl_of(w_lun) != 3'd4) cc(8'h02, 8'h00);                                                       // the Boot W-LUN is not mapped
                else if (x_bad_group) cc(8'h05, 8'h24);
                else if (x_n + x_lba > ((w_lun == 8'd0) ? 32'd256 : 32'd64)) cc(8'h05, 8'h21);
                else if (x_n == 32'd0) begin st <= S_RESP; delay <= 16'd50; end
                else begin
                  // a READ without Flags.R moves no data and reports no residual
                  c_total <= !w_flags[6] ? 32'd0 : ((x_n << 12) < w_edtl) ? (x_n << 12) : w_edtl;
                  if (w_flags[6] && (x_n << 12) < w_edtl) begin c_u <= 1'b1; c_resid <= w_edtl - (x_n << 12); end
                  else if (w_flags[6] && (x_n << 12) > w_edtl) begin c_o <= 1'b1; c_resid <= (x_n << 12) - w_edtl; end
                  st <= S_READ; delay <= 16'd50;
                end
              end
              8'h0a, 8'h2a, 8'h8a: begin                                                                          // WRITE (6, 10, 16)
                if (wl_of(w_lun) != 3'd4) cc(8'h05, 8'h20);
                else if (x_bad_group) cc(8'h05, 8'h24);
                else if (x_n + x_lba > ((w_lun == 8'd0) ? 32'd256 : 32'd64)) cc(8'h05, 8'h21);
                else if (x_n == 32'd0 || !w_flags[5]) begin st <= S_RESP; delay <= 16'd50; end
                else begin
                  c_total <= ((x_n << 12) < w_edtl) ? (x_n << 12) : w_edtl;
                  if ((x_n << 12) < w_edtl) begin c_u <= 1'b1; c_resid <= w_edtl - (x_n << 12); end
                  else if ((x_n << 12) > w_edtl) begin c_o <= 1'b1; c_resid <= (x_n << 12) - w_edtl; end
                  st <= S_RTT; delay <= 16'd50;
                end
              end
              8'ha2, 8'hb5: begin                                                                                 // SECURITY PROTOCOL IN / OUT (12.4.6)
                if (c1 != 8'hec || c2 != 8'h00 || c3 != 8'h01 || ({c6, c7, c8, c9} & 32'h1ff) != 32'd0) cc(8'h05, 8'h24);
                else if (w_op == 8'ha2) begin
                  // SECURITY PROTOCOL IN: the response message
                  c_dlen <= rp_valid ? 16'd512 : 16'd0;
                  c_small <= 1'b0; c_rpmb <= 1'b1; st <= S_DIN; delay <= 16'd50;
                end else if (!w_flags[5] || {c6, c7, c8, c9} == 32'd0) begin st <= S_RESP; delay <= 16'd50; end
                else begin
                  c_total <= ({c6, c7, c8, c9} < w_edtl) ? {c6, c7, c8, c9} : w_edtl; c_rpmb <= 1'b1; st <= S_RTT; delay <= 16'd50;
                end
              end
              default: begin st <= S_RESP; delay <= 16'd50; end
            endcase
          end
          default: ;
        endcase
      end
      // ---- wait for a latency, then go to the state whose code is in st_after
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
          if (c_sense) begin n_kind <= 3'd1; n_words <= 16'd5; end else begin n_kind <= 3'd0; n_words <= 16'd0; end
          st_after <= deep_pend ? S_DEEP : S_IDLE; st <= S_LAUNCH;
        end
      end
      S_DEEP: deep <= 1'b1;
      // ---- DATA IN of a small buffer (INQUIRY, READ CAPACITY, REPORT LUNS, REQUEST SENSE, RPMB response), then RESPONSE
      S_DIN: begin
        if (delay != 16'd0) delay <= delay - 16'd1;
        else begin
          dn = ({16'd0, c_dlen} < c_edtl) ? {16'd0, c_dlen} : c_edtl;
          if (c_r) begin
            if ({16'd0, c_dlen} < c_edtl) begin c_u <= 1'b1; c_resid <= c_edtl - {16'd0, c_dlen}; end
            else if ({16'd0, c_dlen} > c_edtl) begin c_o <= 1'b1; c_resid <= {16'd0, c_dlen} - c_edtl; end
          end
          if (c_r && dn != 32'd0) begin
            xfer_hdr(8'h22, dn, 32'd0, dn);
            n_kind <= c_rpmb ? 3'd4 : 3'd1; n_words <= (dn[15:0] + 16'd3) >> 2; st_after <= S_RESP; delay <= 16'd0; st <= S_LAUNCH;
          end else begin st <= S_RESP; delay <= 16'd0; end
        end
      end
      // ---- READ: DATA IN UPIUs of at most 16 KiB (bMaxDataInSize 20h x 512), then the RESPONSE
      S_READ: begin
        if (delay != 16'd0) delay <= delay - 16'd1;
        else if (c_off >= c_total) begin st <= S_RESP; delay <= 16'd0; end
        else begin
          q_chunk = (c_total - c_off > 32'd16384) ? 32'd16384 : (c_total - c_off);
          xfer_hdr(8'h22, q_chunk, c_off, q_chunk);
          n_kind <= c_lu1 ? 3'd3 : 3'd2; n_words <= q_chunk[17:2]; n_base <= (c_lba << 10) + (c_off >> 2);
          c_off <= c_off + q_chunk; st_after <= S_READ; delay <= 16'd0; st <= S_LAUNCH;
        end
      end
      // ---- WRITE: one READY TO TRANSFER UPIU at a time (at most 16 KiB), then the DATA OUT UPIU, then the RESPONSE
      S_RTT: begin
        if (delay != 16'd0) delay <= delay - 16'd1;
        else if (c_off >= c_total) begin
          if (c_rpmb) begin rs <= 4'd1; st <= S_RPMB; end
          else begin st <= S_RESP; delay <= 16'd20; end
        end else begin
          q_chunk = (c_total - c_off > 32'd16384) ? 32'd16384 : (c_total - c_off);
          c_cnt <= q_chunk;
          xfer_hdr(8'h31, 32'd0, c_off, q_chunk);
          n_kind <= 3'd0; n_words <= 16'd0; n_base <= 32'd0; st_after <= S_WDATA; delay <= 16'd0; st <= S_LAUNCH; wr_open <= 1'b1;
        end
      end
      S_WDATA: if (rx_pend && !consume && (w_type == 6'h02 || w_type == 6'h04)) begin
        consume <= 1'b1; cur_slot <= rd_slot;
        if (w_type == 6'h02 && (w_tag != c_tag || w_lun != c_lun)) begin
          // a DATA OUT UPIU of another task (a duplicate of an earlier write): not an answer to this READY TO TRANSFER UPIU, ignored
        end else if (w_type == 6'h02) begin
          wr_open <= 1'b0;
          // 10.7.13 rule 1: a DATA OUT UPIU must repeat the Data Buffer Offset and Data Transfer Count of its READY TO TRANSFER UPIU and carry that many bytes;
          // otherwise the command ends with CHECK CONDITION, ABORTED COMMAND and Flags.D = 1
          if (be32(r3) == c_off && be32(r4) == c_cnt && {r2[23:16], r2[31:24]} == c_cnt[15:0]) begin
            cp_i <= 16'd0; cp_base <= (c_lba << 10) + (be32(r3) >> 2); st <= S_WCOPY;
          end else begin
            c_status <= 8'h02; c_sense <= 1'b1; c_d <= 1'b1; c_o <= 1'b0; c_u <= 1'b0; c_resid <= 32'd0; fill_sense(8'h0b, 8'h00); st <= S_RESP; delay <= 16'd20;
          end
        end else if (w_type == 6'h04) begin
          // a task management function while the write waits for its data (the task is the open write)
          tm_func = r1[23:16];
          if (!(r1[23:16] == 8'h01 || r1[23:16] == 8'h02 || r1[23:16] == 8'h04 || r1[23:16] == 8'h08 || r1[23:16] == 8'h80 || r1[23:16] == 8'h81)) tm_service = 8'h05;
          else if (!(r3[31:24] == 8'h00 || r3[31:24] == 8'h01 || r3[31:24] == 8'h81 || r3[31:24] == 8'hd0 || r3[31:24] == 8'hb0 || r3[31:24] == 8'hc4)) tm_service = 8'h09;
          else if (r1[23:16] == 8'h80) tm_service = (r3[31:24] == c_lun && r4[31:24] == c_tag) ? 8'h08 : 8'h00;
          else if (r1[23:16] == 8'h81) tm_service = (r3[31:24] == c_lun) ? 8'h08 : 8'h00;
          else tm_service = 8'h00;
          txh[0] <= {w_tag, w_lun, 8'h00, 8'h24};
          txh[1] <= {8'h00, 8'h00, w_b7[7:4], 4'h0, w_b4[7:4], 4'h0};
          txh[2] <= 32'd0; txh[3] <= {tm_service, 24'd0}; txh[4] <= 32'd0; txh[5] <= 32'd0; txh[6] <= 32'd0; txh[7] <= 32'd0;
          // the abort functions end the write: no more READY TO TRANSFER and no RESPONSE for it (10.7.7)
          if ((r1[23:16] == 8'h01 && r3[31:24] == c_lun && r4[31:24] == c_tag) || ((r1[23:16] == 8'h02 || r1[23:16] == 8'h04 || r1[23:16] == 8'h08) && r3[31:24] == c_lun)) begin
            wr_open <= 1'b0; job(3'd0, 16'd0, 32'd0, S_IDLE, 16'd20);
            if (r1[23:16] == 8'h08 && r3[31:24] == 8'h01) ua[1] <= 1'b1;
            if (r1[23:16] == 8'h08 && r3[31:24] == 8'h00) ua[0] <= 1'b1;
          end else job(3'd0, 16'd0, 32'd0, S_WDATA, 16'd20);
        end
      end
      S_WCOPY: begin
        if (cp_i < c_cnt[17:2]) begin
          if (c_rpmb) rqw[c_off[8:2] + cp_i[6:0]] <= rxb[{cur_slot, 13'd8 + cp_i[12:0]}];
          else if (c_lu1) mem1[cp_base + {16'd0, cp_i}] <= rxb[{cur_slot, 13'd8 + cp_i[12:0]}];
          else mem0[cp_base + {16'd0, cp_i}] <= rxb[{cur_slot, 13'd8 + cp_i[12:0]}];
          cp_i <= cp_i + 16'd1;
        end else begin
          c_off <= c_off + c_cnt; st <= S_RTT; delay <= 16'd0;
        end
      end
      // ---- RPMB request (Normal mode, one frame): key programming, counter, authenticated write / read, result read request
      S_RPMB: begin
        case (rs)
          4'd1: begin
            rr_typ <= {rqw[127][23:16], rqw[127][31:24]}; rr_addr <= {rqw[126][7:0], rqw[126][15:8]}; rr_cnt <= {rqw[126][23:16], rqw[126][31:24]};
            rs <= 4'd2;
          end
          4'd2: begin
            if (rr_typ != 16'd5) for (i = 0; i < 128; i = i + 1) rpw[i] <= 32'd0;  // the response frame starts as zero (a result read request keeps the stored one)
            case (rr_typ)
              16'd1: begin                                                         // authentication key programming: once (12.4.3.7)
                if (!rk_set) begin
                  for (i = 0; i < 8; i = i + 1) kw[i] <= be32(rqw[49 + i]);
                  rk_set <= 1'b1; rr_res <= 16'h0000;
                end else rr_res <= 16'h0001;
                rs <= 4'd3;
              end
              16'd2: begin                                                         // write counter read: nonce copied, the MAC seals the frame
                for (i = 0; i < 4; i = i + 1) rpw[121 + i] <= rqw[121 + i];
                rr_res <= rk_set ? 16'h0000 : 16'h0007; rs <= 4'd5;
              end
              16'd3: begin                                                         // authenticated data write of one block
                if (!rk_set) begin rr_res <= 16'h0007; rs <= 4'd5; end
                else if (rr_cnt != 16'd1) begin rr_res <= 16'h0001; rs <= 4'd5; end
                else begin hm_what <= 2'd0; hm_step <= 4'd1; rs <= 4'd4; end
              end
              16'd4: begin                                                         // authenticated data read of one block
                for (i = 0; i < 4; i = i + 1) rpw[121 + i] <= rqw[121 + i];
                if (!rk_set) rr_res <= 16'h0007;
                else if (rr_cnt > 16'd1 || rr_addr > 16'd15) rr_res <= 16'h0004;
                else begin
                  rr_res <= 16'h0000;
                  for (i = 0; i < 64; i = i + 1) rpw[57 + i] <= rdat[{rr_addr[3:0], 6'd0} + i];
                end
                rs <= 4'd5;
              end
              16'd5: rs <= 4'd7;                                                   // result read request: the stored response stays
              default: begin rr_res <= 16'h000b; rs <= 4'd6; end                   // unrecognized request type (0Bh), unsealed
            endcase
          end
          4'd3: begin                                                              // the key programming response is not sealed
            rp_set_fields(16'h0100, 16'd0, 16'd0, rr_res, rk_counter);
            rp_valid <= 1'b1; rs <= 4'd7;
          end
          4'd4: if (hm_step == 4'd0 && !hm_wait) begin                             // the request MAC of a write was checked
            if (!hm_ok) rr_res <= 16'h0002;
            else if (be32(rqw[125]) != rk_counter) rr_res <= 16'h0003;
            else if (rr_addr > 16'd15) rr_res <= 16'h0004;
            else begin
              rr_res <= 16'h0000;
              for (i = 0; i < 64; i = i + 1) rdat[{rr_addr[3:0], 6'd0} + i] <= rqw[57 + i];
              rk_counter <= rk_counter + 32'd1;
            end
            rs <= 4'd8;
          end
          4'd8: rs <= 4'd5;
          4'd5: begin                                                              // response fields, then the MAC
            case (rr_typ)
              16'd2: rp_set_fields(16'h0200, 16'd0, 16'd0, rr_res, rk_counter);
              16'd3: rp_set_fields(16'h0300, 16'd0, 16'd0, rr_res, rk_counter);
              default: rp_set_fields(16'h0400, 16'd1, rr_addr, rr_res, rk_counter);
            endcase
            rs <= 4'd9;
          end
          4'd9: begin
            if (rk_set) begin hm_what <= 2'd1; hm_step <= 4'd1; rs <= 4'd10; end
            else begin rp_valid <= 1'b1; rs <= 4'd7; end
          end
          4'd10: if (hm_step == 4'd0 && !hm_wait) begin
            for (i = 0; i < 8; i = i + 1) rpw[49 + i] <= be32(sh[i]);
            rp_valid <= 1'b1; rs <= 4'd7;
          end
          4'd6: begin rp_set_fields(16'h0000, 16'd0, 16'd0, 16'h000b, rk_counter); rp_valid <= 1'b1; rs <= 4'd7; end
          4'd7: begin rs <= 4'd0; st <= S_RESP; delay <= 16'd2000; end
          default: rs <= 4'd0;
        endcase
      end
      default: st <= S_IDLE;
    endcase
    // ---- HMAC micro sequence (inner hash, outer hash), used by the RPMB states above; hm_wait covers the cycle in which a sequence was started
    hm_wait <= 1'b0;
    case (hm_step)
      4'd1: begin hm_build((hm_what == 2'd1), 1'b0); sha_go <= 1'b1; hm_step <= 4'd2; hm_wait <= 1'b1; end
      4'd2: begin hm_wait <= 1'b1; if (sha_done) hm_step <= 4'd3; end
      4'd3: begin hm_build((hm_what == 2'd1), 1'b1); sha_go <= 1'b1; hm_step <= 4'd4; hm_wait <= 1'b1; end
      4'd4: begin
        hm_wait <= 1'b1;
        if (sha_done) begin
          hm_ok <= (sh[0] == be32(rqw[49]) && sh[1] == be32(rqw[50]) && sh[2] == be32(rqw[51]) && sh[3] == be32(rqw[52]) &&
                    sh[4] == be32(rqw[53]) && sh[5] == be32(rqw[54]) && sh[6] == be32(rqw[55]) && sh[7] == be32(rqw[56]));
          hm_step <= 4'd0; hm_wait <= 1'b1;
        end
      end
      default: ;
    endcase
    end
  end
endmodule
