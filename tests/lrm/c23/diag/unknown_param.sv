module m #(parameter P=1) (); endmodule
module t; m #(.Q(2)) u(); endmodule
