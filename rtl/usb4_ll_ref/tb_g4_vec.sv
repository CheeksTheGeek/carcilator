// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// Prints the codec vectors of usb4_ll_g4 (Training Sequences, RS-FEC blocks, scrambler and pre-coder, Symbol coding); tools/usb4-ll/sv_vectors.sh compares them with
// crates/usb4-ll/tests/sv_vectors.rs.
`timescale 1ps/1ps
module tb_g4_vec;
  reg clk = 0, rst_n = 0;
  wire [2:0] k0, k1; wire [127:0] d0, d1; wire f0, f1, ssc, cl0, running;
  integer ne, nb;
  usb4_ll_g4 dut (.clk(clk), .rst_n(rst_n), .now(64'd0), .tick(16'd1094), .start(1'b0), .flows_done(1'b0), .fault(8'd0),
    .a_k0(3'd0), .a_k1(3'd0), .a_d0(128'd0), .a_d1(128'd0), .a_f0(1'b0), .a_f1(1'b0),
    .g_k0(k0), .g_k1(k1), .g_d0(d0), .g_d1(d1), .g_f0(f0), .g_f1(f1), .g_ssc(ssc), .cl0(cl0), .running(running), .n_exits(ne), .n_blocks(nb));
  reg [55:0] w;
  integer tx, k, j, lane, s;
  reg [55:0] sv [0:3];
  initial begin
    #1;
    for (tx = 0; tx < 2; tx = tx + 1) begin
      dut.tsb[tx] = dut.prbs_seed(tx);
      for (k = 0; k < 16; k = k + 1) begin
        dut.ts_set(tx, 0, 1, k, w);
        if (k == 0) $display("VEC ts1_%0d_a0 %014h", tx, w);
        if (k == 1) $display("VEC ts1_%0d_a1 %014h", tx, w);
        if (k == 15) $display("VEC ts1_%0d_a15 %014h", tx, w);
      end
      for (k = 0; k < 2; k = k + 1) begin
        dut.ts_set(tx, 0, 2, k, w);
        if (k == 1) $display("VEC ts1_%0d_b1 %014h", tx, w);
      end
      dut.ts7[tx] = dut.load7(tx);
      for (k = 0; k < 16; k = k + 1) begin
        dut.ts_set(tx, 1, 4, k, w);
        if (k < 2) $display("VEC ts2_%0d_%0d %014h", tx, k, w);
      end
      for (k = 0; k < 3; k = k + 1) begin
        dut.ts_set(tx, 3, 3, k, w);
        if (k == 0 || k == 2) $display("VEC ts4_%0d_%0d %014h", tx, k, w);
      end
    end
    dut.make_block(0, 0, 0, 0);
    for (j = 0; j < 7; j = j + 1) begin
      case (j) 0: k = 0; 1: k = 1; 2: k = 2; 3: k = 119; 4: k = 120; 5: k = 121; default: k = 125; endcase
      $display("VEC idle_blk_%0d %014h", k, dut.blk[k]);
    end
    dut.make_block(1, 0, 0, 0);
    for (j = 0; j < 9; j = j + 1) begin
      case (j) 0: k = 0; 1: k = 1; 2: k = 2; 3: k = 35; 4: k = 36; 5: k = 119; 6: k = 120; 7: k = 123; default: k = 125; endcase
      $display("VEC dsk_blk_%0d %014h", k, dut.blk[k]);
    end
    for (lane = 0; lane < 2; lane = lane + 1) begin
      dut.sc19[lane] = dut.load19(lane); dut.scb[lane] = dut.prbs_seed(lane); dut.pcl[lane] = 0;
      for (s = 0; s < 4; s = s + 1) begin
        dut.scr_set(lane, dut.blk[2 * s + lane], 1, w);
        $display("VEC scr_%0d_%0d %014h", lane, s, w);
      end
    end
    dut.make_block(2, 24, 1, 0);
    for (j = 0; j < 6; j = j + 1) begin
      case (j) 0: k = 0; 1: k = 23; 2: k = 24; 3: k = 25; 4: k = 120; default: k = 125; endcase
      $display("VEC os1_blk_%0d %014h", k, dut.blk[k]);
    end
    $display("VEC ctl_deskew4 %03h", dut.ctl_bin(dut.t_deskew(4)));
    $display("VEC ctl_cl0s3 %03h", dut.ctl_bin(dut.t_cl0s(3)));
    $display("VEC ctl_cloff %03h", dut.ctl_bin(dut.t_cloff(2, 0)));
    $display("VEC sym_7ff %04h", dut.sym2t(11'h7ff));
    $display("VEC sym_6d5 %04h", dut.sym2t(11'h6d5));
    $finish;
  end
endmodule
