// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// DEBUG AID ONLY (iverilog): a tiny behavioural DDR4 x16 stand-in with LiteDRAM's pin names, used to debug the CSR driver
// (cal_driver.svh / cal_levels.svh) at ~10x the speed of the Carcilator build. It is NOT the device model: no timing checks, no
// refresh, BL8 only, row/col truncated to 9/10 bits. The real model is crates/ddr4 (see tb_litedram_ddr4.sv, +define+JEDEC).
// Implements: ACT/PRE/WR/RD/MRS decode at CK_t rising (CS_n low), CL/CWL from MR0/MR2 defaults of the generated init, write
// leveling (MR1[7]: DQ[8L+7:8L] = CK_t sampled at DQSL/U rising), MPR page-0 serial reads (MR3[2]), BL8 write capture at the DQS edges.
`timescale 1ps / 1ps
module ddr4_mini #(parameter integer CL = 11, parameter integer CWL = 9, parameter integer TCK = 1250, parameter integer DLY = 2000) (
  input ck_t, input ck_c, input cke, input cs_n, input act_n, input ras_n, input cas_n, input we_n, input [13:0] a,
  input [1:0] ba, input bg, input odt, input reset_n, inout [15:0] dq, inout [1:0] dqs_t, inout [1:0] dqs_c, input [1:0] dm
);
  reg [15:0] mem [0:(1<<22)-1];
  reg [15:0] mr [0:6];
  reg [8:0]  row [0:7];
  reg [15:0] dq_o; reg dq_oe; reg [1:0] dqs_o; reg dqs_oe;
  assign dq = dq_oe ? dq_o : 16'hzzzz;
  assign dqs_t = dqs_oe ? dqs_o : 2'bzz;
  assign dqs_c = dqs_oe ? ~dqs_o : 2'bzz;
  reg [15:0] wl_fb; reg wl_oe;
  integer i;
  initial begin dq_oe = 0; dqs_oe = 0; dq_o = 0; dqs_o = 0; wl_fb = 0; wl_oe = 0; for (i = 0; i < 7; i = i + 1) mr[i] = 0; end
  integer n_wr = 0, n_rd = 0, n_act = 0, n_mrs = 0, n_wl = 0, n_mpr = 0;

  wire wl_mode = mr[1][7];
  wire mpr_mode = mr[3][2];
  // write leveling feedback
  always @(posedge dqs_t[0]) if (wl_mode && !dq_oe) begin wl_fb[7:0]  <= #200 {8{ck_t}}; n_wl = n_wl + 1; end
  always @(posedge dqs_t[1]) if (wl_mode && !dq_oe) begin wl_fb[15:8] <= #200 {8{ck_t}}; end
  assign dq = (wl_mode && !dq_oe) ? wl_fb : 16'hzzzz;

  // command pipeline
  reg [15:0] rdata_q [0:7];
  reg        rd_pend; reg [18:0] rd_addr; reg [2:0] rd_mpr;
  reg        wr_pend; reg [18:0] wr_addr;
  integer k; reg [15:0] w [0:7]; reg [1:0] b2;
  wire [2:0] bank = {bg, ba};
  initial begin rd_pend = 0; wr_pend = 0; end

  integer oe_cnt = 0;                      // overlapping read bursts keep the bus driven
  task automatic do_read(input [18:0] addr, input [2:0] mprsel, input mpr);
    reg [15:0] beats [0:7]; reg [7:0] pat; integer j;
    begin
      for (j = 0; j < 8; j = j + 1) begin
        if (mpr) begin
          pat = (mprsel[1:0] == 0) ? 8'h55 : (mprsel[1:0] == 1) ? 8'h33 : 8'h0f;
          beats[j] = {16{pat[7 - j]}}; n_mpr = n_mpr + 1;
        end else beats[j] = mem[{addr, j[2:0]}];
      end
      #(CL * TCK - TCK + DLY);
      dqs_oe = 1; dqs_o = 2'b00; oe_cnt = oe_cnt + 1;
      #(TCK);
      dq_oe = 1;
      for (j = 0; j < 8; j = j + 1) begin
        dq_o = beats[j]; dqs_o = (j % 2 == 0) ? 2'b11 : 2'b00;
        #(TCK / 2);
      end
      #(TCK / 2);
      oe_cnt = oe_cnt - 1; if (oe_cnt == 0) begin dq_oe = 0; dqs_oe = 0; end
    end
  endtask
  // writes: a table of pending bursts; every DQS_t edge belongs to the burst whose ideal first-edge time t0 = cmd + CWL*TCK it is within
  // half a beat of; beat j = round((T - t0)/(TCK/2)); DQ is sampled at the edge (centre-aligned write data)
  reg [18:0] wr_ad [0:15]; time wr_t0 [0:15]; reg wr_v [0:15]; integer wr_k = 0, wi;
  initial for (wi = 0; wi < 16; wi = wi + 1) wr_v[wi] = 0;
  integer dbgn = 0;
  always @(dqs_t[0]) if (!dq_oe) begin : wsample
    integer k, j; time d;
    if (dbgn < 40 && n_wr > 0) begin dbgn = dbgn + 1; $display("MINI dqs0=%b at %0t dq=%h wr_t0[0]=%0t", dqs_t[0], $time, dq, wr_t0[0]); end
    for (k = 0; k < 16; k = k + 1) if (wr_v[k]) begin
      d = $time - wr_t0[k] + TCK / 4;
      if ($time + TCK / 4 >= wr_t0[k] && d < 4 * TCK + TCK / 4) begin
        j = (($time + TCK / 4 - wr_t0[k]) * 2) / TCK;
        if (j >= 0 && j < 8) mem[{wr_ad[k], j[2:0]}] = dq;
      end else if ($time > wr_t0[k] + 5 * TCK) wr_v[k] = 0;
    end
  end
  always @(posedge ck_t) if (reset_n && cke && !cs_n) begin
    if (!act_n) begin row[bank] <= a[8:0]; n_act = n_act + 1; end
    else case ({ras_n, cas_n, we_n})
      3'b000: begin mr[{bg, ba}] <= {2'b00, a}; n_mrs = n_mrs + 1; end            // MRS: BG0/BA select MRn
      3'b100: begin n_wr = n_wr + 1; wr_ad[wr_k] = {bank, row[bank], a[9:3]}; wr_t0[wr_k] = $time + CWL * TCK; wr_v[wr_k] = 1; wr_k = (wr_k + 1) % 16; end   // WR
      3'b101: begin n_rd = n_rd + 1; fork do_read({bank, row[bank], a[9:3]}, {bg, ba}, mpr_mode); join_none end   // RD
      default: ;
    endcase
  end
endmodule
