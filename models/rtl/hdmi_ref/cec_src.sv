// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// cec_src: a CEC device (HDMI Specification 1.4 Supplement 1, CEC 5, 6, 7, 9, 10) on the one-wire open-drain bus: an initiator that sends a short script to the TV (logical address 0)
// and a follower that acknowledges the frames addressed to it. Everything is counted in microseconds: clk is a 1 MHz clock.
//   bit timing (CEC 5.2, Figures 3 to 5): start bit 3.7 ms low, 4.5 ms period; data bit 2.4 ms period, logical 1 low 0.6 ms, logical 0 low 1.5 ms; sampled 1.05 ms after the falling edge
//   frame (CEC 6): blocks of 8 data bits (MSB first) + EOM + ACK; the header block carries the initiator and destination addresses
//   arbitration (CEC 9.2): a device that sends a 1 and sees the line low in the header loses and goes on receiving
//   signal free time (CEC 9.1, Table 4): 7 bit periods before a new frame of the same initiator, 5 for a new initiator, 3 after an unsuccessful attempt, counted from the start of the final bit
// The script, per device: a polling message (header only), <Give Physical Address> (0x83, answered by a broadcast <Report Physical Address>), <Give OSD Name> (0x46, <Set OSD Name>),
// <Get CEC Version> (0x9F, <CEC Version>), <Give Device Vendor ID> (0x8C, broadcast <Device Vendor ID>); each answer is compared with what the TV model sends. `done` rises when all
// answers arrived, `fail` when one is missing or wrong.
//
//   fault (simulation only, +CECSRC_FAULT=n; applied when FAULT_ON = 1), the rule it breaks:
//     1 CEC-T1 start bit low 3.3 ms        2 CEC-T2 start bit period 4.9 ms (both: only the first attempt of message 1)    3 CEC-T3 a data bit period 2.9 ms    4 CEC-T4 a logical 1 low 0.9 ms    5 CEC-T5 a logical 0 low 1.8 ms
//     8 CEC-S1 a frame after only 2 bit periods of signal free time           9 CEC-F1 a message of 17 blocks     10 CEC-F2 a block after the EOM block
//    11 CEC-F3 a frame that stops after a block without EOM                 12 CEC-F5 initiator address 12       13 CEC-F6 a polling message to an absent device retransmitted 6 times
//    14 CEC-F4 <Set OSD Name> without its operand
`timescale 1ps/1ps

module cec_src #(
  parameter logic [3:0] ADDR = 4'd4,
  parameter int START_US = 3000,
  parameter int FAULT_ON = 0,
  parameter int REPLY_TO_US = 400000
) (
  input  logic       clk,
  input  logic       rst_n,
  input  logic       cec_i,
  output logic       cec_lo,
  input  logic [4:0] fault,
  output logic       done,
  output logic       fail,
  output logic [7:0] sent_frames,
  output logic [7:0] arb_lost
);
  localparam int BIT_US = 2400;

  wire [4:0] flt = (FAULT_ON != 0) ? fault : 5'd0;
  wire [3:0] my = (flt == 5'd12) ? 4'd12 : ADDR;

  // ------------------------------------------------ the line
  logic cec_q;
  logic rise, fall;
  int unsigned since_fall;
  always @(posedge clk) begin
    cec_q <= cec_i;
    if (!rst_n) since_fall <= 32'h0FFFFFFF;
    else if (fall) since_fall <= 0;
    else if (since_fall != 32'hFFFFFFFF) since_fall <= since_fall + 1;
  end
  assign fall = cec_q && !cec_i;
  assign rise = !cec_q && cec_i;

  // ------------------------------------------------ follower / receiver: decodes every frame on the line and acknowledges those addressed to this device
  logic       tx_busy;                 // this device drives the frame
  logic       rx_in;
  int unsigned low_w;
  logic       rx_lo;                   // line low (measured)
  int unsigned rbit, rblk;
  logic [7:0] rsh;
  logic [7:0] rxb [0:17];
  logic [7:0] rx_n;
  logic [3:0] rx_init, rx_dest;
  logic       ack_drv;
  logic       tx_lo;
  logic       tx_begin;
  // error notification (CEC 7.4): a follower that sees a falling edge less than the minimum bit period (2.05 ms) after the previous one inside a frame pulls the line low for 1.5
  // nominal data bit periods (3.6 ms) and drops the frame (the fault 15 holds it 1.75 periods: CEC-T7)
  logic       err_drv;
  int unsigned err_t, err_gap;
  assign cec_lo = tx_lo | ack_drv | err_drv;
  int unsigned ack_t;
  logic       rx_eom;
  logic       rx_msg_v;                // a frame completed (pulse)
  logic [3:0] last_init;
  logic       got84, got47, got9e, got87;

  always @(posedge clk) begin
    rx_msg_v <= 1'b0;
    if (tx_begin) last_init <= my;
    if (!rst_n) begin
      rx_in <= 1'b0; rbit <= 0; rblk <= 0; rx_n <= 0; ack_drv <= 1'b0; ack_t <= 0; low_w <= 0; rx_lo <= 1'b0;
      last_init <= 4'hF;
      got84 <= 1'b0; got47 <= 1'b0; got9e <= 1'b0; got87 <= 1'b0;
      err_drv <= 1'b0; err_t <= 0; err_gap <= 1000;
    end else begin
      if (ack_drv) begin
        ack_t <= ack_t + 1;
        if (ack_t >= 1500) ack_drv <= 1'b0;
      end
      if (err_drv) begin
        err_t <= err_t + 1;
        if (err_t >= ((flt == 5'd15) ? 4200 : 3600)) begin
          err_drv <= 1'b0;
          err_gap <= 0;
        end
      end else if (err_gap < 1000) err_gap <= err_gap + 1;
      if (fall && rx_in && !tx_busy && !err_drv && since_fall < 2050) begin
        // a spurious pulse inside a frame
        err_drv <= 1'b1;
        err_t <= 0;
        rx_in <= 1'b0;
        rbit <= 0;
        rblk <= 0;
        rx_n <= 0;
      end else if (fall) begin
        // the falling edge of the ACK bit of a block addressed to this device: acknowledge at once
        if (rx_in && !tx_busy && rbit == 9 && !ack_drv) begin
          if (rblk == 0 ? (rsh[3:0] == my && rsh[3:0] != 4'hF) : (rx_dest == my && rx_dest != 4'hF)) begin
            ack_drv <= 1'b1;
            ack_t <= 0;
          end
        end
      end
      if (!cec_i) low_w <= low_w + 1;
      if (rise) begin
        // measure the low time of the pulse that just ended
        if (err_drv || err_gap < 10) begin
          // the end of an error notification is not a start bit
          rx_in <= 1'b0;
        end else if (low_w >= 2500) begin
          rx_in <= 1'b1; rbit <= 0; rblk <= 0; rx_n <= 0;
        end else if (rx_in) begin
          if (rbit < 8) begin
            rsh <= {rsh[6:0], (low_w < 1000)};
            rbit <= rbit + 1;
          end else if (rbit == 8) begin
            rx_eom <= (low_w < 1000);
            rbit <= 9;
          end else begin
            // the ACK bit is over: the block is complete
            rxb[rblk] <= rsh;
            rx_n <= rblk + 1;
            if (rblk == 0) begin
              rx_init <= rsh[7:4];
              rx_dest <= rsh[3:0];
              last_init <= rsh[7:4];
            end
            rbit <= 0;
            rblk <= rblk + 1;
            if (rx_eom) begin
              rx_in <= 1'b0;
              rx_msg_v <= 1'b1;
            end
          end
        end
      end
      if (low_w != 0 && cec_i) low_w <= 0;
      // a frame that stops (no falling edge for 3 bit periods) ends
      if (rx_in && since_fall > 3 * BIT_US) rx_in <= 1'b0;
      // the answers the script waits for
      if (rx_msg_v) begin
        if (rx_init == 4'd0 && rxb[1] == 8'h84 && rx_dest == 4'hF && rx_n == 5 && rxb[2] == 8'h00 && rxb[3] == 8'h00 && rxb[4] == 8'h00) got84 <= 1'b1;
        if (rx_init == 4'd0 && rxb[1] == 8'h47 && rx_dest == my && rx_n == 4 && rxb[2] == "T" && rxb[3] == "V") got47 <= 1'b1;
        if (rx_init == 4'd0 && rxb[1] == 8'h9E && rx_dest == my && rx_n == 3 && rxb[2] == 8'h05) got9e <= 1'b1;
        if (rx_init == 4'd0 && rxb[1] == 8'h87 && rx_dest == 4'hF && rx_n == 5 && rxb[2] == 8'h00 && rxb[3] == 8'h00 && rxb[4] == 8'h0C) got87 <= 1'b1;
      end
    end
  end

  // ------------------------------------------------ initiator
  typedef enum logic [3:0] { T_IDLE, T_WAIT, T_SL, T_SH, T_BL, T_BH, T_REPLY, T_END } tx_t;
  tx_t ts;
  int unsigned tm;
  int unsigned mi;                      // script step
  logic [7:0] txb [0:17];
  int unsigned txn, blk_i, bit_i, retries, tx_lo_dur, tx_per;
  logic cur_bit, samp, last_failed, lost, dest_directed, end_now, eom_bit;
  int unsigned reply_t;
  logic [3:0] dest;

  function automatic int unsigned need_periods();
    if (flt == 5'd8 && mi == 2) need_periods = 2;
    else if (last_failed) need_periods = 3;
    else if (last_init == my) need_periods = 7;
    else need_periods = 5;
  endfunction

  task automatic build(input int unsigned m);
    int i;
    dest = (flt == 5'd13 && m == 0) ? 4'd5 : 4'd0;
    txb[0] = {my, dest};
    txn = 1;
    case (m)
      1: begin txb[1] = 8'h83; txn = 2; end
      2: begin txb[1] = 8'h46; txn = 2; end
      3: begin txb[1] = 8'h9F; txn = 2; end
      4: begin txb[1] = 8'h8C; txn = 2; end
      default: txn = 1;
    endcase
    if (flt == 5'd9 && m == 1) begin
      for (i = 2; i < 17; i++) txb[i] = 8'h00;
      txn = 17;
    end
    if (flt == 5'd10 && m == 1) begin txb[2] = 8'h55; txn = 3; end         // F2: block 1 has EOM = 1, block 2 follows
    if (flt == 5'd11 && m == 1) txn = 2;
    if (flt == 5'd14 && m == 2) begin txb[1] = 8'h47; txn = 2; end
    dest_directed = (dest != 4'hF);
  endtask

  always @(posedge clk) begin
    if (!rst_n) begin
      ts <= T_IDLE; tm <= 0; mi <= 0; tx_lo <= 1'b0; tx_begin <= 1'b0; arb_lost <= 8'd0; done <= 1'b0; fail <= 1'b0; sent_frames <= 0;
      tx_busy <= 1'b0; retries <= 0; last_failed <= 1'b0; reply_t <= 0; samp <= 1'b1; lost <= 1'b0;
    end else begin
      tm <= tm + 1;
      tx_begin <= 1'b0;
      case (ts)
        T_IDLE: begin
          if (!done && since_fall > START_US && tm >= START_US) begin
            build(mi);
            ts <= T_WAIT;
            retries <= 0;
          end
        end
        T_WAIT: begin
          // signal free time since the start of the last bit, and a quiet line
          if (cec_i && !rx_in && since_fall >= need_periods() * BIT_US) begin
            tx_busy <= 1'b1;
            ts <= T_SL;
            tm <= 0;
            tx_lo <= 1'b1;
            tx_begin <= 1'b1;
            blk_i <= 0;
            bit_i <= 0;
            lost <= 1'b0;
          end
        end
        T_SL: if (tm >= ((flt == 5'd1 && mi == 1 && retries == 0) ? 3300 : 3700)) begin
          tx_lo <= 1'b0;
          ts <= T_SH;
        end
        T_SH: if (tm >= ((flt == 5'd2 && mi == 1 && retries == 0) ? 4900 : 4500)) begin
          // first data bit
          ts <= T_BL;
          tm <= 0;
          bit_i <= 0;
          blk_i <= 0;
          cur_bit <= txb[0][7];
          tx_lo <= 1'b1;
          tx_per <= BIT_US;
          tx_lo_dur <= txb[0][7] ? 600 : 1500;
        end
        T_BL, T_BH: begin
          if (tm == 1050) samp <= cec_i;
          if (ts == T_BL && tm >= tx_lo_dur) begin
            tx_lo <= 1'b0;
            ts <= T_BH;
          end
          if (tm >= tx_per) begin
            // the bit is over: examine it
            if (blk_i == 0 && bit_i < 8 && cur_bit && !samp) begin
              lost <= 1'b1;                    // arbitration lost: sent a 1, the line was low
              arb_lost <= arb_lost + 8'd1;
              tx_busy <= 1'b0;
              ts <= T_IDLE;
              tm <= 0;
              tx_lo <= 1'b0;
            end else if (bit_i == 9) begin
              // acknowledge: directed - a low is the ACK, broadcast - a low is a NACK
              if ((txb[0][3:0] != 4'hF) ? samp : !samp) begin
                // not acknowledged
                last_failed <= 1'b1;
                tx_busy <= 1'b0;
                if (retries >= ((flt == 5'd13) ? 6 : 5)) begin
                  // give up on this message
                  retries <= 0;
                  last_failed <= 1'b0;
                  mi <= mi + 1;
                  ts <= (mi >= 4) ? T_END : T_IDLE;
                  tm <= 0;
                end else begin
                  retries <= retries + 1;
                  ts <= T_WAIT;
                end
              end else begin
                last_failed <= 1'b0;
                if (end_now) begin
                  tx_busy <= 1'b0;
                  sent_frames <= sent_frames + 1;
                  ts <= T_REPLY;
                  reply_t <= 0;
                end else begin
                  blk_i <= blk_i + 1;
                  bit_i <= 0;
                  tm <= 0;
                  cur_bit <= txb[blk_i + 1][7];
                  tx_lo_dur <= txb[blk_i + 1][7] ? 600 : 1500;
                  tx_per <= BIT_US;
                  tx_lo <= 1'b1;
                  ts <= T_BL;
                end
              end
            end else begin
              // next bit of the block: data bits 0..7 (MSB first), then EOM, then ACK (a 1)
              bit_i <= bit_i + 1;
              tm <= 0;
              tx_lo <= 1'b1;
              ts <= T_BL;
              tx_per <= BIT_US;
              if (bit_i + 1 < 8) begin
                cur_bit <= txb[blk_i][7 - (bit_i + 1)];
                tx_lo_dur <= txb[blk_i][7 - (bit_i + 1)] ? ((flt == 5'd4 && mi == 1 && blk_i == 1 && bit_i == 5) ? 900 : 600)
                                                         : ((flt == 5'd5 && mi == 1 && blk_i == 1 && bit_i == 3) ? 1800 : 1500);
                if (flt == 5'd3 && mi == 1 && blk_i == 1 && bit_i == 3) tx_per <= 2900;
              end else if (bit_i + 1 == 8) begin
                cur_bit <= eom_bit;
                tx_lo_dur <= eom_bit ? 600 : 1500;
              end else begin
                cur_bit <= 1'b1;
                tx_lo_dur <= 600;
              end
            end
          end
        end
        T_REPLY: begin
          // wait for the answer of the TV model
          reply_t <= reply_t + 1;
          if ((mi == 0) || (mi == 1 && got84) || (mi == 2 && got47) || (mi == 3 && got9e) || (mi == 4 && got87)) begin
            mi <= mi + 1;
            ts <= (mi >= 4) ? T_END : T_IDLE;
            tm <= 0;
          end else if (reply_t > REPLY_TO_US) begin
            fail <= 1'b1;
            ts <= T_END;
          end
        end
        T_END: done <= 1'b1;
        default: ts <= T_IDLE;
      endcase
    end
  end

  // the block being sent: is it the last one, and what does its EOM bit say
  always_comb begin
    end_now = (blk_i == txn - 1);
    eom_bit = end_now;
    if (flt == 5'd10 && mi == 1 && blk_i == 1) eom_bit = 1'b1;       // F2: EOM on the second block, a third block follows
    if (flt == 5'd11 && mi == 1 && blk_i == 1) eom_bit = 1'b0;       // F3: the last block without EOM
  end
endmodule
