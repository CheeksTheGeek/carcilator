package pa; int v = 1; endpackage
module t; initial $display("%0d", v); import pa::*; int v = 2; endmodule
