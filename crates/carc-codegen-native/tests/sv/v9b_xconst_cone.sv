// v9-bench trick 4 probe: a cone fed only by constant-X roots (undriven top-level inputs, e.g. E902's JTAG/debug unit: 1 908 variables
// are X for >= 95% of 1.28 M evaluations; C906 7 199; EH2 hiperf 40 320). Every flop of the cone holds X for the whole run, no
// value ever changes, yet each evaluation re-tests the X bits (`xl`) and runs the slow body when a unit of the cone is woken.
// LRM 6.8/6.9: an undriven net is Z, an unwritten variable is X: the values are constant, a compile-time four-state fold is exact.
module dbg(input clk, input [31:0] tdi, input tms, output [31:0] q);
  reg [31:0] sh [0:63];
  reg [5:0] st;
  integer i;
  always @(posedge clk) begin
    st <= tms ? st + 6'd1 : st;           // st is X forever (tms is X, st never reset)
    for (i = 1; i < 64; i = i + 1) sh[i] <= sh[i-1] ^ {tdi[30:0], tms};
    sh[0] <= tdi;
  end
  assign q = sh[63];
endmodule
module tb;
  reg clk = 0;
  always #1 clk = ~clk;
  wire [31:0] tdi;                         // undriven: Z -> X inside the logic
  wire tms;                                // undriven
  wire [31:0] q;
  dbg d (.clk(clk), .tdi(tdi), .tms(tms), .q(q));
  reg [31:0] cnt = 0;                      // the live, X-free part of the design
  always @(posedge clk) cnt <= cnt + (cnt[0] ? 32'd3 : 32'd1);
  initial begin
    #1000000;
    $display("done %0d", cnt);
    $finish;
  end
endmodule
