// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// ddc_edid_reader: the source side of the DDC (HDMI 1.4 section 8.4, E-DDC 1.2): when Hot Plug Detect has been high for HPD_WAIT clocks it reads the E-EDID of the sink over an
// I2C bus (open drain by pull-low outputs, Standard-mode timing at 5 us LOW / 5 us HIGH: UM10204 Table 11: tLOW 4.7, tHIGH 4.0, tHD;STA 4.0, tSU;STA 4.7, tSU;STO 4.0, tBUF 4.7 us),
// block by block, 128 bytes each:
//   block 0, 1 (segment 0):        S A0 W off  Sr A1 R <128 bytes> P            (off = 0 / 128)
//   blocks 2, 3 (segment 1, E-DDC): S 60 W seg  Sr A0 W off  Sr A1 R <128 bytes> P   (the segment pointer, 8.4.2)
// Block 0 byte 126 is the number of extension blocks (at most 3 are read). From the CEA extension (tag 0x02, 8.3.1) it finds the HDMI Vendor-Specific Data Block (tag 3, IEEE
// OUI 0x000C03, 8.3.2): `hdmi` is its presence, `phys` the source physical address A.B.C.D it carries (the CEC address of the sink's input). A NACK of an address or offset byte
// ends the read with `fail`. `done` is a level; `sums_ok` says every block sums to zero modulo 256.
//
// clk is the system clock; the testbench's wake clock of the foreign DDC model is this clock. CYC_PER_US sets the time base (10 at 10 MHz).
`timescale 1ps/1ps

module ddc_edid_reader #(
  parameter int CYC_PER_US = 10,
  parameter int HPD_WAIT_US = 100,
  parameter int HPD_TIMEOUT_US = 20000
) (
  input  logic        clk,
  input  logic        rst_n,
  input  logic        scl_i,
  input  logic        sda_i,
  input  logic        hpd,
  output logic        scl_lo,
  output logic        sda_lo,
  output logic        p5v,
  output logic        done,
  output logic        fail,
  output logic        hdmi,
  output logic        ai,                // Supports_AI of the HDMI VSDB (8.3.2: bit 7 of the first byte after the physical address)
  output logic [15:0] phys,
  output logic [2:0]  nblk,
  output logic        sums_ok,
  output logic [7:0]  reads                // number of complete E-EDID reads: after a Hot Plug Detect low pulse (HDMI 1.4 8.5: the sink signals a changed E-EDID) the source reads it again
);
  localparam int LOW_C = 5 * CYC_PER_US;       // 5.0 us
  localparam int SET_C = 1 * CYC_PER_US;       // data changes 1.0 us after SCL falls (tHD;DAT >= 0, tSU;DAT >= 250 ns)
  localparam int HIGH_C = 5 * CYC_PER_US;

  localparam logic [2:0] C_START = 3'd0, C_RSTART = 3'd1, C_WR = 3'd2, C_RD = 3'd3, C_STOP = 3'd4;
  typedef enum logic [4:0] {
    E_IDLE, E_ST_BUF, E_ST_HD, E_RS_SDA, E_RS_SCL, E_RS_WH, E_RS_SU, E_RS_HD,
    E_BIT_SET, E_BIT_LOW, E_BIT_WH, E_BIT_HIGH, E_SP_SDA, E_SP_LOW, E_SP_WH, E_SP_SU
  } eng_t;
  eng_t ph;
  logic [1:0] scl_s, sda_s;
  logic [2:0] cmd;
  logic cmd_v, cack;
  logic [7:0] cdata;
  logic rsp_v, rsp_nack;
  logic [7:0] rsp_data;
  logic scl_held;
  int unsigned tmr, lowc, bufc;
  logic [3:0] bitn;
  logic [7:0] sh;
  logic rd_mode;

  // the sequencer
  typedef enum logic [3:0] { S_WAIT_HPD, S_STEP, S_WAIT_RSP, S_RDBYTE, S_GAP, S_PARSE, S_DONE } seq_t;
  seq_t st;
  int unsigned hpd_c, gap_c, to_c;
  logic [3:0] sq;
  logic [2:0] blk;
  logic [7:0] rb;
  logic [8:0] raddr;
  logic abort;
  logic hpd_low;                        // HPD went low since the last read finished: the next rising edge starts a new read
  logic [7:0] mem [0:511];
  logic [7:0] ext;

  assign p5v = rst_n;

  always @(posedge clk) begin
    rsp_v <= 1'b0;
    if (!rst_n) begin
      ph <= E_IDLE;
      scl_s <= 2'b11;
      sda_s <= 2'b11;
      scl_lo <= 1'b0;
      sda_lo <= 1'b0;
      scl_held <= 1'b0;
      tmr <= 0;
      lowc <= 0;
      bufc <= 1000000;
      bitn <= 0;
      sh <= 0;
      rd_mode <= 1'b0;
      rsp_nack <= 1'b0;
      rsp_data <= 0;
      cmd_v <= 1'b0;
      st <= S_WAIT_HPD;
      hpd_c <= 0;
      to_c <= 0;
      gap_c <= 0;
      sq <= 0;
      blk <= 0;
      rb <= 0;
      abort <= 1'b0;
      done <= 1'b0;
      fail <= 1'b0;
      hdmi <= 1'b0;
      ai <= 1'b0;
      phys <= 16'h0000;
      nblk <= 3'd1;
      sums_ok <= 1'b0;
      ext <= 8'h00;
      reads <= 8'd0;
      hpd_low <= 1'b0;
    end else begin
      scl_s <= {scl_s[0], scl_i};
      sda_s <= {sda_s[0], sda_i};
      tmr <= tmr + 1;
      if (lowc != 32'hFFFFFFFF) lowc <= lowc + 1;
      if (bufc != 32'hFFFFFFFF) bufc <= bufc + 1;
      // ------------------------------------------------ bit engine
      case (ph)
        E_IDLE: if (cmd_v) begin
          cmd_v <= 1'b0;
          tmr <= 0;
          case (cmd)
            C_START: ph <= E_ST_BUF;
            C_RSTART: ph <= E_RS_SDA;
            C_STOP: ph <= E_SP_SDA;
            default: begin
              rd_mode <= (cmd == C_RD);
              sh <= cdata;
              bitn <= 0;
              ph <= E_BIT_SET;
            end
          endcase
        end
        E_ST_BUF: if (bufc >= LOW_C && scl_s[1] && sda_s[1]) begin     // tBUF >= 4.7 us
          sda_lo <= 1'b1;
          tmr <= 0;
          ph <= E_ST_HD;
        end
        E_ST_HD: if (tmr >= LOW_C) begin                               // tHD;STA >= 4.0 us
          scl_lo <= 1'b1;
          scl_held <= 1'b1;
          lowc <= 0;
          rsp_v <= 1'b1;
          rsp_nack <= 1'b0;
          ph <= E_IDLE;
        end
        E_RS_SDA: if (lowc >= SET_C) begin
          sda_lo <= 1'b0;
          ph <= E_RS_SCL;
        end
        E_RS_SCL: if (lowc >= LOW_C) begin
          scl_lo <= 1'b0;
          ph <= E_RS_WH;
        end
        E_RS_WH: if (scl_s[1]) begin
          tmr <= 0;
          ph <= E_RS_SU;
        end
        E_RS_SU: if (tmr >= LOW_C) begin                               // tSU;STA >= 4.7 us
          sda_lo <= 1'b1;
          tmr <= 0;
          ph <= E_RS_HD;
        end
        E_RS_HD: if (tmr >= LOW_C) begin
          scl_lo <= 1'b1;
          lowc <= 0;
          rsp_v <= 1'b1;
          rsp_nack <= 1'b0;
          ph <= E_IDLE;
        end
        // one clock pulse: bits 0..7 data, bit 8 acknowledge
        E_BIT_SET: if (lowc >= SET_C) begin
          if (!rd_mode) sda_lo <= (bitn < 8) ? !sh[7] : 1'b0;
          else sda_lo <= (bitn < 8) ? 1'b0 : cack;
          ph <= E_BIT_LOW;
        end
        E_BIT_LOW: if (lowc >= LOW_C) begin
          scl_lo <= 1'b0;
          ph <= E_BIT_WH;
        end
        E_BIT_WH: if (scl_s[1]) begin
          tmr <= 0;
          ph <= E_BIT_HIGH;
        end
        E_BIT_HIGH: if (tmr >= HIGH_C) begin
          scl_lo <= 1'b1;
          lowc <= 0;
          bitn <= bitn + 4'd1;
          if (bitn < 8) begin
            if (!rd_mode) sh <= {sh[6:0], 1'b0};
            else sh <= {sh[6:0], sda_s[1]};
            ph <= E_BIT_SET;
          end else begin
            rsp_v <= 1'b1;
            rsp_nack <= rd_mode ? 1'b0 : sda_s[1];
            rsp_data <= sh;
            ph <= E_IDLE;
          end
        end
        // STOP: SCL is low
        E_SP_SDA: if (lowc >= SET_C) begin
          sda_lo <= 1'b1;
          ph <= E_SP_LOW;
        end
        E_SP_LOW: if (lowc >= LOW_C) begin
          scl_lo <= 1'b0;
          ph <= E_SP_WH;
        end
        E_SP_WH: if (scl_s[1]) begin
          tmr <= 0;
          ph <= E_SP_SU;
        end
        E_SP_SU: if (tmr >= LOW_C) begin                               // tSU;STO >= 4.0 us
          sda_lo <= 1'b0;
          scl_held <= 1'b0;
          bufc <= 0;
          rsp_v <= 1'b1;
          rsp_nack <= 1'b0;
          ph <= E_IDLE;
        end
        default: ph <= E_IDLE;
      endcase

      // ------------------------------------------------ sequencer
      case (st)
        S_WAIT_HPD: begin
          to_c <= to_c + 1;
          if (hpd) hpd_c <= hpd_c + 1; else hpd_c <= 0;
          if (hpd_c >= HPD_WAIT_US * CYC_PER_US) begin
            st <= S_STEP;
            sq <= 0;
            blk <= 0;
            abort <= 1'b0;
            fail <= 1'b0;
            hdmi <= 1'b0;
            ai <= 1'b0;
            phys <= 16'h0000;
            sums_ok <= 1'b0;
          end else if (to_c >= HPD_TIMEOUT_US * CYC_PER_US) begin
            fail <= 1'b1;                       // no Hot Plug Detect: the sink is not (yet) there; the source goes on without an EDID
            st <= S_DONE;
          end
        end
        S_STEP: begin
          cmd_v <= 1'b1;
          st <= S_WAIT_RSP;
          case (sq)
            4'd0: cmd <= C_START;
            4'd1: begin cmd <= C_WR; cdata <= 8'h60; end                     // E-DDC segment pointer address 0x30 (write)
            4'd2: begin cmd <= C_WR; cdata <= 8'h01; end                    // segment 1 (blocks 2 and 3)
            4'd3: cmd <= C_RSTART;
            4'd4: begin cmd <= C_WR; cdata <= 8'hA0; end
            4'd5: begin cmd <= C_WR; cdata <= blk[0] ? 8'h80 : 8'h00; end
            4'd6: cmd <= C_RSTART;
            4'd7: begin cmd <= C_WR; cdata <= 8'hA1; end
            4'd8: begin cmd <= C_RD; cack <= (rb != 8'd127); end
            default: cmd <= C_STOP;
          endcase
        end
        S_WAIT_RSP: if (rsp_v) begin
          st <= S_STEP;
          case (sq)
            4'd0: sq <= (blk >= 2) ? 4'd1 : 4'd4;
            4'd1, 4'd2, 4'd4, 4'd5, 4'd7: begin
              if (rsp_nack) begin
                abort <= 1'b1;
                fail <= 1'b1;
                sq <= 4'd9;
              end else sq <= sq + 4'd1;
            end
            4'd8: begin
              mem[{blk[1:0], 7'h00} + {1'b0, rb}] <= rsp_data;
              if (rb == 8'd127) begin
                rb <= 0;
                sq <= 4'd9;
              end else rb <= rb + 8'd1;
            end
            4'd9: begin
              st <= S_GAP;
              gap_c <= 0;
            end
            default: sq <= sq + 4'd1;
          endcase
        end
        S_GAP: begin
          gap_c <= gap_c + 1;
          if (gap_c >= 20 * CYC_PER_US) begin
            if (abort) st <= S_DONE;
            else if (blk == 0) begin
              ext <= mem[126];
              nblk <= (mem[126] > 8'd3) ? 3'd4 : (3'd1 + mem[126][2:0]);
              blk <= 3'd1;
              sq <= 0;
              st <= (mem[126] == 8'd0) ? S_PARSE : S_STEP;
            end else if ({1'b0, blk} + 4'd1 < {1'b0, nblk}) begin
              blk <= blk + 3'd1;
              sq <= 0;
              st <= S_STEP;
            end else st <= S_PARSE;
          end
        end
        S_PARSE: begin
          // checksums, then the CEA extension's data blocks
          begin : parse
            int b, i, j, d;
            logic [7:0] sum;
            logic ok;
            ok = 1'b1;
            for (b = 0; b < 4; b++)
              if (b < nblk) begin
                sum = 8'h00;
                for (j = 0; j < 128; j++) sum = sum + mem[128*b+j];
                if (sum != 8'h00) ok = 1'b0;
              end
            sums_ok <= ok;
            if (nblk > 3'd1 && mem[128] == 8'h02) begin
              d = mem[130];
              i = 4;
              while (i < d && i < 127) begin
                if (mem[128+i][7:5] == 3'd3 && mem[128+i][4:0] >= 5'd5 && mem[128+i+1] == 8'h03 && mem[128+i+2] == 8'h0C && mem[128+i+3] == 8'h00) begin
                  hdmi <= 1'b1;
                  phys <= {mem[128+i+4], mem[128+i+5]};
                  if (mem[128+i][4:0] >= 5'd6) ai <= mem[128+i+6][7];
                end
                i = i + 1 + int'(mem[128+i][4:0]);
              end
            end
          end
          st <= S_DONE;
          reads <= reads + 8'd1;
        end
        S_DONE: begin
          // a Hot Plug Detect low pulse (a changed E-EDID, 8.5; or an unplug): wait for HPD again and read the E-EDID again
          if (!hpd) hpd_low <= 1'b1;
          else if (hpd_low) begin
            hpd_low <= 1'b0;
            st <= S_WAIT_HPD;
            hpd_c <= 0;
            to_c <= 0;
          end
        end
        default: ;
      endcase
      if (st == S_DONE) done <= 1'b1;
    end
  end
endmodule
