// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// SystemVerilog reference receive PCS of 10GBASE-R (IEEE 802.3-2022 Clause 49): block lock (49.2.13.3 Figure 49-14: 64 valid sync headers lock, 16 invalid headers of 64 lose
// the lock, an invalid header while hunting slips at once), the BER monitor (Figure 49-15: hi_ber at 16 invalid headers within a window of WINDOW blocks, cleared at the end of
// the first window with fewer), the descrambler (49.2.10), DECODE (eth_pcs_fn.svh) and the pseudo-random test pattern checker (49.2.12). One block per clock; `bitslip` is a
// one-clock pulse asking the gearbox to move the block boundary by one bit, after which the lock state diagram waits SLIP_WAIT clocks (the slip_done of Figure 49-14).
// Outputs (registered, so the state after a block is visible one clock after the block was presented): block_lock, hi_ber, the decoded XGMII column (two Local Fault ordered sets
// while the receiver has no block lock or hi_ber is set: RX_INIT of Figure 49-17), the test-pattern error counter.
//
//   +FAULT=n (the rule it breaks): 50 ETH-P8 the lock is given after 63 valid headers   51 ETH-P9 hi_ber at 15 invalid headers   52 ETH-P10 the first mismatch of a window is counted
`timescale 1ps/1ps

module eth_pcs_rx #(
  parameter integer SLIP_WAIT = 4,
  parameter integer WINDOW = 19531,
  parameter integer TP = 0,            // 1: pseudo-random test pattern checking (49.2.12), the BER monitor is held in reset (r_test_mode)
  parameter integer TPZ = 1            // test pattern data: 1 zeros, 0 two Local Fault ordered sets
) (
  input  logic        clk,
  input  logic        rst_n,
  input  logic [7:0]  fault,
  input  logic [1:0]  hdr,
  input  logic [63:0] data,
  output logic        bitslip,
  output logic        block_lock,
  output logic        hi_ber,
  output logic [63:0] rx_d,
  output logic [7:0]  rx_c,
  output logic [15:0] tp_err
);
  `include "eth_pcs_fn.svh"

  reg [57:0] ds;
  integer sh_cnt, sh_invalid, wait_n, ber_cnt, elapsed, lockwin, berlim, tp_n, tp_mism;
  integer i;
  reg [63:0] p, want;
  reg [72:0] dec;
  reg valid, lock, hb, slip, bit_in;

  initial begin
    ds = 58'h0;
    sh_cnt = 0; sh_invalid = 0; wait_n = 0; ber_cnt = 0; elapsed = 0; tp_n = 0; tp_mism = 0;
    lock = 1'b0; hb = 1'b0; slip = 1'b0;
    bitslip = 1'b0; block_lock = 1'b0; hi_ber = 1'b0; rx_d = 64'h0; rx_c = 8'h0; tp_err = 16'h0;
  end

  always @(posedge clk) begin
    if (rst_n) begin
      lockwin = (fault == 8'd50) ? 63 : 64;
      berlim = (fault == 8'd51) ? 15 : 16;
      // descrambler (Figure 49-10): the register takes the scrambled bits
      for (i = 0; i < 64; i = i + 1) begin
        bit_in = data[i];
        p[i] = bit_in ^ ds[38] ^ ds[57];
        ds = {ds[56:0], bit_in};
      end
      valid = (hdr == 2'b01) || (hdr == 2'b10);
      slip = 1'b0;
      if (wait_n > 0) wait_n = wait_n - 1;
      else begin
        sh_cnt = sh_cnt + 1;
        if (!valid) sh_invalid = sh_invalid + 1;
        if (valid) begin
          if (sh_cnt >= lockwin) begin
            if (sh_invalid == 0) lock = 1'b1;
            sh_cnt = 0; sh_invalid = 0;
          end
        end else if (sh_invalid >= 16 || !lock) begin
          lock = 1'b0; slip = 1'b1; wait_n = SLIP_WAIT; sh_cnt = 0; sh_invalid = 0;
        end else if (sh_cnt >= 64) begin
          sh_cnt = 0; sh_invalid = 0;
        end
        // BER monitor
        if (lock && TP == 0) begin
          elapsed = elapsed + 1;
          if (!valid) begin
            ber_cnt = ber_cnt + 1;
            if (ber_cnt >= berlim) hb = 1'b1;
          end
          if (elapsed >= WINDOW) begin
            if (ber_cnt < berlim) hb = 1'b0;
            ber_cnt = 0; elapsed = 0;
          end
        end else begin
          hb = 1'b0; ber_cnt = 0; elapsed = 0;
        end
      end
      // test pattern checker: the descrambled payload against the data pattern or its inverse; the first mismatch of each 128-block window is not counted
      if (TP != 0) begin
        if (tp_n % 128 == 0) tp_mism = 0;
        tp_n = tp_n + 1;
        want = TPZ ? 64'h0 : 64'h0100000001000055;
        if (p !== want && p !== ~want) begin
          tp_mism = tp_mism + 1;
          if (tp_mism > ((fault == 8'd52) ? 0 : 1)) tp_err <= tp_err + 16'd1;
        end
      end
      dec = pcs_dec(hdr, p);
      block_lock <= lock;
      hi_ber <= hb;
      bitslip <= slip;
      if (!lock || hb) begin
        rx_d <= {8'h01, 8'h00, 8'h00, 8'h9C, 8'h01, 8'h00, 8'h00, 8'h9C};
        rx_c <= 8'h11;
      end else begin
        rx_d <= dec[63:0];
        rx_c <= dec[71:64];
      end
    end
  end
endmodule
