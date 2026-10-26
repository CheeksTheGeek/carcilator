// An export writes a variable read by a continuous assignment and an always_comb; the context
// import that reaches it is called from a clocked process.
module t;
  reg clk = 0;
  always #5 clk = ~clk;
  import "DPI-C" context function int poke(input int x);
  export "DPI-C" function set_v;
  int v = 0;
  int cnt = 0;
  int acc = 0;
  int w, u;
  function int set_v(input int a);
    v = a + 3;
    return v;
  endfunction
  assign w = v * 2;
  always_comb u = w + v;
  always @(posedge clk) begin
    cnt <= cnt + 1;
    acc <= acc + u;
    if (cnt == 20) begin
      $display("end acc=%0d v=%0d w=%0d u=%0d", acc, v, w, u);
      $finish;
    end
  end
  always @(negedge clk) begin
    void'(poke(cnt));
    $display("cnt=%0d v=%0d w=%0d u=%0d", cnt, v, w, u);
  end
endmodule
