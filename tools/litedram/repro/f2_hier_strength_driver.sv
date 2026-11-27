// R2: hierarchical, strength-qualified driver of a tri net in another module (MMCME4_ADV drives glbl.PLL_LOCKG).
module glbl; tri (weak1, strong0) PLL_LOCKG = 1'b1; endmodule
module leaf(input a, output y);
  assign (weak1, strong0) glbl.PLL_LOCKG = a ? 1'b0 : 1'b1;
  assign y = a;
endmodule
module tb;
  glbl glbl();
  reg a = 0; wire y;
  leaf u(.a(a), .y(y));
  initial begin #10 a = 1; #10 $display("y=%b", y); $finish; end
endmodule
