// Edges on four-state variables (9.4.2 table 9-2): X->1, 0->X and Z->1 are posedges; X->0 and
// 1->X negedges; counted by an event control on the signal that goes through X and Z.
module tb;
  reg s;
  reg [1:0] v;
  integer pos = 0, neg = 0, chg = 0, vpos = 0;
  always @(posedge s) pos = pos + 1;
  always @(negedge s) neg = neg + 1;
  always @(s) chg = chg + 1;
  always @(posedge v[0]) vpos = vpos + 1;
  initial begin
    #1 s = 1'bx;  v = 2'bx0;
    #1 s = 1'b1;  v = 2'b01;
    #1 s = 1'bx;  v = 2'b0z;
    #1 s = 1'b0;  v = 2'b00;
    #1 s = 1'bz;  v = 2'b0x;
    #1 s = 1'b1;  v = 2'b01;
    #1 s = 1'b0;  v = 2'b10;
    #1 s = 1'bx;  v = 2'b11;
    #1 s = 1'b0;  v = 2'b0x;
    #1 $display("pos=%0d neg=%0d chg=%0d vpos=%0d", pos, neg, chg, vpos);
    $finish;
  end
endmodule
