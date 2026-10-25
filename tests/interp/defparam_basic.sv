// defparam overrides, including one through a generate scope and one from an expression.
module sub #(parameter A = 1, parameter B = 2) (output [7:0] o);
  assign o = A * 16 + B;
endmodule
module defparam_basic;
  localparam K = 5;
  wire [7:0] o1, o2, o3, o4;
  sub s1 (o1);
  sub s2 (o2);
  sub s3 (o3);
  defparam s1.A = 3;
  defparam s2.B = K + 1, s2.A = 2;
  generate if (1) begin : g
    sub s4 (o4);
  end endgenerate
  defparam g.s4.A = 7;
  initial begin
    #1 $display("%h %h %h %h", o1, o2, o3, o4);
    $finish;
  end
endmodule
