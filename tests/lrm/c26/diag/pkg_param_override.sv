package a; parameter int P = 4; endpackage
module m #(parameter int Q = a::P) (); initial $display("Q=%0d", Q); endmodule
module t; m #(.Q(6)) u(); initial #1 $finish; endmodule
