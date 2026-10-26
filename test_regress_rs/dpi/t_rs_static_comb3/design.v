// A context import called from an always_comb whose export writes a variable that a continuous
// assignment and a clocked process read.
module t;
  reg clk = 0;
  always #5 clk = ~clk;
  import "DPI-C" context function int poke(input int x);
  export "DPI-C" function set_v;
  int v = 0;
  int cnt = 0;
  int acc = 0;
  int y, w;
  function int set_v(input int a);
    v = a + 3;
    return v;
  endfunction
  always_comb y = poke(cnt);
  assign w = v * 2 + y;
  always @(posedge clk) begin
    cnt <= cnt + 1;
    acc <= acc + w;
    if (cnt == 20) begin
      $display("end acc=%0d v=%0d", acc, v);
      $finish;
    end
  end
endmodule
