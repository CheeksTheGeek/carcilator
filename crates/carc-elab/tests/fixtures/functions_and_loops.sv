module top;
  function automatic int fact(input int n);
    int r;
    r = 1;
    for (int i = 2; i <= n; i++) r = r * i;
    return r;
  endfunction
  function int add3(int a, int b, int c);
    return a + b + c;
  endfunction
  task automatic bump(inout int v, input int by);
    v = v + by;
  endtask
  int s;
  integer k;
  initial begin
    s = 0;
    for (k = 0; k < 5; k++) s += k;
    $display("s=%0d fact=%0d add3=%0d", s, fact(5), add3(1, 2, 3));
    k = 0;
    while (k < 3) begin
      k++;
      if (k == 2) continue;
      s += 10;
    end
    do k--; while (k > 0);
    repeat (3) s = s + 1;
    bump(s, 100);
    forever begin
      s++;
      if (s > 130) break;
    end
    $display("k=%0d s=%0d", k, s);
    $finish;
  end
endmodule
