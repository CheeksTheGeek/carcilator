module leaf; initial $display("inst"); endmodule
module t; if (1) begin : g leaf u(); end initial #1 $finish; endmodule
