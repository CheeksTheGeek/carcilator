module top;
  reg clk=0;
  supply0 [1:0] low;
  supply1 [1:0] high;
  supply1 h1;
  always @(posedge clk) $display("low=%b high=%b h1=%b", low, high, h1);
  initial begin #1 clk=1; #1 $finish; end
endmodule
