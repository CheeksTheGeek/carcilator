primitive p (o, i); output o; input i; table 0 : 1; 1 : 0; endtable endprimitive
module t; wire o; reg i = 0; p u (.*); initial #1 $finish; endmodule
