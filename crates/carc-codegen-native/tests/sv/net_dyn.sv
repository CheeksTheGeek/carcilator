// As net_stim.sv, but a second, event-driven procedural writer (a delayed `always`) also drives `rdy`:
// the net is no longer written by the clocked body and a start-up block alone, so it keeps the kernel's
// access and its static users run event-driven. Native equals the interpreter either way.
module slave (input logic clk, input logic req, output reg rdy);
  initial rdy = 1;
  always @(posedge clk) rdy <= ~req;
  always #7 if (req) rdy = 0;
endmodule
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  logic req = 0;
  wire rdy;
  int cyc = 0;
  slave s (.clk(clk), .req(req), .rdy(rdy));
  always @(posedge clk) begin
    cyc <= cyc + 1;
    req <= (cyc % 3) == 1;
  end
  always @(negedge clk) begin
    $display("%0t: cyc=%0d req=%b rdy=%b", $time, cyc, req, rdy);
    if (cyc == 10) $finish;
  end
endmodule
