module t;
  int x = 7;
  initial begin
    $info("info %0d", x);
    $warning("warn %0d", x);
    $error("err %0d", x);
    $display("after-error-continues");
    $info;
    $fatal(1, "fatal %0d", x);
    $display("FAIL 20.10.fatal-terminates");
  end
endmodule
