interface i; modport m(export task t()); endinterface
module c(i.m x); task x.t(); $display("exported"); endtask endmodule
module t; i ii(); c u(ii); initial begin #1 ii.t(); #1 $finish; end endmodule
