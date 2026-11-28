// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// jtag_tap: an IEEE 1149.1 style TAP controller with a 4-bit instruction register and these instructions (the same as
// periph::jtag::tap::TapCfg::reference):
//   0000 EXTEST   boundary register of 8 bits: captures bsr_in, an update drives bsr_out
//   0001 SAMPLE/PRELOAD  the same register (an update drives bsr_out too)
//   0010 IDCODE   the 32-bit device identification register (IDCODE parameter), selected after reset
//   0011 USER     a 32-bit user data register: captures user_q, an update loads it
//   1111 BYPASS   one bit, captures 0; every other code selects BYPASS as well
// The controller follows the TMS / TCK state diagram of the TI primer SSYA002C Figure 3-3; registers capture on the rising TCK edge
// that leaves Capture-DR / Capture-IR, shift on every rising edge in a Shift state, update on the falling edge in an Update state;
// TDO changes on the falling edge and is enabled only in Shift-DR and Shift-IR. TRST_n (active low) resets asynchronously.
//
// fault (simulation only, selected by the testbench with +FAULT=n):
//   1  IDCODE bit 5 is inverted in the capture (a data error)
//   2  TDO changes on the RISING edge (checker JTAG-T6: TDO changes while TCK is HIGH)
//   3  TDO stays enabled in Run-Test/Idle (checker JTAG-S1)
//   4  the bypass register is two bits long (checker JTAG-S3)
//   5  the instruction register captures 0011 instead of 0001 (checker JTAG-S2)

module jtag_tap #(
  parameter logic [31:0] IDCODE = 32'h1CA7C14B
) (
  input  logic        tck,
  input  logic        tms,
  input  logic        tdi,
  input  logic        trst_n,
  output logic        tdo,
  output logic        tdo_oe,
  input  logic [7:0]  bsr_in,
  output logic [7:0]  bsr_out,
  output logic [31:0] user_q,
  input  logic [3:0]  fault
);
  typedef enum logic [3:0] {
    TLR = 4'd0, RTI = 4'd1, SELDR = 4'd2, CAPDR = 4'd3, SHDR = 4'd4, EX1DR = 4'd5, PADR = 4'd6, EX2DR = 4'd7, UPDR = 4'd8,
    SELIR = 4'd9, CAPIR = 4'd10, SHIR = 4'd11, EX1IR = 4'd12, PAIR = 4'd13, EX2IR = 4'd14, UPIR = 4'd15
  } st_t;

  st_t st;
  logic [3:0] ir_sh, ir;
  logic [31:0] dr_sh;
  logic [5:0] dr_len;     // length of the selected register - 1
  wire is_bypass = !(ir == 4'b0000 || ir == 4'b0001 || ir == 4'b0010 || ir == 4'b0011);

  function automatic st_t nxt(input st_t s, input logic t);
    case (s)
      TLR:   nxt = t ? TLR : RTI;
      RTI:   nxt = t ? SELDR : RTI;
      SELDR: nxt = t ? SELIR : CAPDR;
      CAPDR: nxt = t ? EX1DR : SHDR;
      SHDR:  nxt = t ? EX1DR : SHDR;
      EX1DR: nxt = t ? UPDR : PADR;
      PADR:  nxt = t ? EX2DR : PADR;
      EX2DR: nxt = t ? UPDR : SHDR;
      UPDR:  nxt = t ? SELDR : RTI;
      SELIR: nxt = t ? TLR : CAPIR;
      CAPIR: nxt = t ? EX1IR : SHIR;
      SHIR:  nxt = t ? EX1IR : SHIR;
      EX1IR: nxt = t ? UPIR : PAIR;
      PAIR:  nxt = t ? EX2IR : PAIR;
      EX2IR: nxt = t ? UPIR : SHIR;
      default: nxt = t ? SELDR : RTI;
    endcase
  endfunction

  logic [31:0] idc;
  assign idc = (fault == 4'd1) ? (IDCODE ^ 32'h0000_0020) : IDCODE;
  logic byp2;   // the second bypass bit of fault 4

  // rising edge: state, capture, shift
  always_ff @(posedge tck or negedge trst_n) begin
    if (!trst_n) begin
      st <= TLR;
      dr_sh <= 32'd0;
      ir_sh <= 4'd0;
      dr_len <= 6'd0;
      byp2 <= 1'b0;
    end else begin
      st <= nxt(st, tms);
      case (st)
        CAPDR: begin
          if (ir == 4'b0000 || ir == 4'b0001) begin
            dr_sh <= {24'd0, bsr_in};
            dr_len <= 6'd7;
          end else if (ir == 4'b0010) begin
            dr_sh <= idc;
            dr_len <= 6'd31;
          end else if (ir == 4'b0011) begin
            dr_sh <= user_q;
            dr_len <= 6'd31;
          end else begin
            dr_sh <= 32'd0;
            dr_len <= 6'd0;
            byp2 <= 1'b0;
          end
        end
        SHDR: begin
          if (is_bypass) begin
            if (fault == 4'd4) begin
              byp2 <= dr_sh[0];
              dr_sh <= {31'd0, tdi};
            end else dr_sh <= {31'd0, tdi};
          end else begin
            dr_sh <= (dr_sh >> 1) | (32'd0 | (({31'd0, tdi}) << dr_len));
          end
        end
        CAPIR: ir_sh <= (fault == 4'd5) ? 4'b0011 : 4'b0001;
        SHIR: ir_sh <= {tdi, ir_sh[3:1]};
        default: ;
      endcase
      if (nxt(st, tms) == TLR) st <= TLR;
    end
  end

  // falling edge: update, TDO
  always_ff @(negedge tck or negedge trst_n) begin
    if (!trst_n) begin
      ir <= 4'b0010;
      bsr_out <= 8'd0;
      user_q <= 32'd0;
    end else begin
      if (st == UPIR) ir <= ir_sh;
      if (st == UPDR) begin
        if (ir == 4'b0000 || ir == 4'b0001) bsr_out <= dr_sh[7:0];
        else if (ir == 4'b0011) user_q <= dr_sh;
      end
      if (st == TLR) ir <= 4'b0010;
    end
  end

  logic tdo_f, oe_f, tdo_r, oe_r;
  wire shift_st = (st == SHDR) || (st == SHIR);
  wire tdo_data = (st == SHIR) ? ir_sh[0] : ((is_bypass && fault == 4'd4) ? byp2 : dr_sh[0]);
  always_ff @(negedge tck or negedge trst_n) begin
    if (!trst_n) begin
      tdo_f <= 1'b0;
      oe_f <= 1'b0;
    end else begin
      tdo_f <= tdo_data;
      oe_f <= shift_st || (fault == 4'd3 && st == RTI);
    end
  end
  // fault 2: the output registers are clocked by the rising edge instead
  always_ff @(posedge tck or negedge trst_n) begin
    if (!trst_n) begin
      tdo_r <= 1'b0;
      oe_r <= 1'b0;
    end else begin
      tdo_r <= tdo_data;
      oe_r <= shift_st;
    end
  end
  assign tdo = (fault == 4'd2) ? tdo_r : tdo_f;
  assign tdo_oe = (fault == 4'd2) ? oe_r : oe_f;
endmodule
