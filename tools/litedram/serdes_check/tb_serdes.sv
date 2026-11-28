// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// OSERDESE3 / ISERDESE3 behavioural probe, run unchanged against (a) the vendor models under xsim (oracle) and
// (b) our SIP stand-ins (tools/litedram/models/sip_serdes.v) under iverilog; serdes_cmp.py compares the traces.
// Wire protocol: CK = 800 MHz (1250 ps), CLKDIV = CK/4 = 200 MHz with its rising edge coincident with a CK rising edge
// (what the generated core's BUFGCE_DIV produces). All UG571 references are to UG571 v1.9, Chapter 2.
//   `DW` = DATA_WIDTH (8 or 4). Trace lines:
//     OD <ps> <hex>     OSERDES D word, value present at the CLKDIV rising edge at <ps>
//     OS <ps> <bit>     OQ sampled 400 ps after every CLK edge (<ps> = the edge time)
//     IB <ps> <bit>     serial bit driven into ISERDES from <ps>+100 until the next CLK edge+100
//     IQ <ps> <hex>     ISERDES Q seen 2 ns after the CLKDIV rising edge at <ps>
//     TD/TC <ps> <v>    T input change / T_OUT change
//     RS <ps> <oq> <q>  RST phase: OQ / Q at the CLKDIV edge while RST is high; RST+/RST- mark assertion/release
`timescale 1ps / 1ps
`ifndef DW
 `define DW 8
`endif
`ifndef SKEW
 `define SKEW 0              // CLKDIV edge offset vs CLK in ps (+: CLKDIV later)
`endif
`ifndef SIMDEV
 `define SIMDEV "ULTRASCALE_PLUS"
`endif
module tb;
  reg clk = 0, clkdiv = 0, rst = 1;
  reg [7:0] d = 0; reg sd = 0; reg tin = 0;
  wire oq, tq; wire [7:0] q;
  initial begin #625 forever begin clk = 1; #625 clk = 0; #625; end end                 // posedge at 625 + 1250 n
  initial begin #(625 + `SKEW) forever begin clkdiv = 1; #2500 clkdiv = 0; #2500; end end        // posedge at 625 + 5000 n

  OSERDESE3 #(.DATA_WIDTH(`DW), .INIT(1'b0), .IS_CLKDIV_INVERTED(1'b0), .IS_CLK_INVERTED(1'b0), .IS_RST_INVERTED(1'b0),
              .SIM_DEVICE(`SIMDEV)) o (.CLK(clk), .CLKDIV(clkdiv), .D(d), .RST(rst), .OQ(oq), .T(tin), .T_OUT(tq));
  ISERDESE3 #(.DATA_WIDTH(`DW), .IS_CLK_B_INVERTED(1'b1), .IS_CLK_INVERTED(1'b0), .SIM_DEVICE(`SIMDEV))
    i (.CLK(clk), .CLK_B(clk), .CLKDIV(clkdiv), .D(sd), .RST(rst), .FIFO_RD_EN(1'b0), .Q(q));

  integer seed = 12345, seed2 = 777, cyc = 0;
  reg [7:0] nxt;
  always @(posedge clkdiv) begin
    $display("OD %0d %h", $time, d);
    if (rst) $display("RS %0d %b %h", $time, oq, q);
    nxt = (`DW == 8) ? ($random(seed) & 8'hff) | 8'h01 : ($random(seed) & 8'h0f) | 8'h01;
    #1 d = nxt; tin = nxt[1] ^ nxt[2];
    cyc = cyc + 1;
  end
  always @(clk) begin
    if (!rst) begin #400 $display("OS %0d %b", $time - 400, oq); end
  end
  always @(tin) $display("TD %0d %b", $time, tin);
  always @(tq) $display("TC %0d %b", $time, tq);
  always @(clk) begin #100 sd = $random(seed2); $display("IB %0d %b", $time - 100, sd); end
  always @(posedge clkdiv) begin #2000 $display("IQ %0d %h", $time - 2000, q); end

  always @(q) $display("QC %0d %h", $time, q);
  always @(oq) $display("OC %0d %b", $time, oq);
  initial begin
    #300000;                               // past glbl GSR (100 ns)
    @(posedge clkdiv); #1 rst = 0; $display("RST- %0d", $time);
    repeat (24) @(posedge clkdiv);
    #1 rst = 1; $display("RST+ %0d", $time);       // 3 CLKDIV cycles of reset with data still flowing
    repeat (3) @(posedge clkdiv);
    #1 rst = 0; $display("RST- %0d", $time);
    repeat (14) @(posedge clkdiv);
    #10000 $display("END");
    $finish;
  end
endmodule
