// Output-port declaration initialisers (`output integer o = 5`, `output wire w = 1`) take effect.
module t;
  integer out18; wire out1, out1b, out19;
  Test test(.out1(out1), .out18(out18), .out1b(out1b), .out19(out19));
  initial begin #1 $display("%b %h %b %b", out1, out18, out1b, out19); $finish; end
endmodule
module Test (
    output wire out1 = 1'b1,
    output integer out18 = 32'h18,
    output var out1b = 1'b1,
    output var logic out19 = 1'b1
);
endmodule
