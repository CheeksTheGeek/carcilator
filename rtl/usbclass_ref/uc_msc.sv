// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// Mass storage, Bulk-Only Transport (BOT 1.0) over a small SCSI block device: bulk OUT 1 / bulk IN 1, 128 blocks of 512 bytes held
// in a RAM. State machine: IDLE (a CBW is expected), DOUT (the Data-Out stage), DIN (the Data-In stage), STAT (the CSW is next),
// STUCK (an invalid CBW: Bulk-In STALLs until Reset Recovery, Bulk-Out data is accepted and dropped).
// SCSI subset (command tables of the MSC compliance specification, layouts "defined here"): TEST UNIT READY, INQUIRY (36 bytes),
// REQUEST SENSE (18), MODE SENSE(6) (4), READ CAPACITY(10) (8), READ CAPACITY(16) (service action 10h, 32), READ / WRITE (10) and (16),
// VERIFY(10), PREVENT ALLOW, START STOP, SYNCHRONIZE CACHE. The thirteen cases of BOT 6.7 are decided when the CBW arrives (the host's
// direction and length against what the command moves).
// +FAULT: 1 CSW signature wrong (BOT-10), 2 CSW tag wrong (BOT-11), 3 CSW status 3 (BOT-12), 4 residue above dCBWDataTransferLength
// (BOT-13), 5 Passed instead of Phase Error for a command that moves data when the host expects none (BOT-15), 6 no STALL after a
// short Data-In (BOT-17), 7 INQUIRY data of 35 bytes (SCSI-1), 8 READ CAPACITY(10) one block too many (SCSI-2), 9 a WRITE stored as
// garbage (SCSI-5), 10 REQUEST SENSE with a wrong additional length (SCSI-3), 11 REQUEST SENSE returns NO SENSE after a failed
// command (SCSI-4).
`timescale 1ps/1ps

module uc_msc (
`include "uc_ports.svh"
);
`include "rom/uc_msc_rom.svh"
  localparam VARIANT = 0;
`include "uc_desc.svh"

  localparam [2:0] S_IDLE = 3'd0, S_DOUT = 3'd1, S_DIN = 3'd2, S_STAT = 3'd3, S_STUCK = 3'd4;
  localparam [31:0] BLOCKS = 32'd128;

  assign n_if = 3'd1;
  assign alt_max = 8'd0;
  assign ep_if_in = 6'd0;
  assign ep_if_out = 6'd0;
  assign in_iso = 3'd0;
  assign out_iso = 3'd0;
  assign in_hb = 6'd0;

  logic [7:0] disk [0:65535];
  logic [7:0] cbuf [0:31];
  logic [2:0] st;
  logic [31:0] c_tag, c_dtl;
  logic        c_dirin;
  logic [31:0] resid;
  logic [7:0]  cstat;
  logic [3:0]  rep_kind;      // 0 none, 1 inquiry, 2 sense, 3 mode sense, 4 read capacity 10, 5 read capacity 16, 6 disk
  logic [31:0] blen, ptr;
  logic [31:0] r_lba;
  logic        stall_in_next;
  logic        fin_run;
  logic [31:0] wptr;
  logic        wr_disk;       // the Data-Out stage is the data of a WRITE that is stored
  logic [31:0] w_need;
  logic [7:0]  sk, sasc, sascq;           // the sense data of the last failed command
  logic [7:0]  rk, rasc, rascq;           // the sense data the next REQUEST SENSE returns
  logic        cmds_p;

  wire [10:0] mps = hs ? 11'd512 : 11'd64;

  // ---------------------------------------------------------------------------------------------------------------------------
  // the command block of the CBW in cbuf
  // ---------------------------------------------------------------------------------------------------------------------------
  wire [7:0]  op      = cbuf[15];
  wire [31:0] lba10   = {cbuf[17], cbuf[18], cbuf[19], cbuf[20]};
  wire [31:0] n10     = {16'd0, cbuf[22], cbuf[23]};
  wire [63:0] lba16   = {cbuf[17], cbuf[18], cbuf[19], cbuf[20], cbuf[21], cbuf[22], cbuf[23], cbuf[24]};
  wire [31:0] n16     = {cbuf[25], cbuf[26], cbuf[27], cbuf[28]};
  wire [15:0] alloc16 = {cbuf[18], cbuf[19]};
  wire [31:0] alloc32 = {cbuf[25], cbuf[26], cbuf[27], cbuf[28]};
  wire        is10    = (op == 8'h28 || op == 8'h2A || op == 8'h2F);
  wire        is16    = (op == 8'h88 || op == 8'h8A);
  wire        is_wr   = (op == 8'h2A || op == 8'h8A);
  wire [63:0] span_l  = is16 ? lba16 : {32'd0, lba10};
  wire [31:0] span_n  = is16 ? n16 : n10;
  wire [31:0] wtot    = wptr + {21'd0, out_commit_len};   // the Data-Out bytes including the packet being accepted
  wire        in_range = (span_l < {32'd0, BLOCKS}) && ({32'd0, span_n} <= ({32'd0, BLOCKS} - span_l));

  // what the device intends to move (BOT 6.7: Dn, Di, Do)
  logic [31:0] w_in, w_out;
  logic        ex_in;
  always_comb begin
    w_in = 32'd0; w_out = 32'd0; ex_in = 1'b0;
    case (op)
      8'h03: w_in = (cbuf[19] > 8'd18) ? 32'd18 : {24'd0, cbuf[19]};
      8'h12: begin
        if (!cbuf[16][0]) w_in = (alloc16 > 16'd36) ? 32'd36 : {16'd0, alloc16};
        else w_in = (alloc16 > 16'd6) ? 32'd6 : {16'd0, alloc16};
      end
      8'h1A: w_in = (cbuf[19] > 8'd4) ? 32'd4 : {24'd0, cbuf[19]};
      8'h25: begin w_in = 32'd8; ex_in = 1'b1; end
      8'h9E: if (cbuf[16][4:0] == 5'h10) w_in = (alloc32 > 32'd32) ? 32'd32 : alloc32;
      8'h28, 8'h88: if (span_n != 0) begin w_in = {span_n[22:0], 9'd0}; ex_in = 1'b1; end
      8'h2A, 8'h8A: if (span_n != 0) w_out = {span_n[22:0], 9'd0};
      default: ;
    endcase
  end

  // the command's result: status (0 good, 1 failed), the sense data of a failure, the reply kind and its length
  logic        x_fail;
  logic [7:0]  x_k, x_asc, x_ascq;
  logic [3:0]  x_kind;
  logic [31:0] x_len;
  always_comb begin
    x_fail = 1'b0; x_k = 8'd0; x_asc = 8'd0; x_ascq = 8'd0; x_kind = 4'd0; x_len = 32'd0;
    case (op)
      8'h00, 8'h1E, 8'h1B, 8'h35: ;
      8'h2F: if (!in_range) begin x_fail = 1'b1; x_k = 8'd5; x_asc = 8'h21; end
      8'h03: begin x_kind = 4'd2; x_len = (cbuf[19] > 8'd18) ? 32'd18 : {24'd0, cbuf[19]}; end
      8'h12: begin
        if (cbuf[16][0] || cbuf[17] != 8'd0) begin x_fail = 1'b1; x_k = 8'd5; x_asc = 8'h24; end
        else begin
          x_kind = 4'd1; x_len = (alloc16 > ((fault == 4'd7) ? 16'd35 : 16'd36)) ? ((fault == 4'd7) ? 32'd35 : 32'd36) : {16'd0, alloc16};
        end
      end
      8'h1A: begin x_kind = 4'd3; x_len = (cbuf[19] > 8'd4) ? 32'd4 : {24'd0, cbuf[19]}; end
      8'h25: begin x_kind = 4'd4; x_len = 32'd8; end
      8'h9E: begin
        if (cbuf[16][4:0] == 5'h10) begin x_kind = 4'd5; x_len = (alloc32 > 32'd32) ? 32'd32 : alloc32; end
        else begin x_fail = 1'b1; x_k = 8'd5; x_asc = 8'h20; end
      end
      8'h28, 8'h88: begin
        if (in_range) begin x_kind = 4'd6; x_len = {span_n[22:0], 9'd0}; end
        else begin x_fail = 1'b1; x_k = 8'd5; x_asc = 8'h21; end
      end
      8'h2A, 8'h8A: begin
        if (!in_range) begin x_fail = 1'b1; x_k = 8'd5; x_asc = 8'h21; end
        else if (wtot < {span_n[22:0], 9'd0}) begin x_fail = 1'b1; x_k = 8'd2; end
      end
      default: begin x_fail = 1'b1; x_k = 8'd5; x_asc = 8'h20; end
    endcase
  end

  // ---------------------------------------------------------------------------------------------------------------------------
  // the bytes of a reply
  // ---------------------------------------------------------------------------------------------------------------------------
  function automatic [7:0] inq_byte(input [5:0] i);
    case (i)
      6'd0: inq_byte = 8'h00;  6'd1: inq_byte = 8'h00;  6'd2: inq_byte = 8'h05;  6'd3: inq_byte = 8'h02;  6'd4: inq_byte = 8'd31;
      6'd5, 6'd6, 6'd7: inq_byte = 8'h00;
      6'd8: inq_byte = "C";  6'd9: inq_byte = "A";  6'd10: inq_byte = "R";  6'd11: inq_byte = "C";
      6'd12, 6'd13, 6'd14, 6'd15: inq_byte = 8'h20;
      6'd16: inq_byte = "U";  6'd17: inq_byte = "S";  6'd18: inq_byte = "B";  6'd19: inq_byte = 8'h20;
      6'd20: inq_byte = "C";  6'd21: inq_byte = "L";  6'd22: inq_byte = "A";  6'd23: inq_byte = "S";  6'd24: inq_byte = "S";
      6'd25: inq_byte = 8'h20;  6'd26: inq_byte = "D";  6'd27: inq_byte = "I";  6'd28: inq_byte = "S";  6'd29: inq_byte = "K";
      6'd30, 6'd31: inq_byte = 8'h20;
      6'd32: inq_byte = "0";  6'd33: inq_byte = "0";  6'd34: inq_byte = "0";  6'd35: inq_byte = "1";
      default: inq_byte = 8'h00;
    endcase
  endfunction

  function automatic [7:0] sense_byte(input [4:0] i);
    case (i)
      5'd0: sense_byte = 8'h70;
      5'd2: sense_byte = (fault == 4'd11) ? 8'h00 : rk;
      5'd7: sense_byte = (fault == 4'd10) ? 8'd9 : 8'd10;
      5'd12: sense_byte = rasc;
      5'd13: sense_byte = rascq;
      default: sense_byte = 8'h00;
    endcase
  endfunction

  function automatic [7:0] rep_byte(input [3:0] kind, input [31:0] i);
    case (kind)
      4'd1: rep_byte = inq_byte(i[5:0]);
      4'd2: rep_byte = sense_byte(i[4:0]);
      4'd3: rep_byte = (i == 32'd0) ? 8'd3 : 8'd0;
      4'd4: begin
        case (i[2:0])
          3'd3: rep_byte = (fault == 4'd8) ? 8'd128 : 8'd127;
          3'd6: rep_byte = 8'h02;
          default: rep_byte = 8'h00;
        endcase
      end
      4'd5: begin
        case (i[4:0])
          5'd7: rep_byte = 8'd127;
          5'd10: rep_byte = 8'h02;
          default: rep_byte = 8'h00;
        endcase
      end
      4'd6: rep_byte = disk[{r_lba[6:0], 9'd0} + i[15:0]];
      default: rep_byte = 8'h00;
    endcase
  endfunction

  // the CSW: 13 bytes
  function automatic [7:0] csw_byte(input [3:0] i);
    case (i)
      4'd0: csw_byte = (fault == 4'd1) ? 8'h54 : 8'h55;
      4'd1: csw_byte = 8'h53;  4'd2: csw_byte = 8'h42;  4'd3: csw_byte = 8'h53;
      4'd4: csw_byte = c_tag[7:0];
      4'd5: csw_byte = (fault == 4'd2) ? (c_tag[15:8] ^ 8'h01) : c_tag[15:8];
      4'd6: csw_byte = c_tag[23:16];  4'd7: csw_byte = c_tag[31:24];
      4'd8: csw_byte = resid[7:0];  4'd9: csw_byte = resid[15:8];  4'd10: csw_byte = resid[23:16];  4'd11: csw_byte = resid[31:24];
      4'd12: csw_byte = (fault == 4'd3) ? 8'd3 : cstat;
      default: csw_byte = 8'h00;
    endcase
  endfunction

  assign rd_data = (st == S_STAT) ? csw_byte(rd_idx[3:0]) : rep_byte(rep_kind, ptr + {21'd0, rd_idx});

  // ---------------------------------------------------------------------------------------------------------------------------
  // endpoint answers
  // ---------------------------------------------------------------------------------------------------------------------------
  wire [31:0] left = blen - ptr;
  always_comb begin
    in_st = 6'd0; in_len = 33'd0; out_st = 6'd0;
    out_st[1:0] = 2'd3;
    if (st == S_STUCK) in_st[1:0] = 2'd2;
    else if (st == S_DIN) begin
      in_st[1:0] = 2'd3;
      in_len[10:0] = (left > {21'd0, mps}) ? mps : left[10:0];
    end else if (st == S_STAT) begin
      if (stall_in_next) in_st[1:0] = 2'd2;
      else begin in_st[1:0] = 2'd3; in_len[10:0] = 11'd13; end
    end else in_st[1:0] = 2'd1;
  end

  // ---------------------------------------------------------------------------------------------------------------------------
  // class requests: Bulk-Only Mass Storage Reset, Get Max LUN (BOT 3.1, 3.2)
  // ---------------------------------------------------------------------------------------------------------------------------
  logic reset_p;
  assign cls_rdb = 8'h00;
  always @(posedge clk) begin
    if (rst) begin
      cls_st <= 2'd0; cls_len <= 12'd0; reset_p <= 1'b0;
    end else begin
      reset_p <= 1'b0;
      if (cls_p) begin
        cls_st <= 2'd1; cls_len <= 12'd0;
        if (s_bm[6:0] == 7'h21 && s_idx == 16'd0) begin
          if (s_bm == 8'h21 && s_req == 8'hFF && s_val == 16'd0 && s_len == 16'd0) begin cls_st <= 2'd2; reset_p <= 1'b1; end
          else if (s_bm == 8'hA1 && s_req == 8'hFE && s_val == 16'd0 && s_len == 16'd1) begin cls_st <= 2'd3; cls_len <= 12'd1; end
        end
      end
    end
  end

  // ---------------------------------------------------------------------------------------------------------------------------
  // the BOT state machine
  // ---------------------------------------------------------------------------------------------------------------------------
  logic        dis, host_in, host_out, ph_err;
  logic [31:0] sent, processed;
  logic [31:0] dtl_n;
  logic [7:0]  st_n;

  // the command's effect on the sense data and the reply: runs at the end of the command's data phase
  task automatic run_cmd(input [31:0] dtl, input hin);
    begin
      // sense bookkeeping
      if (x_fail) begin sk <= x_k; sasc <= x_asc; sascq <= x_ascq; end
      if (op == 8'h03) begin rk <= sk; rasc <= sasc; rascq <= sascq; sk <= 8'd0; sasc <= 8'd0; sascq <= 8'd0; end
      rep_kind <= x_kind;
      r_lba <= span_l[31:0];
      sent = hin ? ((x_len > dtl) ? dtl : x_len) : 32'd0;
      blen <= sent;
      ptr <= 32'd0;
      // processed bytes (Do for a write whose data stage ran)
      processed = (!hin && w_out != 32'd0) ? ((w_out > dtl) ? dtl : w_out) : sent;
      if (x_fail) processed = 32'd0;
      resid <= dtl - processed;
      cstat <= {7'd0, x_fail};
      stall_in_next <= hin && (sent < dtl) && ((fault != 4'd6) || (sent == 32'd0));
      st <= (hin && sent != 32'd0) ? S_DIN : S_STAT;
      if (fault == 4'd4) resid <= dtl + 32'd1;
    end
  endtask

  always @(posedge clk) begin
    if (rst) begin
      st <= S_IDLE; c_tag <= 32'd0; c_dtl <= 32'd0; c_dirin <= 1'b0; resid <= 32'd0; cstat <= 8'd0; rep_kind <= 4'd0; blen <= 32'd0; ptr <= 32'd0;
      r_lba <= 32'd0; stall_in_next <= 1'b0; fin_run <= 1'b0; wptr <= 32'd0; wr_disk <= 1'b0; w_need <= 32'd0;
      sk <= 8'd0; sasc <= 8'd0; sascq <= 8'd0; rk <= 8'd0; rasc <= 8'd0; rascq <= 8'd0;
    end else begin
      // Reset Recovery (BOT 5.3.4): the state machine is idle again; the halts are the host's to clear
      if (reset_p || bus_rst_p || (cfg_p)) begin
        st <= S_IDLE; stall_in_next <= 1'b0; wptr <= 32'd0;
      end
      if (halt_clr_p && halt_clr_ep == 4'd9) stall_in_next <= 1'b0;

      // the bytes of the packet arriving at bulk OUT 1
      if (wr_valid && wr_ep == 2'd0) begin
        if (st == S_DOUT) begin
          if (wr_disk && !(fault == 4'd9 && 1'b0)) begin
            if ({21'd0, wr_idx} + wptr < w_need) disk[{r_lba[6:0], 9'd0} + wptr[15:0] + {5'd0, wr_idx}] <= (fault == 4'd9) ? 8'h55 : wr_data;
          end
        end else if (wr_idx < 11'd32) cbuf[wr_idx[4:0]] <= wr_data;
      end

      // an accepted packet
      if (out_commit_p && out_commit_ep == 2'd0) begin
        if (st == S_DOUT) begin
          wptr <= wptr + {21'd0, out_commit_len};
          if (wptr + {21'd0, out_commit_len} >= c_dtl) begin
            if (fin_run) run_cmd(c_dtl, 1'b0);
            else st <= S_STAT;
          end
        end else if (st == S_STUCK) begin
          // dropped
        end else if (out_commit_len == 11'd31 && cbuf[0] == 8'h55 && cbuf[1] == 8'h53 && cbuf[2] == 8'h42 && cbuf[3] == 8'h43) begin
          // ---- a valid CBW
          c_tag <= {cbuf[7], cbuf[6], cbuf[5], cbuf[4]};
          dtl_n = {cbuf[11], cbuf[10], cbuf[9], cbuf[8]};
          c_dtl <= dtl_n;
          c_dirin <= cbuf[12][7];
          host_in = (dtl_n != 32'd0) && cbuf[12][7];
          host_out = (dtl_n != 32'd0) && !cbuf[12][7];
          wptr <= 32'd0;
          stall_in_next <= 1'b0;
          fin_run <= 1'b0;
          wr_disk <= 1'b0;
          ph_err = ((dtl_n == 32'd0) && (w_in != 0 || w_out != 0)) || (host_in && (w_out != 0 || (ex_in && w_in > dtl_n))) || (host_out && (w_in != 0 || w_out > dtl_n));
          if (ph_err) begin
            // Phase Error (BOT 6.6.3): Data-Out is accepted up to dCBWDataTransferLength and dropped, Data-In is cut short with a STALL
            resid <= dtl_n;
            cstat <= (fault == 4'd5 && dtl_n == 32'd0) ? 8'd0 : 8'd2;
            if (host_out) st <= S_DOUT;
            else begin
              stall_in_next <= host_in && (fault != 4'd6);
              st <= S_STAT;
            end
          end else if (host_out && w_out == 32'd0) begin
            // Ho > Dn (case 9): the data is dropped, the command runs without it
            resid <= dtl_n;
            cstat <= {7'd0, x_fail};
            if (x_fail) begin sk <= x_k; sasc <= x_asc; sascq <= x_ascq; end
            st <= S_DOUT;
          end else if (host_out) begin
            fin_run <= 1'b1;
            wr_disk <= (op == 8'h2A || op == 8'h8A) && in_range;
            w_need <= w_out;
            r_lba <= span_l[31:0];
            st <= S_DOUT;
          end else begin
            run_cmd(dtl_n, host_in);
          end
        end else begin
          // not a valid CBW (BOT 6.6.1): Bulk-In STALLs until Reset Recovery
          st <= S_STUCK;
        end
      end

      // an acknowledged IN packet
      if (in_ack_p && in_ack_ep == 2'd0) begin
        if (st == S_STAT) st <= S_IDLE;
        else if (st == S_DIN) begin
          ptr <= ptr + ((left > {21'd0, mps}) ? {21'd0, mps} : left);
          if (left <= {21'd0, mps}) st <= S_STAT;
        end
      end
    end
  end
endmodule
