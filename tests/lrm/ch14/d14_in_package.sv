// EXPECT-ERROR: 14.7: clocking block in a package
package p; bit clk; clocking cb @(posedge clk); endclocking endpackage
 module t; endmodule
