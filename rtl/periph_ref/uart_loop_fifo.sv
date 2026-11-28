// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// uart_loop_fifo: a UART loopback with a FIFO. A 16x oversampling receiver (start-bit re-check at mid-bit, every bit sampled
// 16 ticks apart; periph::uart::Rx is its model) pushes good characters into a DEPTH-deep FIFO; a transmitter pops the FIFO and
// sends every character back with the same format. Characters with a parity or framing error (a break included) are dropped and
// counted in err_cnt; a character that finds the FIFO full is dropped and counted in ovf_cnt.
//
//   DIV         clock cycles per bit, a multiple of 16
//   DATA_BITS   5..8 (received characters are returned right-aligned in the low bits)
//   PARITY      0 none, 1 odd, 2 even, 3 mark, 4 space
//   STOP        1 or 2 stop bits transmitted (the receiver checks the first)
//
// fault (simulation only, selected by the testbench with +FAULT=n):
//   1  the transmitter inverts the parity bit (checker UART-R2; needs PARITY != 0)
//   2  the transmitter's stop bit lasts half a bit (checker UART-R4: the next start bit comes early)
//   3  the transmitter inverts data bit 0 (a data error: the model's scoreboard)
//   4  the transmitter's bit time is 6 % too long (checker UART-R3)

module uart_loop_fifo #(
  parameter int DIV = 160,
  parameter int DATA_BITS = 8,
  parameter int PARITY = 0,
  parameter int STOP = 1,
  parameter int DEPTH = 16
) (
  input  logic       clk,
  input  logic       rst_n,
  input  logic       rxd,
  output logic       txd,
  output logic [7:0] err_cnt,
  output logic [7:0] ovf_cnt,
  input  logic [3:0] fault
);
  localparam int TICK = DIV / 16;
  localparam int PAR_BIT = (PARITY != 0) ? 1 : 0;

  function automatic logic parity_bit(input logic [7:0] d);
    logic x;
    x = ^(d & ((9'd1 << DATA_BITS) - 1));
    case (PARITY)
      1: parity_bit = ~x;     // odd: the total number of ones is odd
      2: parity_bit = x;      // even
      3: parity_bit = 1'b1;   // mark
      default: parity_bit = 1'b0;  // space
    endcase
  endfunction

  // ---- receiver
  logic [1:0] rxs;
  always_ff @(posedge clk) rxs <= rst_n ? {rxs[0], rxd} : 2'b11;
  wire rx_in = rxs[1];

  typedef enum logic [1:0] {R_IDLE, R_SAMP, R_MARK} rst_t;
  rst_t rs;
  int unsigned tcnt;          // clock cycles within a tick
  logic [4:0] tk;             // ticks since the last sample point
  logic [3:0] bidx;           // 0 = start re-check, 1..DATA_BITS data, then parity, then stop
  logic [7:0] rsh;
  logic rpar;
  logic [7:0] fifo [DEPTH];
  int unsigned wp, rp, cnt;
  logic push;
  logic [7:0] push_d;

  always_ff @(posedge clk) begin
    push <= 1'b0;
    if (!rst_n) begin
      rs <= R_IDLE;
      tcnt <= 0;
      tk <= 0;
      bidx <= 0;
      rsh <= 0;
      rpar <= 0;
      err_cnt <= 0;
      ovf_cnt <= 0;
    end else begin
      case (rs)
        R_IDLE: if (!rx_in) begin
          rs <= R_SAMP;
          tcnt <= 0;
          tk <= 0;
          bidx <= 0;
          rsh <= 0;
        end
        R_MARK: if (rx_in) rs <= R_IDLE;
        R_SAMP: begin
          if (tcnt == TICK - 1) begin
            tcnt <= 0;
            tk <= tk + 5'd1;
            // sample points: 8 ticks after the (detected) falling edge, then every 16 ticks
            if ((bidx == 0 && tk == 5'd7) || (bidx != 0 && tk == 5'd15)) begin
              tk <= 0;
              if (bidx == 0) begin
                if (rx_in) rs <= R_IDLE;  // a glitch, not a start bit
                else bidx <= 1;
              end else if (bidx <= DATA_BITS) begin
                rsh[bidx - 1] <= rx_in;
                bidx <= bidx + 4'd1;
              end else if (PAR_BIT && bidx == DATA_BITS + 1) begin
                rpar <= rx_in;
                bidx <= bidx + 4'd1;
              end else begin
                // the stop bit
                if (!rx_in || (PAR_BIT && (rpar != parity_bit(rsh)))) begin
                  err_cnt <= err_cnt + 8'd1;
                  rs <= rx_in ? R_IDLE : R_MARK;
                end else begin
                  if (cnt == DEPTH) ovf_cnt <= ovf_cnt + 8'd1;
                  else begin
                    push <= 1'b1;
                    push_d <= rsh & ((8'd1 << DATA_BITS) - 8'd1);
                  end
                  rs <= R_IDLE;
                end
              end
            end
          end else tcnt <= tcnt + 1;
        end
        default: rs <= R_IDLE;
      endcase
    end
  end

  // ---- FIFO
  logic pop;
  logic [7:0] pop_d;
  always_ff @(posedge clk) begin
    if (!rst_n) begin
      wp <= 0;
      rp <= 0;
      cnt <= 0;
    end else begin
      if (push) begin
        fifo[wp] <= push_d;
        wp <= (wp == DEPTH - 1) ? 0 : wp + 1;
      end
      if (pop) rp <= (rp == DEPTH - 1) ? 0 : rp + 1;
      cnt <= cnt + (push ? 1 : 0) - (pop ? 1 : 0);
    end
  end
  assign pop_d = fifo[rp];

  // ---- transmitter: bit index 0 = start, 1..DATA_BITS data (LSB first), PAR_IDX parity, STOP_IDX the stop bit(s)
  typedef enum logic [1:0] {T_IDLE, T_SEND} tst_t;
  tst_t ts;
  int unsigned bcnt;      // clock cycles within the current bit
  int unsigned blen;      // length of the current bit in clock cycles
  int unsigned tb_i;
  logic [7:0] tsh;
  localparam int PAR_IDX = 1 + DATA_BITS;
  localparam int STOP_IDX = 1 + DATA_BITS + PAR_BIT;
  int unsigned bitlen;
  assign bitlen = (fault == 4'd4) ? DIV + (DIV * 6) / 100 : DIV;
  int unsigned ni;
  logic just_ended;   // the shift register has just finished a character (fault 2 chains the next one at once)

  always_ff @(posedge clk) begin
    pop <= 1'b0;
    if (!rst_n) begin
      ts <= T_IDLE;
      txd <= 1'b1;
      bcnt <= 0;
      blen <= 0;
      tb_i <= 0;
      tsh <= 0;
      just_ended <= 1'b0;
    end else begin
      case (ts)
        T_IDLE: begin
          txd <= 1'b1;
          just_ended <= 1'b0;
          // fault 2 sends characters in pairs (it waits for two in the FIFO) so that short stop bits are followed by a start bit
          if (cnt >= ((fault == 4'd2 && !just_ended) ? 2 : 1) && !pop) begin
            tsh <= (fault == 4'd3) ? (pop_d ^ 8'h01) : pop_d;
            pop <= 1'b1;
            ts <= T_SEND;
            tb_i <= 0;
            bcnt <= 0;
            blen <= bitlen;
            txd <= 1'b0;  // start bit
          end
        end
        T_SEND: begin
          if (bcnt == blen - 1) begin
            bcnt <= 0;
            ni = tb_i + 1;
            tb_i <= ni;
            if (ni <= DATA_BITS) begin
              txd <= tsh[ni - 1];
              blen <= bitlen;
            end else if (PAR_BIT != 0 && ni == PAR_IDX) begin
              txd <= (fault == 4'd1) ? ~parity_bit(tsh) : parity_bit(tsh);
              blen <= bitlen;
            end else if (ni == STOP_IDX) begin
              txd <= 1'b1;
              blen <= (fault == 4'd2) ? DIV / 2 : bitlen * STOP;
            end else begin
              // the stop bit(s) ended: idle, or straight into the next character
              ts <= T_IDLE;
              txd <= 1'b1;
              just_ended <= 1'b1;
            end
          end else bcnt <= bcnt + 1;
        end
        default: ts <= T_IDLE;
      endcase
    end
  end
endmodule
