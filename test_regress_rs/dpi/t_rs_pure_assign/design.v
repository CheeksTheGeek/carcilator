// A pure import in a continuous assignment and in an always_comb.
module t;
  reg clk = 0;
  always #5 clk = ~clk;
  import "DPI-C" pure function int padd(input int a, input int b);
  int cnt = 0;
  int y, z;
  assign y = padd(cnt, 7);
  always_comb z = padd(y, cnt);
  always @(posedge clk) begin
    cnt <= cnt + 1;
    $display("cnt=%0d y=%0d z=%0d", cnt, y, z);
    if (cnt == 12) $finish;
  end
endmodule
