module top;
  int q[$] = '{1, 2};
  initial begin
    $display("%0d", int'({<<{q}}));
  end
endmodule
