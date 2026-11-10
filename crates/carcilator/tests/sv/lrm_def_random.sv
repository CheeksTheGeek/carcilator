module t;
  initial begin #1 $display("a %0d", $urandom); end
  initial begin #2 $display("b %0d", $urandom); end
endmodule
