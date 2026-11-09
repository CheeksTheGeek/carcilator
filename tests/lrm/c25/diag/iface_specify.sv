interface i(input a); logic b; specify (a => b) = 1; endspecify endinterface
module t; i ii(1); initial #1 $finish; endmodule
