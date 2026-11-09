// `$global_clock` names the global clocking of the nearest enclosing instance that declares one
// (IEEE 1800-2023 14.14): one definition (`common_sub`) is bound differently in its two instances.
module subsystem1; logic subclk1 = 0; global clocking g1 @(subclk1); endclocking common_sub c(); initial forever #3 subclk1 = ~subclk1; endmodule
module subsystem2; logic subclk2 = 0; global clocking g2 @(subclk2); endclocking common_sub c(); initial forever #5 subclk2 = ~subclk2; endmodule
module common_sub; int n = 0; always @($global_clock) n++; endmodule
module t;
  subsystem1 s1(); subsystem2 s2();
  initial begin
    #31;
    // subclk1 toggles at 3, 6, ..., 30 (10 events); subclk2 at 5, 10, ..., 30 (6 events)
    if (s1.c.n == 10 && s2.c.n == 6) $display("PASS"); else $display("FAIL %0d %0d", s1.c.n, s2.c.n);
    $finish;
  end
endmodule
