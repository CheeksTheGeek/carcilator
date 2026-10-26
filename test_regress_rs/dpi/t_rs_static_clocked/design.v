// An export writes a variable that another clocked process samples.
module t;
  reg clk = 0;
  always #5 clk = ~clk;
  import "DPI-C" context function int poke(input int x);
  export "DPI-C" function set_v;
  int v = 0;
  int cnt = 0;
  int seen = 0;
  int sum = 0;
  function int set_v(input int a);
    v = a;
    return a;
  endfunction
  always @(negedge clk) begin
    cnt <= cnt + 1;
    void'(poke(cnt));
  end
  always @(posedge clk) begin
    seen <= v;
    sum <= sum + v;
    $display("cnt=%0d v=%0d seen=%0d sum=%0d", cnt, v, seen, sum);
    if (cnt == 15) $finish;
  end
endmodule
