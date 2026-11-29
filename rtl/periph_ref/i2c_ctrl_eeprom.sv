// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// i2c_ctrl_eeprom: an I2C controller (UM10204 section 3.1, 400 kHz Fast-mode timing at a 100 MHz clk) with a built-in test
// sequencer for a 24Cxx EEPROM (the behaviour of periph::i2c::Eeprom, crates/periph/src/i2c/devices.rs). It does what an EEPROM
// driver does:
//   page write   S dev+W [addr_hi] addr_lo data x wl P  (wl = 1 .. PAGE + 2 bytes: more than a page wraps inside the page)
//   ACK polling  S dev+W, a not-acknowledge (write cycle running) -> P, wait, again; an acknowledge -> P
//   sequential read of the whole page   S dev+W addr Sr dev+R data x PAGE (ACK all but the last) P
// and compares every byte read with a shadow copy of the memory it keeps itself (page wrap included). Addresses are random inside
// 2**ABITS bytes. A NACK where an ACK is due, a missing write cycle end (poll limit) or a data mismatch sets `fail`; `done` after N
// write / poll / read rounds. Open-drain by pull-low outputs; SCL is released and its HIGH time counted from the moment SCL is
// seen HIGH (clock stretching is waited out).
//
//   DEV         7-bit device address (the EEPROM's 0x50)
//   ADDR_BYTES  memory address bytes (1: 24C02, 2: 24C256)
//   PAGE        page size (8 / 64)
//
// fault (simulation only, selected by the testbench with +FAULT=n):
//   1  no acknowledge polling: the read follows the write at once (the EEPROM NACKs its address during the write cycle: fail)
//   2  the third data byte of every write is sent with bit 0 inverted (the read-back mismatch: fail)
//   3  STOP set-up 0.5 us (UM10204 Table 11 tSU;STO min 0.6 us)  -> I2C-T9
//   4  bus free time 1.0 us (tBUF min 1.3 us)                     -> I2C-T10
//   5  START hold 0.5 us (tHD;STA min 0.6 us)                     -> I2C-T2
//   6  repeated START set-up 0.5 us (tSU;STA min 0.6 us)          -> I2C-T1
//   7  SCL LOW 1.1 us (tLOW min 1.3 us)                           -> I2C-T3
//   8  SCL HIGH 0.4 us (tHIGH min 0.6 us)                         -> I2C-T4

module i2c_ctrl_eeprom #(
  parameter logic [6:0] DEV = 7'h50,
  parameter int ADDR_BYTES = 1,
  parameter int PAGE = 8,
  parameter int ABITS = 8,
  parameter int N = 6,
  parameter int SEED = 1,
  parameter int LOW_CYC = 150,
  parameter int HIGH_CYC = 100,
  parameter int HD_STA = 70,
  parameter int SU_STA = 70,
  parameter int SU_STO = 70,
  parameter int BUF_CYC = 140,
  parameter int HD_DAT = 20,
  parameter int POLL_GAP = 500,
  parameter int POLL_MAX = 400
) (
  input  logic       clk,
  input  logic       rst_n,
  input  logic       scl_i,
  input  logic       sda_i,
  output logic       scl_lo,
  output logic       sda_lo,
  output logic       done,
  output logic       fail,
  input  logic [3:0] fault
);
  localparam int MEMSZ = 1 << ABITS;
  wire [31:0] LOW_E = (fault == 4'd7) ? 32'd110 : 32'(LOW_CYC);

  // ---------------------------------------------------------------- bit-level engine
  typedef enum logic [4:0] {
    P_IDLE, P_ST_BUF, P_ST_SDA, P_SR_SDA, P_SR_SCL, P_SR_WH, P_SR_SU, P_SR_HD,
    P_BIT_SET, P_BIT_LOW, P_BIT_WH, P_BIT_HIGH, P_STP_SDA, P_STP_LOW, P_STP_WH, P_STP_SU
  } ph_t;
  localparam logic [1:0] C_START = 2'd0, C_WR = 2'd1, C_RD = 2'd2, C_STOP = 2'd3;

  ph_t ph;
  logic [1:0] scl_s, sda_s;
  logic       cmd_v;
  logic [1:0] cmd;
  logic [7:0] cdata;
  logic       cack;
  logic       rsp_v, rsp_nack;
  logic [7:0] rsp_data;
  logic       scl_held;
  int unsigned tmr, lowc, bufc;
  logic [3:0] bitn;
  logic [7:0] sh;
  logic       rd_mode;

  wire [31:0] su_sto_e = (fault == 4'd3) ? 32'd50 : 32'(SU_STO);
  wire [31:0] buf_e = (fault == 4'd4) ? 32'd100 : 32'(BUF_CYC);
  wire [31:0] hd_sta_e = (fault == 4'd5) ? 32'd50 : 32'(HD_STA);
  wire [31:0] su_sta_e = (fault == 4'd6) ? 32'd50 : 32'(SU_STA);
  wire [31:0] high_e = (fault == 4'd8) ? 32'd40 : 32'(HIGH_CYC);

  always_ff @(posedge clk) begin
    rsp_v <= 1'b0;
    if (!rst_n) begin
      ph <= P_IDLE;
      scl_s <= 2'b11;
      sda_s <= 2'b11;
      scl_lo <= 1'b0;
      sda_lo <= 1'b0;
      scl_held <= 1'b0;
      tmr <= 0;
      lowc <= 0;
      bufc <= 32'd100000;
      bitn <= 0;
      sh <= 0;
      rd_mode <= 1'b0;
      rsp_nack <= 1'b0;
      rsp_data <= 0;
    end else begin
      scl_s <= {scl_s[0], scl_i};
      sda_s <= {sda_s[0], sda_i};
      tmr <= tmr + 1;
      if (lowc != 32'hFFFFFFFF) lowc <= lowc + 1;
      if (bufc != 32'hFFFFFFFF) bufc <= bufc + 1;
      case (ph)
        P_IDLE: if (cmd_v) begin
          tmr <= 0;
          case (cmd)
            C_START: ph <= scl_held ? P_SR_SDA : P_ST_BUF;
            C_STOP: ph <= P_STP_SDA;
            default: begin
              rd_mode <= (cmd == C_RD);
              sh <= cdata;
              bitn <= 0;
              ph <= P_BIT_SET;
            end
          endcase
        end
        // START from an idle bus
        P_ST_BUF: if (bufc >= buf_e && scl_s[1] && sda_s[1]) begin
          sda_lo <= 1'b1;
          tmr <= 0;
          ph <= P_ST_SDA;
        end
        P_ST_SDA: if (tmr >= hd_sta_e) begin
          scl_lo <= 1'b1;
          scl_held <= 1'b1;
          lowc <= 0;
          rsp_v <= 1'b1;
          rsp_nack <= 1'b0;
          ph <= P_IDLE;
        end
        // repeated START: SCL is LOW
        P_SR_SDA: if (lowc >= HD_DAT) begin
          sda_lo <= 1'b0;
          ph <= P_SR_SCL;
        end
        P_SR_SCL: if (lowc >= LOW_E) begin
          scl_lo <= 1'b0;
          ph <= P_SR_WH;
        end
        P_SR_WH: if (scl_s[1]) begin
          tmr <= 0;
          ph <= P_SR_SU;
        end
        P_SR_SU: if (tmr >= su_sta_e) begin
          sda_lo <= 1'b1;
          tmr <= 0;
          ph <= P_SR_HD;
        end
        P_SR_HD: if (tmr >= hd_sta_e) begin
          scl_lo <= 1'b1;
          lowc <= 0;
          rsp_v <= 1'b1;
          rsp_nack <= 1'b0;
          ph <= P_IDLE;
        end
        // one clock pulse: bit 0..7 data, bit 8 acknowledge
        P_BIT_SET: if (lowc >= HD_DAT) begin
          if (!rd_mode) sda_lo <= (bitn < 8) ? !sh[7] : 1'b0;
          else sda_lo <= (bitn < 8) ? 1'b0 : cack;
          ph <= P_BIT_LOW;
        end
        P_BIT_LOW: if (lowc >= LOW_E) begin
          scl_lo <= 1'b0;
          ph <= P_BIT_WH;
        end
        P_BIT_WH: if (scl_s[1]) begin
          tmr <= 0;
          ph <= P_BIT_HIGH;
        end
        P_BIT_HIGH: if (tmr >= high_e) begin
          scl_lo <= 1'b1;
          lowc <= 0;
          bitn <= bitn + 4'd1;
          if (bitn < 8) begin
            if (!rd_mode) sh <= {sh[6:0], 1'b0};
            else sh <= {sh[6:0], sda_s[1]};
            ph <= P_BIT_SET;
          end else begin
            // the acknowledge clock is over
            rsp_v <= 1'b1;
            rsp_nack <= rd_mode ? 1'b0 : sda_s[1];
            rsp_data <= sh;
            ph <= P_IDLE;
          end
        end
        // STOP: SCL is LOW
        P_STP_SDA: if (lowc >= HD_DAT) begin
          sda_lo <= 1'b1;
          ph <= P_STP_LOW;
        end
        P_STP_LOW: if (lowc >= LOW_E) begin
          scl_lo <= 1'b0;
          ph <= P_STP_WH;
        end
        P_STP_WH: if (scl_s[1]) begin
          tmr <= 0;
          ph <= P_STP_SU;
        end
        P_STP_SU: if (tmr >= su_sto_e) begin
          sda_lo <= 1'b0;
          scl_held <= 1'b0;
          bufc <= 0;
          rsp_v <= 1'b1;
          rsp_nack <= 1'b0;
          ph <= P_IDLE;
        end
        default: ph <= P_IDLE;
      endcase
    end
  end

  // ---------------------------------------------------------------- the EEPROM driver sequence
  typedef enum logic [5:0] {
    Q_NEXT, Q_W_START, Q_W_DEV, Q_W_AH, Q_W_AL, Q_W_DATA, Q_W_STOP,
    Q_P_START, Q_P_DEV, Q_P_STOP, Q_P_GAP,
    Q_R_START, Q_R_DEV, Q_R_AH, Q_R_AL, Q_R_RS, Q_R_DEVR, Q_R_DATA, Q_R_STOP,
    Q_ERR_STOP, Q_DONE
  } q_t;
  q_t q;
  logic issued;
  logic [7:0] shadow [MEMSZ];
  logic [31:0] lfsr;
  int unsigned it, wa, wl, k, ptr, polls, gap, tpolls;
  logic [7:0] dbyte;
  logic polled_ok;

  function automatic logic [31:0] step(input logic [31:0] x);
    logic [31:0] y;
    y = x ^ (x << 13);
    y = y ^ (y >> 17);
    y = y ^ (y << 5);
    return y;
  endfunction

  wire [7:0] dev_w = {DEV, 1'b0};
  wire [7:0] dev_r = {DEV, 1'b1};
  wire [31:0] base = wa & ~(PAGE - 1);

  task automatic issue(input logic [1:0] c, input logic [7:0] d, input logic a);
    cmd_v <= 1'b1;
    cmd <= c;
    cdata <= d;
    cack <= a;
    issued <= 1'b1;
  endtask

  always_ff @(posedge clk) begin
    cmd_v <= 1'b0;
    if (!rst_n) begin
      q <= Q_NEXT;
      issued <= 1'b0;
      done <= 1'b0;
      fail <= 1'b0;
      lfsr <= 32'h1234_5678 ^ (32'(SEED) * 32'h9E37_79B9);
      it <= 0;
      wa <= 0;
      wl <= 0;
      k <= 0;
      ptr <= 0;
      polls <= 0;
      tpolls <= 0;
      gap <= 0;
      dbyte <= 0;
      polled_ok <= 1'b0;
      cmd <= 0;
      cdata <= 0;
      cack <= 1'b0;
      for (int i = 0; i < MEMSZ; i++) shadow[i] <= 8'hFF;
    end else begin
      case (q)
        Q_NEXT: begin
          if (it == N) q <= Q_DONE;
          else begin
            lfsr <= step(step(lfsr));
            wa <= step(lfsr) % MEMSZ;
            wl <= 1 + (step(step(lfsr)) % (PAGE + 2));
            k <= 0;
            q <= Q_W_START;
          end
        end
        // ---- page write
        Q_W_START: if (!issued) begin
          ptr <= wa;
          issue(C_START, 0, 0);
        end else if (rsp_v) begin issued <= 1'b0; q <= Q_W_DEV; end
        Q_W_DEV: if (!issued) issue(C_WR, dev_w, 0);
          else if (rsp_v) begin
            issued <= 1'b0;
            if (rsp_nack) begin fail <= 1'b1; $display("I2C CTRL: write address NACKed (it=%0d)", it); q <= Q_ERR_STOP; end
            else q <= (ADDR_BYTES == 2) ? Q_W_AH : Q_W_AL;
          end
        Q_W_AH: if (!issued) issue(C_WR, wa[15:8], 0);
          else if (rsp_v) begin
            issued <= 1'b0;
            if (rsp_nack) begin fail <= 1'b1; q <= Q_ERR_STOP; end else q <= Q_W_AL;
          end
        Q_W_AL: if (!issued) issue(C_WR, wa[7:0], 0);
          else if (rsp_v) begin
            issued <= 1'b0;
            if (rsp_nack) begin fail <= 1'b1; q <= Q_ERR_STOP; end else q <= Q_W_DATA;
          end
        Q_W_DATA: if (!issued) begin
          lfsr <= step(lfsr);
          dbyte <= step(lfsr) >> 16;
          issue(C_WR, ((fault == 4'd2 && k == 2) ? ((step(lfsr) >> 16) ^ 8'h01) : (step(lfsr) >> 16)), 0);
        end else if (rsp_v) begin
          issued <= 1'b0;
          if (rsp_nack) begin fail <= 1'b1; $display("I2C CTRL: data byte NACKed (it=%0d k=%0d)", it, k); q <= Q_ERR_STOP; end
          else begin
            shadow[ptr] <= dbyte;
            ptr <= (ptr & ~(PAGE - 1)) | ((ptr + 1) & (PAGE - 1));
            k <= k + 1;
            if (k + 1 == wl) q <= Q_W_STOP;
          end
        end
        Q_W_STOP: if (!issued) issue(C_STOP, 0, 0);
          else if (rsp_v) begin
            issued <= 1'b0;
            polls <= 0;
            q <= (fault == 4'd1) ? Q_R_START : Q_P_START;
          end
        // ---- acknowledge polling
        Q_P_START: if (!issued) issue(C_START, 0, 0);
          else if (rsp_v) begin issued <= 1'b0; q <= Q_P_DEV; end
        Q_P_DEV: if (!issued) issue(C_WR, dev_w, 0);
          else if (rsp_v) begin
            issued <= 1'b0;
            polled_ok <= !rsp_nack;
            polls <= polls + 1;
            q <= Q_P_STOP;
          end
        Q_P_STOP: if (!issued) issue(C_STOP, 0, 0);
          else if (rsp_v) begin
            issued <= 1'b0;
            if (polled_ok) begin
              // the write cycle (the model EEPROM's tWC) must have been seen: at least one NACKed poll before the ACK
              if (polls < 2) begin fail <= 1'b1; $display("I2C CTRL: the first address poll was acknowledged: no write cycle was seen (it=%0d)", it); end
              tpolls <= tpolls + polls;
              q <= Q_R_START;
            end
            else if (polls >= POLL_MAX) begin fail <= 1'b1; $display("I2C CTRL: the write cycle never ended"); q <= Q_DONE; end
            else begin gap <= 0; q <= Q_P_GAP; end
          end
        Q_P_GAP: begin
          gap <= gap + 1;
          if (gap >= POLL_GAP) q <= Q_P_START;
        end
        // ---- read the whole page back
        Q_R_START: if (!issued) issue(C_START, 0, 0);
          else if (rsp_v) begin issued <= 1'b0; q <= Q_R_DEV; end
        Q_R_DEV: if (!issued) issue(C_WR, dev_w, 0);
          else if (rsp_v) begin
            issued <= 1'b0;
            if (rsp_nack) begin fail <= 1'b1; $display("I2C CTRL: read address NACKed (it=%0d): the write cycle is still running", it); q <= Q_ERR_STOP; end
            else q <= (ADDR_BYTES == 2) ? Q_R_AH : Q_R_AL;
          end
        Q_R_AH: if (!issued) issue(C_WR, base[15:8], 0);
          else if (rsp_v) begin
            issued <= 1'b0;
            if (rsp_nack) begin fail <= 1'b1; q <= Q_ERR_STOP; end else q <= Q_R_AL;
          end
        Q_R_AL: if (!issued) issue(C_WR, base[7:0], 0);
          else if (rsp_v) begin
            issued <= 1'b0;
            if (rsp_nack) begin fail <= 1'b1; q <= Q_ERR_STOP; end else q <= Q_R_RS;
          end
        Q_R_RS: if (!issued) issue(C_START, 0, 0);
          else if (rsp_v) begin issued <= 1'b0; q <= Q_R_DEVR; end
        Q_R_DEVR: if (!issued) issue(C_WR, dev_r, 0);
          else if (rsp_v) begin
            issued <= 1'b0;
            k <= 0;
            if (rsp_nack) begin fail <= 1'b1; q <= Q_ERR_STOP; end else q <= Q_R_DATA;
          end
        Q_R_DATA: if (!issued) issue(C_RD, 0, (k + 1 != PAGE));
          else if (rsp_v) begin
            issued <= 1'b0;
            if (rsp_data != shadow[base + k]) begin
              fail <= 1'b1;
              $display("I2C CTRL: read mismatch at %0d: got %02x expected %02x (it=%0d)", base + k, rsp_data, shadow[base + k], it);
            end
            k <= k + 1;
            if (k + 1 == PAGE) q <= Q_R_STOP;
          end
        Q_R_STOP: if (!issued) issue(C_STOP, 0, 0);
          else if (rsp_v) begin
            issued <= 1'b0;
            it <= it + 1;
            q <= Q_NEXT;
          end
        Q_ERR_STOP: if (!issued) issue(C_STOP, 0, 0);
          else if (rsp_v) begin issued <= 1'b0; q <= Q_DONE; end
        Q_DONE: begin
          if (!done) $display("I2C CTRL: %0d rounds, %0d address polls, fail=%b", it, tpolls, fail);
          done <= 1'b1;
        end
        default: q <= Q_NEXT;
      endcase
    end
  end
endmodule
