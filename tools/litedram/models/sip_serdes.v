// Behavioural stand-ins for the Xilinx UltraScale(+) OSERDESE3 / ISERDESE3 SecureIP cores.
//
// Why: the Vivado unisim wrappers OSERDESE3.v / ISERDESE3.v are plain Verilog but instantiate the IEEE-1735
// encrypted blocks SIP_OSERDESE3_D1/_K2 and SIP_ISERDESE3(_D1) (data/secureip/*.vp), which no non-licensed
// simulator can read. These modules are written by us from the plaintext port lists and the documented behaviour
// (UG571 chapter 3 "OSERDESE3"/"ISERDESE3"); the encrypted models were NOT decrypted or consulted.
// Same module names and ports, so the real Xilinx wrappers are used unchanged on top.
//
// Modelled (everything LiteDRAM's USDDRPHY/USPDDRPHY uses): DATA_WIDTH 8 and 4, DDR (ODDR_MODE FALSE), D[0] is
// the first bit on the wire, Q[0] is the first bit received, parallel word taken/produced on the rising CLKDIV edge,
// T registered by CLKDIV (OSERDES_T_BYPASS FALSE) or passed straight through (TRUE), async-less sync RST.
// Not modelled: FIFO mode (FIFO_ENABLE TRUE), ODDR_MODE TRUE, IDDR_MODE, TBYTE_CTL, DDR_DIS_DQS, SAME_EDGE variants.
// Latency: OSERDES slot 0 leaves with the CLKDIV edge that sampled D (0 ps); ISERDES publishes the 8 samples taken
// before a CLKDIV edge at that edge. Real silicon has fixed extra latency; LiteDRAM's read_latency constant
// (cl_sys_latency+5) was tuned against it, so `SERDES_RD_EXTRA` (CLKDIV cycles, default 0) exists to re-tune.
`timescale 1ps / 1ps

`ifndef SERDES_RD_EXTRA
 `define SERDES_RD_EXTRA 0
`endif

module litedram_osersim (
  input  [3:0] DATA_WIDTH, input T_BYPASS, input INIT, input CLK, input CLKDIV, input [7:0] D, input RST, input T,
  output reg OQ, output T_OUT
);
  reg [7:0] word;
  reg       t_q;
  integer   k;            // next slot to send; >= width means idle
  realtime  t_div;        // time of the last CLKDIV edge (a coincident CLK edge is not a later slot)
  initial begin OQ = INIT; word = 8'd0; t_q = 1'b0; k = 8; t_div = -1.0; end

  assign T_OUT = T_BYPASS ? T : t_q;

  always @(posedge CLKDIV) begin
    t_div = $realtime;
    if (RST) begin OQ <= INIT; k = 8; t_q <= 1'b0; end
    else begin
      word = D; t_q <= T;
      OQ <= D[0];
      k = 1;
    end
  end
  always @(CLK) begin
    if (!RST && k < DATA_WIDTH && $realtime != t_div) begin
      OQ <= word[k];
      k = k + 1;
    end
  end
endmodule

module litedram_isersim (
  input [3:0] DATA_WIDTH, input CLK, input CLK_B, input CLKDIV, input D, input RST,
  output FIFO_EMPTY, output INTERNAL_DIVCLK, output reg [7:0] Q
);
  reg [7:0] sh, sh_prev;
  realtime  t_s;
  reg [7:0] pipe [0:`SERDES_RD_EXTRA];
  integer   i;
  assign FIFO_EMPTY = 1'b0;
  assign INTERNAL_DIVCLK = CLKDIV;
  initial begin sh = 8'bx; sh_prev = 8'bx; t_s = -1.0; Q = 8'd0; for (i = 0; i <= `SERDES_RD_EXTRA; i = i + 1) pipe[i] = 8'd0; end

  // Slot samples: rising CLK, then rising CLK_B (= falling CLK when CLK_B is the inverted clock).
  always @(posedge CLK or posedge CLK_B) begin
    sh_prev = sh;
    sh = DATA_WIDTH == 4 ? {4'b0, D, sh[3:1]} : {D, sh[7:1]};
    t_s = $realtime;
  end
  always @(posedge CLKDIV) begin : divout
    reg [7:0] src;
    src = (t_s == $realtime) ? sh_prev : sh;     // a sample taken at the same instant belongs to the next word
    if (DATA_WIDTH == 4) src = {4'b0, src[3:0]};
    if (RST) Q <= 8'd0;
    else begin
      pipe[0] <= src;
      for (i = 1; i <= `SERDES_RD_EXTRA; i = i + 1) pipe[i] <= pipe[i-1];
      if (`SERDES_RD_EXTRA == 0) Q <= src; else Q <= pipe[`SERDES_RD_EXTRA - 1];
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
