// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// scdc_master: the Source side of the Status and Control Data Channel (HDMI Specification 2.1 section 10.4; I2C 7-bit address 0x54, Standard-mode timing: 5 us SCL low, 5 us high),
// written from the specification text. After the E-EDID was read (`go`):
//   1. writes Source_Version = 1 (10.4.1.2),
//   2. with RR = 1 sets RR_Enable (10.4.1.6, the Read Request feature, 10.4.4),
//   3. configures the TMDS link: with a change of the TMDS_Bit_Clock_Ratio it first stops the TMDS clock (`tmds_run` = 0, 6.1.3.2 step 1), writes TMDS_Configuration (Scrambling_Enable
//      bit 0, TMDS_Bit_Clock_Ratio bit 1), waits gap_us and restarts the clock; `scr_en` rises when the write completes (6.1.3.1: scrambled video only after the write),
//   4. then either polls the Update Flags (Update Read, Figure 10-1, every POLL_US) or, with RR = 1, waits for a sink-initiated START (Read Request, 10.4.4: SDA pulled low by the
//      sink while the bus is idle) and answers it with an Update Read; every flag read set is written back (10.4.1.3) before the flags are read again,
//   5. reads TMDS_Scrambler_Status (offset 0x21, combined format read, Figure 10-2) until it is 1 (at most 200 ms after the start of scrambled video, 6.1.3.1) and sets `done`.
//
// fault (one defect per run):
//   1 HDMI2-R1   Scrambling_Enable not written (ratio 1/40 only)           2 HDMI2-R2   ratio written 0 although the character rate is above 340 Mcsc
//   3 HDMI2-R4   scrambling enabled in the sink but the source does not scramble                                           11 HDMI2-S3  Source_Version written 2
//   12 HDMI2-S15 RR_Enable written although the sink's RR_Capable is 0     13 HDMI2-S16 FLT_no_retrain written (CONFIG_0 = 3)
//   14 HDMI2-R12 the clock resumes 0.5 ms after the ratio write            15 HDMI2-R13 the clock resumes 120 ms after the ratio write
//   16 HDMI2-S7  the Update Flags are read once only (no polling)          17 HDMI2-S8  flags read set are not written back
//   19 (with the sink's RR_FAULT) the source never answers a Read Request
//   18 HDMI2-S1  the SCDC is accessed although the sink has no SCDC (HF-VSDB without SCDC_Present)
`timescale 1ps/1ps

module scdc_master #(
  parameter int CYC_PER_US = 10,
  parameter int SCR = 1,         // 1: enable scrambling
  parameter int RATIO40 = 0,     // 1: TMDS_Bit_Clock_Ratio 1/40 (character rate above 340 Mcsc)
  parameter int RR = 0,          // 1: use the Read Request instead of polling
  parameter int NPOLL = 3,       // polls of the flags after the status became 1
  parameter int SCDC = 1         // the sink's HF-VSDB has SCDC_Present (0: no SCDC access, except with fault 18)
) (
  input  logic       clk,
  input  logic       rst_n,
  input  logic       go,
  input  logic [15:0] poll_us,   // polling interval
  input  logic [15:0] gap_us,    // clock off time around the ratio write: between 1 ms and 100 ms (6.1.3.2)
  input  logic [15:0] start_us,  // delay before the first transaction
  input  logic [7:0] fault,
  input  logic       scl_i,
  input  logic       sda_i,
  output logic       scl_lo,
  output logic       sda_lo,
  output logic       tmds_run,
  output logic       scr_en,
  output logic       done,
  output logic       cfg_done,   // TMDS_Configuration written
  output logic [31:0] n_tx,
  output logic [31:0] n_rr
);
  localparam int BIT_C = 10 * CYC_PER_US;     // 10 us per bit: 100 kHz
  localparam int HALF = BIT_C / 2;

  // ---- I2C byte engine
  typedef enum logic [3:0] { E_IDLE, E_START, E_BITS, E_RSTART, E_STOP, E_DONE } eng_t;
  eng_t eng;
  int cc;
  logic [8:0] sh;           // byte being sent (8 bits + ack slot) / received
  int nbit;
  logic is_read_byte;
  logic ack_n;              // the acknowledge slot sampled (1 = NACK)
  logic [7:0] rbyte;
  logic byte_done;
  logic [7:0] tx_byte;
  logic tx_read, tx_ack_send;     // read byte: send ACK (0) or NACK (1) after it
  logic cmd_byte, cmd_start, cmd_rstart, cmd_stop, cmd_skipstart;

  // bit-level
  always_ff @(posedge clk) begin
    if (!rst_n) begin
      eng <= E_IDLE; cc <= 0; scl_lo <= 1'b0; sda_lo <= 1'b0; byte_done <= 1'b0; nbit <= 0; ack_n <= 1'b1; rbyte <= 8'd0; sh <= 9'h1FF;
    end else begin
      byte_done <= 1'b0;
      case (eng)
        E_IDLE: begin
          scl_lo <= 1'b0; sda_lo <= 1'b0; cc <= 0;
          if (cmd_start) eng <= E_START;
          else if (cmd_skipstart) begin eng <= E_BITS; scl_lo <= 1'b1; cc <= 0; nbit <= 0; end    // answer to a sink START: SDA is already low
          else if (cmd_stop) eng <= E_STOP;
        end
        E_START: begin   // bus free: SDA falls while SCL is high, hold, then SCL low
          cc <= cc + 1;
          if (cc == 0) sda_lo <= 1'b1;
          if (cc == HALF) begin scl_lo <= 1'b1; eng <= E_IDLE; cc <= 0; sda_lo <= 1'b1; end
          if (cc == HALF) eng <= E_BITS;
          if (cc == HALF) nbit <= 0;
        end
        E_BITS: begin
          // SCL low from cc 0, data set at cc 10 (MSB first), SCL released at HALF (clock stretching waits), sampled at BIT_C - 10, next bit at BIT_C
          if (nbit == 0 && cc == 0 && !cmd_byte) begin
            // no byte pending: hold (SCL low, SDA as is) until a command comes
            if (cmd_rstart) eng <= E_RSTART;
            else if (cmd_stop) eng <= E_STOP;
          end else begin
            if (cc < BIT_C - 1) begin
              if (!(cc == HALF - 1 && !scl_i && !scl_lo)) cc <= cc + 1;
            end else begin
              cc <= 0;
              if (nbit == 8) begin
                nbit <= 0; byte_done <= 1'b1;
              end else nbit <= nbit + 1;
            end
            if (cc == 0) scl_lo <= 1'b1;
            if (cc == 10) begin
              if (nbit < 8) sda_lo <= tx_read ? 1'b0 : !tx_byte[7 - nbit];       // writing: pull low for a 0; reading: release
              else sda_lo <= tx_read ? tx_ack_send == 1'b0 : 1'b0;               // ack slot: read byte: ACK = pull low (tx_ack_send 0); write byte: release
            end
            if (cc == HALF) scl_lo <= 1'b0;
            if (cc == BIT_C - 10) begin
              if (nbit < 8) begin if (tx_read) rbyte[7 - nbit] <= sda_i; end
              else ack_n <= sda_i;
            end
          end
        end
        E_RSTART: begin   // repeated START: SCL low, release SDA, SCL high, SDA low
          cc <= cc + 1;
          if (cc == 0) begin scl_lo <= 1'b1; sda_lo <= 1'b0; end
          if (cc == HALF) scl_lo <= 1'b0;
          if (cc == HALF + HALF) sda_lo <= 1'b1;
          if (cc == HALF + HALF + HALF) begin scl_lo <= 1'b1; cc <= 0; eng <= E_BITS; nbit <= 0; end
        end
        E_STOP: begin
          cc <= cc + 1;
          if (cc == 0) begin scl_lo <= 1'b1; sda_lo <= 1'b1; end
          if (cc == HALF) scl_lo <= 1'b0;
          if (cc == HALF + HALF) sda_lo <= 1'b0;
          if (cc == HALF + HALF + HALF) begin eng <= E_DONE; cc <= 0; end
        end
        E_DONE: begin eng <= E_IDLE; cc <= 0; byte_done <= 1'b1; end
        default: eng <= E_IDLE;
      endcase
    end
  end

  // ---- the sequencer
  typedef enum logic [5:0] {
    S_IDLE, S_VER, S_RRE, S_CLKOFF, S_CFG, S_GAP, S_CLKON, S_WAITSCR,
    S_POLL_WAIT, S_UPD, S_WB, S_STAT, S_FIN
  } seq_t;
  seq_t sq;
  // a transaction is a list of byte commands: step counts through it
  int step;
  int wait_c;
  logic [7:0] flags0, flags1, status;
  int polls;
  logic status_ok;
  int since_cfg;
  logic scr_started;
  logic busy_tx;
  logic [7:0] w_off, w_val;
  logic [31:0] ntx;
  logic [31:0] nrr;
  logic sink_start_seen;
  int idle_c;

  assign n_tx = ntx;
  assign n_rr = nrr;

  // command pulses are driven combinationally from (sq, step) while the engine is ready
  logic eng_ready;
  assign eng_ready = (eng == E_IDLE) || (eng == E_BITS && nbit == 0 && cc == 0);

  // transaction programs: W3 = START, A8, off, val, STOP; UPD = START (or answer), A9, read, read(NACK), STOP; STAT = START, A8, 0x21, Sr, A9, read(NACK), STOP
  task automatic issue(input logic [7:0] b, input logic rd, input logic nack);
    tx_byte <= b; tx_read <= rd; tx_ack_send <= nack;
  endtask

  always_ff @(posedge clk) begin
    if (!rst_n) begin
      sq <= S_IDLE; step <= 0; wait_c <= 0; tmds_run <= 1'b0; cfg_done <= 1'b0; scr_en <= 1'b0; done <= 1'b0; flags0 <= 8'd0; flags1 <= 8'd0; status <= 8'd0; polls <= 0; status_ok <= 1'b0;
      cmd_byte <= 1'b0; cmd_start <= 1'b0; cmd_rstart <= 1'b0; cmd_stop <= 1'b0; cmd_skipstart <= 1'b0; tx_byte <= 8'd0; tx_read <= 1'b0; tx_ack_send <= 1'b0;
      ntx <= 0; nrr <= 0; scr_started <= 1'b0; since_cfg <= 0; w_off <= 8'd0; w_val <= 8'd0; sink_start_seen <= 1'b0; idle_c <= 0;
    end else begin
      cmd_start <= 1'b0; cmd_rstart <= 1'b0; cmd_stop <= 1'b0; cmd_byte <= 1'b0; cmd_skipstart <= 1'b0;
      if (sq == S_IDLE && go) begin wait_c <= wait_c + 1; if (wait_c >= start_us * CYC_PER_US) begin sq <= (SCDC == 0 && fault != 8'd18) ? S_FIN : S_VER; wait_c <= 0; tmds_run <= (SCDC == 0 && fault != 8'd18); done <= (SCDC == 0 && fault != 8'd18); end end
      case (sq)
        S_IDLE: ;
        S_VER, S_RRE, S_CFG, S_WB: begin
          // write transaction: START, A8, off, val, STOP
          if (step == 0) begin
            w_off <= (sq == S_VER) ? 8'h02 : (sq == S_RRE) ? 8'h30 : (sq == S_CFG) ? 8'h20 : 8'h10;
            w_val <= (sq == S_VER) ? ((fault == 8'd11) ? 8'd2 : 8'd1) :
                     (sq == S_RRE) ? ((fault == 8'd13) ? 8'd3 : 8'd1) :
                     (sq == S_CFG) ? ((fault == 8'd1) ? 8'd2 : (fault == 8'd2) ? 8'd1 : 8'(SCR) | 8'(RATIO40 << 1)) :
                     flags0;
            cmd_start <= 1'b1; step <= 1;
          end else if (step == 1 && eng == E_BITS && nbit == 0 && cc == 0) begin issue(8'hA8, 1'b0, 1'b0); cmd_byte <= 1'b1; step <= 2; end
          else if (step == 2 && byte_done) begin step <= ack_n ? 7 : 3; end      // address not acknowledged (no SCDC at 0x54): STOP, no further clock pulse (UM10204 3.1.6)
          else if (step == 3 && eng == E_BITS && nbit == 0 && cc == 0) begin issue(w_off, 1'b0, 1'b0); cmd_byte <= 1'b1; step <= 4; end
          else if (step == 4 && byte_done) begin step <= 5; end
          else if (step == 5 && eng == E_BITS && nbit == 0 && cc == 0) begin issue(w_val, 1'b0, 1'b0); cmd_byte <= 1'b1; step <= 6; end
          else if (step == 6 && byte_done) begin step <= 7; end
          else if (step == 7 && eng == E_BITS && nbit == 0 && cc == 0) begin cmd_stop <= 1'b1; step <= 8; end
          else if (step == 8 && byte_done) step <= 9;
          else if (step == 9) begin
            step <= 0; ntx <= ntx + 1;
            case (sq)
              S_VER: sq <= (RR != 0 || fault == 8'd12) ? S_RRE : S_CLKOFF;
              S_RRE: sq <= S_CLKOFF;
              S_CFG: begin sq <= S_GAP; cfg_done <= 1'b1; scr_en <= (SCR != 0 && fault != 8'd3 && fault != 8'd1); wait_c <= 0; end
              S_WB: sq <= S_STAT;
              default: ;
            endcase
          end
        end
        S_CLKOFF: begin
          // 6.1.3.2 step 1: suspend the TMDS clock and data before the write when the ratio changes (RATIO40 = 1); with ratio 1/10 nothing changes
          tmds_run <= 1'b0;
          sq <= S_CFG; step <= 0;
        end
        S_GAP: begin
          // the clock resumes gap_us after the write (1 ms .. 100 ms); with an unchanged ratio there is nothing to wait for
          wait_c <= wait_c + 1;
          if (RATIO40 == 0 || wait_c >= ((fault == 8'd14) ? 500 : (fault == 8'd15) ? 120000 : gap_us) * CYC_PER_US) begin tmds_run <= 1'b1; sq <= S_WAITSCR; wait_c <= 0; end
        end
        S_WAITSCR: begin
          wait_c <= wait_c + 1;
          if (wait_c > 200 * CYC_PER_US) begin sq <= S_POLL_WAIT; wait_c <= 0; end
        end
        S_POLL_WAIT: begin
          // polling every POLL_US, or the Read Request: the sink pulls SDA low with SCL high and the bus idle
          wait_c <= wait_c + 1;
          if (RR != 0) begin
            if (scl_i && !sda_i && eng == E_IDLE) idle_c <= idle_c + 1; else idle_c <= 0;
            if (idle_c == 3 && fault != 8'd19) begin cmd_skipstart <= 1'b1; sq <= S_UPD; step <= 1; nrr <= nrr + 1; idle_c <= 0; end
          end else if (wait_c >= poll_us * CYC_PER_US && !(fault == 8'd16 && polls >= 1)) begin
            sq <= S_UPD; step <= 0; wait_c <= 0;
          end
        end
        S_UPD: begin
          // Update Read: START, A9, byte (0x10), byte (0x11, NACK), STOP
          if (step == 0) begin cmd_start <= 1'b1; step <= 1; end
          else if (step == 1 && eng == E_BITS && nbit == 0 && cc == 0) begin issue(8'hA9, 1'b0, 1'b0); cmd_byte <= 1'b1; step <= 2; end
          else if (step == 2 && byte_done) step <= ack_n ? 7 : 3;
          else if (step == 3 && eng == E_BITS && nbit == 0 && cc == 0) begin issue(8'h00, 1'b1, 1'b0); cmd_byte <= 1'b1; step <= 4; end
          else if (step == 4 && byte_done) begin flags0 <= rbyte; step <= 5; end
          else if (step == 5 && eng == E_BITS && nbit == 0 && cc == 0) begin issue(8'h00, 1'b1, 1'b1); cmd_byte <= 1'b1; step <= 6; end
          else if (step == 6 && byte_done) begin flags1 <= rbyte; step <= 7; end
          else if (step == 7 && eng == E_BITS && nbit == 0 && cc == 0) begin cmd_stop <= 1'b1; step <= 8; end
          else if (step == 8 && byte_done) step <= 9;
          else if (step == 9) begin
            step <= 0; ntx <= ntx + 1; polls <= polls + 1;
            if (flags0 != 8'd0 && fault != 8'd17) sq <= S_WB;      // write the value read back (clears the flags)
            else sq <= S_STAT;
          end
        end
        S_STAT: begin
          // combined read of offset 0x21: START, A8, 0x21, Sr, A9, byte (NACK), STOP
          if (step == 0) begin cmd_start <= 1'b1; step <= 1; end
          else if (step == 1 && eng == E_BITS && nbit == 0 && cc == 0) begin issue(8'hA8, 1'b0, 1'b0); cmd_byte <= 1'b1; step <= 2; end
          else if (step == 2 && byte_done) step <= ack_n ? 10 : 3;
          else if (step == 3 && eng == E_BITS && nbit == 0 && cc == 0) begin issue(8'h21, 1'b0, 1'b0); cmd_byte <= 1'b1; step <= 4; end
          else if (step == 4 && byte_done) step <= 5;
          else if (step == 5 && eng == E_BITS && nbit == 0 && cc == 0) begin cmd_rstart <= 1'b1; step <= 20; end
          else if (step == 20 && eng == E_RSTART) step <= 6;
          else if (step == 6 && eng == E_BITS && nbit == 0 && cc == 0) begin issue(8'hA9, 1'b0, 1'b0); cmd_byte <= 1'b1; step <= 7; end
          else if (step == 7 && byte_done) step <= ack_n ? 10 : 8;
          else if (step == 8 && eng == E_BITS && nbit == 0 && cc == 0) begin issue(8'h00, 1'b1, 1'b1); cmd_byte <= 1'b1; step <= 9; end
          else if (step == 9 && byte_done) begin status <= rbyte; step <= 10; end
          else if (step == 10 && eng == E_BITS && nbit == 0 && cc == 0) begin cmd_stop <= 1'b1; step <= 11; end
          else if (step == 11 && byte_done) step <= 12;
          else if (step == 12) begin
            step <= 0; ntx <= ntx + 1;
            if (status[0] || SCR == 0) status_ok <= 1'b1;
            if ((status[0] || SCR == 0) && polls >= NPOLL) begin sq <= S_FIN; done <= 1'b1; end
            else sq <= S_POLL_WAIT;
          end
        end
        S_FIN: ;
        default: sq <= S_IDLE;
      endcase
    end
  end
endmodule
