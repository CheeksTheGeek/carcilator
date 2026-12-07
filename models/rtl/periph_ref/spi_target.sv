// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// spi_target: a SPI memory target, clocked directly by SCLK (the way a flash is), any of the four clock modes, MSB first.
// 256 bytes of memory, 8-bit addresses with auto-increment (wrapping at 256):
//   9Fh               read ID: A5h 5Ah 01h repeating (single lane, on IO1)
//   03h A             read data, single lane (IO1)
//   3Bh A dummy(8)    read data, dual output (IO1:IO0)
//   6Bh A dummy(8)    read data, quad output (IO3:IO0)
//   02h A data...     write data, single lane (IO0)
// The sample edge is the SCLK edge of the clock mode (rising for modes 0 and 3, falling for 1 and 2; periph::spi::Mode), the
// shift edge the other one: outputs change on the shift edge, so they are valid long before tCLQV (W25Q128JV 9.6).
//
// fault (simulation only, selected by the testbench with +FAULT=n):
//   1  a read returns bit 0 inverted for addresses whose low nibble is 5 (a data error)
//   2  outputs change on the sample edge instead of the shift edge (checker SPI-T7 and a data error)
//   3  the output enables are not released when chip select rises (checker SPI-T8)

module spi_target #(
  parameter int CPOL = 0,
  parameter int CPHA = 0
) (
  input  logic       sclk,
  input  logic       cs_n,
  input  logic [3:0] io_i,
  output logic [3:0] io_o,
  output logic [3:0] io_oe,
  input  logic [3:0] fault
);
  localparam bit SAMPLE_RISING = (CPOL == CPHA);
  typedef enum logic [2:0] {P_CMD, P_ADDR, P_DUM, P_WIN, P_OUT, P_ID, P_IGN} ph_t;

  wire sck_s = SAMPLE_RISING ? sclk : ~sclk;       // posedge = sample edge
  wire sck_o = (fault == 4'd2) ? sck_s : ~sck_s;   // posedge = output (shift) edge

  logic [7:0] mem [256];
  initial for (int i = 0; i < 256; i++) mem[i] = 8'h00;

  // sample domain
  ph_t ph;
  logic [7:0] sh, cmd, addr;
  logic [3:0] cnt;
  logic [2:0] w;          // output lanes: 1, 2 or 4
  logic [3:0] ocnt_s;     // sample edges since the byte being output was loaded
  logic [1:0] idx_s;
  logic [3:0] nclk;       // clocks of the current output byte consumed

  always_ff @(posedge sck_s or posedge cs_n) begin
    if (cs_n) begin
      ph <= P_CMD;
      cnt <= 4'd0;
      sh <= 8'd0;
      cmd <= 8'd0;
      addr <= 8'd0;
      w <= 3'd1;
      nclk <= 4'd0;
      idx_s <= 2'd0;
    end else begin
      case (ph)
        P_CMD: begin
          sh <= {sh[6:0], io_i[0]};
          cnt <= cnt + 4'd1;
          if (cnt == 4'd7) begin
            cmd <= {sh[6:0], io_i[0]};
            cnt <= 4'd0;
            case ({sh[6:0], io_i[0]})
              8'h9F: begin ph <= P_ID; w <= 3'd1; nclk <= 4'd0; idx_s <= 2'd0; end
              8'h03, 8'h3B, 8'h6B, 8'h02: ph <= P_ADDR;
              default: ph <= P_IGN;
            endcase
          end
        end
        P_ADDR: begin
          sh <= {sh[6:0], io_i[0]};
          cnt <= cnt + 4'd1;
          if (cnt == 4'd7) begin
            addr <= {sh[6:0], io_i[0]};
            cnt <= 4'd0;
            case (cmd)
              8'h03: begin ph <= P_OUT; w <= 3'd1; nclk <= 4'd0; end
              8'h3B: ph <= P_DUM;
              8'h6B: ph <= P_DUM;
              default: ph <= P_WIN;
            endcase
          end
        end
        P_DUM: begin
          cnt <= cnt + 4'd1;
          if (cnt == 4'd7) begin
            cnt <= 4'd0;
            ph <= P_OUT;
            w <= (cmd == 8'h3B) ? 3'd2 : 3'd4;
            nclk <= 4'd0;
          end
        end
        P_WIN: begin
          sh <= {sh[6:0], io_i[0]};
          cnt <= cnt + 4'd1;
          if (cnt == 4'd7) begin
            mem[addr] <= {sh[6:0], io_i[0]};
            addr <= addr + 8'd1;
            cnt <= 4'd0;
          end
        end
        P_OUT: begin
          // the byte being shifted out is consumed after 8/w sample edges
          if (nclk + 4'd1 == (4'd8 / {1'b0, w})) begin
            nclk <= 4'd0;
            addr <= addr + 8'd1;
          end else nclk <= nclk + 4'd1;
        end
        P_ID: begin
          if (nclk == 4'd7) begin
            nclk <= 4'd0;
            idx_s <= (idx_s == 2'd2) ? 2'd0 : idx_s + 2'd1;
          end else nclk <= nclk + 4'd1;
        end
        default: ;
      endcase
    end
  end

  // shift domain: outputs
  logic [7:0] obyte;
  logic [3:0] oc;         // output clocks presented of the current byte
  logic [7:0] rd;

  function automatic [7:0] idbyte(input [1:0] i);
    case (i)
      2'd0: idbyte = 8'hA5;
      2'd1: idbyte = 8'h5A;
      default: idbyte = 8'h01;
    endcase
  endfunction

  always_ff @(posedge sck_o or posedge cs_n) begin
    if (cs_n) begin
      if (fault != 4'd3) io_oe <= 4'b0000;
      io_o <= 4'b0000;
      oc <= 4'd0;
      obyte <= 8'd0;
    end else begin
      if (ph == P_OUT || ph == P_ID) begin
        if (oc == 4'd0) begin
          if (ph == P_ID) rd = idbyte(idx_s);
          else begin
            rd = mem[addr];
            if (fault == 4'd1 && addr[3:0] == 4'd5) rd = rd ^ 8'h01;
          end
          obyte <= rd;
        end else rd = obyte;
        case (w)
          3'd1: begin io_o <= {2'b00, rd[7 - oc], 1'b0}; io_oe <= 4'b0010; end
          3'd2: begin io_o <= {2'b00, rd[7 - 2 * oc], rd[6 - 2 * oc]}; io_oe <= 4'b0011; end
          default: begin io_o <= {rd[7 - 4 * oc], rd[6 - 4 * oc], rd[5 - 4 * oc], rd[4 - 4 * oc]}; io_oe <= 4'b1111; end
        endcase
        oc <= (oc + 4'd1 == (4'd8 / {1'b0, w})) ? 4'd0 : oc + 4'd1;
      end else begin
        io_oe <= 4'b0000;
      end
    end
  end
endmodule
