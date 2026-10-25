module child(inout wire [3:0] io, ref logic [3:0] r);
  initial begin
    #1 r = 4'h9;
    #1 $display("child r=%h io=%h", r, io);
  end
endmodule
module t;
  logic [3:0] a = 4'h3;
  wire [3:0] n = 4'h5;
  child c(.io(n), .r(a));
  initial begin
    $display("a=%h", a);
    #3 $display("a=%h n=%h", a, n);
    $finish;
  end
endmodule
