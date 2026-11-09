`unconnected_drive pull1
module m(input wire a); initial #1 $display("a=%b", a); endmodule
`nounconnected_drive
module t; m i(); initial #2 $finish; endmodule
