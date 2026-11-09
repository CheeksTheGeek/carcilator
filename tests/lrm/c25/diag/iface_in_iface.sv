interface a; logic x = 1; endinterface
interface b; a ai(); endinterface
module t; b bi(); initial begin #1 $display("x=%b", bi.ai.x); $finish; end endmodule
