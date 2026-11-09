module t;
  reg [7:0] a = 0; reg b = 0; real r = 0.0; wire w = b; reg [3:0] x4 = 4'bx;
  sub u(.a(a));
  initial begin
    $dumpfile("lrm_vcd.vcd");
    $dumpvars(0, t);
    #1 a = 8'h5A; b = 1; r = 1.5;
    #1 $dumpoff;
    #1 a = 8'h11;
    #1 $dumpon;
    #1 $dumpall;
    #1 $dumpflush;
    a = 8'h22;
    #1 $dumpvars(1, t.u);
    #1 $finish;
  end
endmodule
module sub(input [7:0] a); reg inner = 0; always @(a) inner = ~inner; endmodule
