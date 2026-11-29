// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// i2c_target_regs: an I2C target (7-bit address, general call 0x06 reset) with 16 8-bit registers, the RTL twin of
// periph::i2c::RegBlock (crates/periph/src/i2c/devices.rs). Open-drain by pull-low outputs (scl_lo, sda_lo); the testbench
// wire-ANDs them with the other drivers. SCL/SDA are synchronised to clk (two flops); clk must be several times faster than SCL.
//
//   reg 0   RO  0xA5
//   reg 1   RO  count of accepted data writes (mod 256)
//   reg 2..15 RW
// The first byte of a write transfer sets the register pointer (low 4 bits); every further byte writes regs[ptr] (RO registers
// ignore it, the byte is still acknowledged) and increments the pointer. A read returns regs[ptr] and increments it.
// STRETCH_CYC > 0 holds SCL low for that many clk cycles after the acknowledge of every byte (clock stretching, UM10204 3.1.9).
//
// fault (simulation only, selected by the testbench with +FAULT=n):
//   1  the fourth data byte accepted since reset is NACKed (a protocol/scoreboard error)
//   2  a read of register 5 returns bit 0 inverted (a data error)
//   3  every acknowledge is driven 1 us (100 clk) after the SCL fall (UM10204 Table 11 tVD;ACK: 0.9 us max in Fast-mode)
//   4  in Hs-mode every acknowledge is driven 80 ns (8 clk) after the SCL fall (UM10204 Table 13 tHD;DAT: 70 ns max at 100 pF)
//   5  the Hs-mode controller code 0000 1XXX is acknowledged (UM10204 5.3.2: no device may acknowledge it)
//
// Hs-mode (UM10204 5.3, HS_EN): the target recognises S 0000 1XXX (not acknowledged, not an address), enters Hs-mode at the next
// repeated START and leaves it at the STOP (hs_o shows the mode). Hs-mode targets differ from F/S targets only in speed: this
// one needs no mode-dependent circuit but its acknowledge timing is the part a fault can break (faults 4 and 5).

module i2c_target_regs #(
  parameter logic [6:0] ADDR = 7'h2A,
  parameter int STRETCH_CYC = 0,
  parameter bit GC_EN = 1'b1,
  parameter bit HS_EN = 1'b1
) (
  input  logic       clk,
  input  logic       rst_n,
  input  logic       scl_i,
  input  logic       sda_i,
  output logic       scl_lo,
  output logic       sda_lo,
  output logic       hs_o,
  input  logic [3:0] fault
);
  typedef enum logic [3:0] {IDLE, ADDRS, ACK_PRE, ACK_DLY, ACK_HOLD, WDATA, RDATA, RACK, WAITSTOP} st_t;

  logic [2:0] scl_s, sda_s;
  always_ff @(posedge clk) begin
    if (!rst_n) begin
      scl_s <= 3'b111;
      sda_s <= 3'b111;
    end else begin
      scl_s <= {scl_s[1:0], scl_i};
      sda_s <= {sda_s[1:0], sda_i};
    end
  end
  wire scl = scl_s[1], scl_p = scl_s[2], sda = sda_s[1], sda_p = sda_s[2];
  wire scl_rise = scl & ~scl_p;
  wire scl_fall = ~scl & scl_p;
  wire start_c = scl & scl_p & sda_p & ~sda;
  wire stop_c = scl & scl_p & ~sda_p & sda;

  st_t st, nxt;
  logic [3:0] cnt;
  logic [7:0] sh, rdata, wcount;
  logic [3:0] ptr;
  logic got_ptr, is_gc, ackv, mack, hs_pend, hs;
  assign hs_o = hs;
  logic [7:0] regs [16];
  logic [7:0] dly;
  int unsigned str_cnt;
  logic [7:0] byte_in;
  logic [7:0] next_r;

  assign byte_in = {sh[6:0], sda};

  always_ff @(posedge clk) begin
    if (!rst_n) begin
      st <= IDLE;
      nxt <= IDLE;
      cnt <= 4'd0;
      sh <= 8'd0;
      rdata <= 8'd0;
      wcount <= 8'd0;
      ptr <= 4'd0;
      got_ptr <= 1'b0;
      is_gc <= 1'b0;
      ackv <= 1'b0;
      mack <= 1'b0;
      hs <= 1'b0;
      hs_pend <= 1'b0;
      sda_lo <= 1'b0;
      scl_lo <= 1'b0;
      dly <= 8'd0;
      str_cnt <= 0;
      for (int i = 0; i < 16; i++) regs[i] <= 8'd0;
      regs[0] <= 8'hA5;
    end else begin
      if (str_cnt != 0) begin
        str_cnt <= str_cnt - 1;
        if (str_cnt == 1) scl_lo <= 1'b0;
      end
      if (stop_c) begin
        hs <= 1'b0;
        hs_pend <= 1'b0;
        st <= IDLE;
        sda_lo <= 1'b0;
        cnt <= 4'd0;
      end else if (start_c) begin
        if (hs_pend) begin
          hs <= 1'b1;
          hs_pend <= 1'b0;
        end
        st <= ADDRS;
        cnt <= 4'd0;
        sda_lo <= 1'b0;
        is_gc <= 1'b0;
      end else begin
        case (st)
          ADDRS: if (scl_rise) begin
            sh <= byte_in;
            cnt <= cnt + 4'd1;
            if (cnt == 4'd7) begin
              st <= ACK_PRE;
              if (byte_in == 8'h00 && GC_EN) begin
                ackv <= 1'b1;
                nxt <= WDATA;
                is_gc <= 1'b1;
                got_ptr <= 1'b1;
              end else if (HS_EN && byte_in[7:3] == 5'b00001) begin
                // an Hs-mode controller code: not an address, not acknowledged (fault 5 acknowledges it)
                ackv <= (fault == 4'd5);
                nxt <= WAITSTOP;
                hs_pend <= 1'b1;
              end else if (byte_in[7:1] == ADDR) begin
                ackv <= 1'b1;
                nxt <= byte_in[0] ? RDATA : WDATA;
                if (!byte_in[0]) got_ptr <= 1'b0;
              end else begin
                ackv <= 1'b0;
                nxt <= WAITSTOP;
              end
            end
          end
          ACK_PRE: if (scl_fall) begin
            if (fault == 4'd3) begin
              dly <= 8'd100;
              st <= ACK_DLY;
            end else if (fault == 4'd4 && hs) begin
              dly <= 8'd8;
              st <= ACK_DLY;
            end else begin
              sda_lo <= ackv;
              st <= ACK_HOLD;
            end
          end
          ACK_DLY: begin
            if (dly == 8'd0) begin
              sda_lo <= ackv;
              st <= ACK_HOLD;
            end else dly <= dly - 8'd1;
          end
          ACK_HOLD: if (scl_fall) begin
            sda_lo <= 1'b0;
            cnt <= 4'd0;
            st <= nxt;
            if (STRETCH_CYC > 0) begin
              scl_lo <= 1'b1;
              str_cnt <= STRETCH_CYC;
            end
            if (nxt == RDATA) begin
              next_r = regs[ptr];
              if (fault == 4'd2 && ptr == 4'd5) next_r = next_r ^ 8'h01;
              rdata <= next_r;
              ptr <= ptr + 4'd1;
              sda_lo <= ~next_r[7];
            end
          end
          WDATA: if (scl_rise) begin
            sh <= byte_in;
            cnt <= cnt + 4'd1;
            if (cnt == 4'd7) begin
              st <= ACK_PRE;
              nxt <= WDATA;
              ackv <= 1'b1;
              if (is_gc) begin
                if (byte_in == 8'h06) begin
                  for (int i = 2; i < 16; i++) regs[i] <= 8'd0;
                  ptr <= 4'd0;
                  wcount <= 8'd0;
                  regs[1] <= 8'd0;
                end else begin
                  ackv <= 1'b0;
                  nxt <= WAITSTOP;
                end
              end else if (!got_ptr) begin
                ptr <= byte_in[3:0];
                got_ptr <= 1'b1;
              end else if (fault == 4'd1 && wcount == 8'd3) begin
                ackv <= 1'b0;
                nxt <= WAITSTOP;
              end else begin
                if (ptr >= 4'd2) regs[ptr] <= byte_in;
                wcount <= wcount + 8'd1;
                regs[1] <= wcount + 8'd1;
                ptr <= ptr + 4'd1;
              end
            end
          end
          RDATA: begin
            if (scl_rise) cnt <= cnt + 4'd1;
            if (scl_fall) begin
              if (cnt == 4'd8) begin
                sda_lo <= 1'b0;
                st <= RACK;
              end else if (cnt != 4'd0) sda_lo <= ~rdata[7 - cnt];
            end
          end
          RACK: begin
            if (scl_rise) mack <= ~sda;
            if (scl_fall) begin
              if (mack) begin
                next_r = regs[ptr];
                if (fault == 4'd2 && ptr == 4'd5) next_r = next_r ^ 8'h01;
                rdata <= next_r;
                ptr <= ptr + 4'd1;
                cnt <= 4'd0;
                sda_lo <= ~next_r[7];
                st <= RDATA;
                if (STRETCH_CYC > 0) begin
                  scl_lo <= 1'b1;
                  str_cnt <= STRETCH_CYC;
                end
              end else begin
                sda_lo <= 1'b0;
                st <= WAITSTOP;
              end
            end
          end
          default: ;
        endcase
      end
    end
  end
endmodule
