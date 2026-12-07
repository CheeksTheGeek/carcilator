// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// Behavioural stand-ins for the Xilinx UltraScale(+) OSERDESE3 / ISERDESE3 SecureIP cores.
//
// Why: the Vivado unisim wrappers OSERDESE3.v / ISERDESE3.v are plain Verilog but instantiate the IEEE-1735
// encrypted blocks SIP_OSERDESE3_D1/_K2 and SIP_ISERDESE3(_D1) (data/secureip/*.vp), which no non-licensed
// simulator can read. These modules are written by us from the plaintext port lists, UG571 v1.9 (Ch. 2, "ISERDESE3",
// "OSERDESE3", Tables 2-5..2-10) and from black-box timing observations of the vendor models run under xsim with
// tools/litedram/serdes_check (stimulus in, waveforms out; the encrypted models were NOT decrypted or read).
// Same module names and ports, so the real Xilinx wrappers are used unchanged on top.
//
// Validated behaviour (tools/litedram/serdes_check/run_check.sh, DATA_WIDTH 8 and 4, CLKDIV edge aligned to CLK):
//  * bit order (UG571 Table 2-8 / Table 2-5 TIPs): D[0] is the first bit transmitted, Q[0] the first bit received;
//  * OSERDES latency: the word sampled at a CLKDIV rising edge E is on OQ from CLK edge E+6 half-periods (3 CK) on,
//    one DDR slot (half CK) per bit, OQ moves 100 ps after the CLK edge (vendor `out_delay`);
//  * ISERDES: samples on every CLK rising and CLK_B rising edge; the word published at CLKDIV edge E holds the DATA_WIDTH
//    samples taken up to and INCLUDING a sample coincident with E, Q moves 100 ps after E;
//  * T -> T_OUT is combinational (UG571 Table 2-9) whatever OSERDES_T_BYPASS says;
//  * RST is asynchronous here: OQ goes to INIT and Q to 0 immediately; after RST falls the vendor model needs three
//    CLKDIV edges before it serialises / publishes again (words sampled at the first three edges are lost, the fourth
//    is output). UG571 only says "deassert synchronously for best results" (Tables 2-9, 2-6).
// Not modelled: FIFO mode (FIFO_ENABLE TRUE), ODDR_MODE TRUE, IDDR_MODE, TBYTE_CTL, DDR_DIS_DQS, SAME_EDGE variants,
// idle-slot values when DATA_WIDTH 4 runs with a CLKDIV slower than CK/2 (INIT is driven).
`timescale 1ps / 1ps

module litedram_osersim (
  input  [3:0] DATA_WIDTH, input T_BYPASS, input INIT, input CLK, input CLKDIV, input [7:0] D, input RST, input T,
  output reg OQ, output T_OUT
);
  localparam LAT = 6;                    // CLK half-periods from the sampling CLKDIV edge to slot 0 on OQ
  reg      slot [0:31];                  // bits scheduled per CLK-edge index (circular)
  integer  tc;                           // number of CLK edges seen
  realtime t_clk;                        // time of the last CLK edge (a coincident CLKDIV edge belongs to that edge)
  integer  hold, e, j;
  reg      v;
  assign T_OUT = T;
  initial begin OQ = INIT; tc = 0; t_clk = -1.0; hold = 0; for (j = 0; j < 32; j = j + 1) slot[j] = INIT; end

  task clear_all; begin for (j = 0; j < 32; j = j + 1) slot[j] = INIT; OQ <= #100 INIT; end endtask

  always @(CLK) begin                    // every CLK edge is one DDR slot
    t_clk = $realtime;
    v = slot[tc & 31];
    slot[tc & 31] = INIT;
    tc = tc + 1;
    #100;                                           // vendor out_delay; a reset in the meantime wins
    if (!RST) OQ <= v;
  end
  always @(posedge RST) begin hold = 3; clear_all; end
  always @(posedge CLKDIV) begin
    if (RST) begin hold = 3; clear_all; end
    else if (hold > 0) hold = hold - 1;
    else begin
      e = (t_clk == $realtime) ? tc - 1 : tc;       // index of the CLK edge coincident with this CLKDIV edge
      for (j = 0; j < DATA_WIDTH; j = j + 1) slot[(e + LAT + j) & 31] = D[j];
    end
  end
endmodule

module litedram_isersim (
  input [3:0] DATA_WIDTH, input CLK, input CLK_B, input CLKDIV, input D, input RST,
  output FIFO_EMPTY, output INTERNAL_DIVCLK, output reg [7:0] Q
);
  reg [7:0] sh;
  integer   hold;
  assign FIFO_EMPTY = 1'b0;
  assign INTERNAL_DIVCLK = CLKDIV;
  initial begin sh = 8'bx; Q = 8'd0; hold = 0; end

  // Slot samples: rising CLK, then rising CLK_B (= falling CLK when CLK_B is the inverted clock).
  always @(posedge CLK or posedge CLK_B) sh = DATA_WIDTH == 4 ? {4'b0, D, sh[3:1]} : {D, sh[7:1]};
  always @(posedge RST) begin hold = 3; Q <= #100 8'd0; end
  always @(posedge CLKDIV) begin
    if (RST) begin hold = 3; Q <= #100 8'd0; end
    else begin
      #100;                                       // vendor clock-to-Q; samples coincident with the edge are in by now
      if (hold > 0) begin hold = hold - 1; Q <= 8'd0; end
      else Q <= (DATA_WIDTH == 4) ? {4'b0, sh[3:0]} : sh;
    end
  end
endmodule

// ---- SIP-level wrappers with the exact port lists of the encrypted cores ----
module SIP_OSERDESE3_D1 (
   input [3:0] DATA_WIDTH, input [0:0] INIT, input [8*5:1] ODDR_MODE, input [8*5:1] OSERDES_D_BYPASS,
   input [8*5:1] OSERDES_ENABLE, input [8*5:1] OSERDES_T_BYPASS, input [1:0] SPARE, input [8*8:1] TBYTE_CTL,
   input CLK, input CLKDIV, input [7:0] D, input OFD_CE, input RST, input T, output OQ, output T_OUT, input GSR);
  litedram_osersim core (.DATA_WIDTH(DATA_WIDTH), .T_BYPASS(OSERDES_T_BYPASS == "TRUE"), .INIT(INIT), .CLK(CLK),
                         .CLKDIV(CLKDIV), .D(D), .RST(RST), .T(T), .OQ(OQ), .T_OUT(T_OUT));
endmodule

module SIP_OSERDESE3_K2 (
   input [3:0] DATA_WIDTH, input [0:0] INIT, input [8*5:1] ODDR_MODE, input [8*5:1] OSERDES_D_BYPASS,
   input [8*5:1] OSERDES_T_BYPASS, input [8*8:1] SIM_VERSION, input [8*8:1] TBYTE_CTL,
   input CLK, input CLKDIV, input [7:0] D, input OFD_CE, input RST, input T, output OQ, output T_OUT, input GSR);
  SIP_OSERDESE3_D1 u (.DATA_WIDTH(DATA_WIDTH), .INIT(INIT), .ODDR_MODE(ODDR_MODE), .OSERDES_D_BYPASS(OSERDES_D_BYPASS),
    .OSERDES_ENABLE("TRUE"), .OSERDES_T_BYPASS(OSERDES_T_BYPASS), .SPARE(2'b00), .TBYTE_CTL(TBYTE_CTL),
    .CLK(CLK), .CLKDIV(CLKDIV), .D(D), .OFD_CE(OFD_CE), .RST(RST), .T(T), .OQ(OQ), .T_OUT(T_OUT), .GSR(GSR));
endmodule

module SIP_ISERDESE3_D1 (
   input [3:0] DATA_WIDTH, input [8*19:1] DDR_CLK_EDGE, input [8*5:1] DDR_DIS_DQS, input [8*5:1] FIFO_ENABLE,
   input [8*5:1] FIFO_SYNC_MODE, input [8*5:1] IDDR_MODE, input [1:0] SPARE,
   input CLK, input CLK_B, input CLKDIV, input D, input FIFO_RD_CLK, input FIFO_RD_EN, input IFD_CE, input RST,
   output FIFO_EMPTY, output INTERNAL_DIVCLK, output [7:0] Q, input GSR);
  litedram_isersim core (.DATA_WIDTH(DATA_WIDTH), .CLK(CLK), .CLK_B(CLK_B), .CLKDIV(CLKDIV), .D(D), .RST(RST),
                         .FIFO_EMPTY(FIFO_EMPTY), .INTERNAL_DIVCLK(INTERNAL_DIVCLK), .Q(Q));
endmodule

module SIP_ISERDESE3 (
   input [3:0] DATA_WIDTH, input [8*19:1] DDR_CLK_EDGE, input [8*5:1] DDR_DIS_DQS, input [8*5:1] FIFO_ENABLE,
   input [8*5:1] FIFO_SYNC_MODE, input [8*5:1] IDDR_MODE, input [8*8:1] SIM_VERSION,
   input CLK, input CLK_B, input CLKDIV, input D, input FIFO_RD_CLK, input FIFO_RD_EN, input IFD_CE, input RST,
   output FIFO_EMPTY, output INTERNAL_DIVCLK, output [7:0] Q, input GSR);
  litedram_isersim core (.DATA_WIDTH(DATA_WIDTH), .CLK(CLK), .CLK_B(CLK_B), .CLKDIV(CLKDIV), .D(D), .RST(RST),
                         .FIFO_EMPTY(FIFO_EMPTY), .INTERNAL_DIVCLK(INTERNAL_DIVCLK), .Q(Q));
endmodule
