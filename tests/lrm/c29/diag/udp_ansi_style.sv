primitive p (output o, input i); table 0 : 1; 1 : 0; endtable endprimitive
module t; reg i = 0; wire o; p u (o, i); initial begin #1 $display("o=%b", o); $finish; end endmodule
