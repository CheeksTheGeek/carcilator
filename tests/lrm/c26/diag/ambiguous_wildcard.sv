package pa; int v = 1; endpackage
package pb; int v = 2; endpackage
module t; import pa::*; import pb::*; initial $display("%0d", v); endmodule
