module top;
  logic [7:0] a = 8'h12, b;
  initial begin
    b = {<<{a}};
    $display("%h", b);
  end
endmodule
