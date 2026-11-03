// Copy forwarding where the order of events matters: two clock domains edging together, a
// non-blocking source read through a copy by the other domain, an ICG (latch + AND) whose enable
// is copied, and a copy of a testbench-driven input.
module fwd_order;
  logic clka = 0, clkb = 0;
  logic [7:0] a = 0, qb = 0, qc = 0, d = 0, inp = 0;
  wire [7:0] b, b2, ic, ic2;
  logic en = 1, en_l;
  wire en_c, gclk, gclk2;
  logic [7:0] g = 0;
  assign b = a;               // `a` is written by the clka domain, read through b by the clkb domain
  assign b2 = b;
  assign en_c = en_l;
  assign ic = inp;
  assign ic2 = ic;
  always_latch if (!clka) en_l = en;
  assign gclk = clka & en_c;
  assign gclk2 = gclk;
  always #5 clka = ~clka;
  always #5 clkb = ~clkb;
  always @(posedge clka) a <= a + 8'd3;
  always @(posedge clkb) begin
    qb <= b2;
    qc <= ic2 + b;
  end
  always @(posedge gclk2) g <= g + 8'd1;
  always @(posedge clkb) d <= d ^ a;
  initial begin
    #12 inp = 8'd7;
    #1 inp = 8'd9;      // changes between edges
    #20 en = 0;
    #40 en = 1;
    #3 inp = 8'd1;
  end
  always @(posedge clka) begin
    $display("t=%0t a=%0d b2=%0d qb=%0d qc=%0d g=%0d d=%0d inp=%0d", $time, a, b2, qb, qc, g, d, ic2);
    if ($time > 200) $finish;
  end
endmodule
