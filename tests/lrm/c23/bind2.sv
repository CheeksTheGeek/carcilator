`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
interface ifc; logic x = 1; endinterface
module tgt; int a = 1; endmodule
module tgt2; int a = 2; endmodule
module addon (input int a); int dbl; always_comb dbl = a * 2; endmodule
module t;
  tgt u0(); tgt u1(); tgt2 v0();
  bind t.u0 addon only_u0 (.a(a));
  bind tgt : u1 addon only_u1 (.a(a));
  bind tgt ifc bi();
  initial begin
    #1;
    `CHK("23.11.bind-instance-form", u0.only_u0.dbl == 2)
    `CHK("23.11.bind-module-colon-instance", u1.only_u1.dbl == 2)
    `CHK("23.11.bind-interface-instance", u0.bi.x == 1)
    $finish;
  end
endmodule
