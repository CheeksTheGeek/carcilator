// A `let` declaration is expanded by slang at each use; the module item itself has no state.
module t;
  let inc(x, y = 1) = x + y;
  int a = 4;
  initial begin
    $display("%0d %0d", inc(a), inc(a, 10));
  end
endmodule
