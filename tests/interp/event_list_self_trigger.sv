// `always @*` reading nothing never runs; a body that changes a signal of its own event list
// without suspending is woken again (Verilator compares trigger values after the body ran).
module t;
  int a;
  // verilator lint_off ALWNEVER
  always @* a = 100;
  // verilator lint_on ALWNEVER
  int c1 = 0, c2 = 0, b = 0;
  always @(b, c1) begin
    c2 = c1 >> 3;
    c1 = b << 3;
  end
  initial begin
    #1 $display("a=%0d", a);
    b = 16;
    #1 $display("c1=%0d c2=%0d", c1, c2);
    $finish;
  end
endmodule
