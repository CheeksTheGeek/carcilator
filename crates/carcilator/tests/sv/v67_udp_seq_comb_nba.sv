primitive d_edge_ff(q, clock, data);
  output q;
  reg q;
  input clock, data;
  initial q = 1'b1;
  table
    F 0 : ? : 0;
    (10) 1 : ? : 1;
    R 0 : ? : 1;
    (0?) 1 : ? : 0;
  endtable
endprimitive
module t;
  reg clk = 0, d = 0, q;
  d_edge_ff g (q, clk, d);
  int cycle = 0;
  always #1 clk = ~clk;
  always @(posedge clk or negedge clk) begin
    cycle <= cycle + 1;
    $display("cycle=%0d q=%b", cycle, q);
    if (cycle == 0) d <= 1;
    if (cycle == 1) d <= 0;
    if (cycle == 4) d <= 1;
    if (cycle == 7) $finish;
  end
endmodule
