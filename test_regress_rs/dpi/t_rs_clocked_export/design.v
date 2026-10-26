module t;
  reg clk = 0;
  always #5 clk = ~clk;
  import "DPI-C" context function int bump(input int x);
  export "DPI-C" function set_v;
  int v = 0;
  int acc = 0;
  int w;
  function int set_v(input int a);
    v = a;
    return v + 1;
  endfunction
  assign w = v * 2;
  always @(posedge clk) begin
    acc <= acc + w + 1;
    if (acc > 100) $finish;
    void'(bump(acc));
  end
  always @(posedge clk) $display("acc=%0d v=%0d w=%0d", acc, v, w);
endmodule
