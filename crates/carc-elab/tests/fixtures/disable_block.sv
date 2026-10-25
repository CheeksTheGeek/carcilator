module t;
  task automatic tk(input int n);
    if (n > 1) disable tk;
    $display("tk reached %0d", n);
  endtask
  initial begin
    begin : outer
      for (int i = 0; i < 5; i++) begin : inner
        if (i == 2) disable outer;
        $display("i=%0d", i);
      end
      $display("not reached");
    end
    tk(1); tk(2);
    $display("after");
    $finish;
  end
endmodule
