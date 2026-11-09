module t;
  int r;
  initial begin
    r = $pli_add(40, 2);
    if (r == 42) $display("PASS 36.5.user-sysfunc-return"); else $display("FAIL 36.5.user-sysfunc-return");
    $pli_hello;
    $finish;
  end
endmodule
