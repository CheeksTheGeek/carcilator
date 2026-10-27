module t (input clk);
  integer cyc;
  initial cyc = 1;
  wire a = cyc[0];
  wire b = cyc[0];
  always @(posedge clk) begin
    cyc <= cyc + 1;
    if (a != cyc[0]) begin $display("FAIL a t=%0t cyc=%0d a=%b", $time, cyc, a); end
    if (b != cyc[0]) $display("FAIL b");
    if (cyc == 10) begin $write("*-* All Finished *-*\n"); $finish; end
  end
endmodule
module top; reg clk=0; t t(.clk); initial begin repeat(30) begin #1 clk=~clk; end $finish; end endmodule
