// LRM 11.4.11: ?: over class handles of a derived and a base class (and null) yields a handle of the common type.
module t;
  class B; int x = 1; endclass
  class D extends B; int x2 = 2; endclass
  B b; D d; B r; bit c;
  initial begin
    b = new; d = new; d.x = 5;
    c = 1; r = c ? d : b;
    if (r.x == 5) $display("PASS 11.4.11-derived-arm"); else $display("FAIL 11.4.11-derived-arm");
    c = 0; r = c ? d : b;
    if (r == b) $display("PASS 11.4.11-base-arm"); else $display("FAIL 11.4.11-base-arm");
    c = 1; r = c ? null : b;
    if (r == null) $display("PASS 11.4.11-null-arm"); else $display("FAIL 11.4.11-null-arm");
    c = 0; r = c ? b : null;
    if (r == null) $display("PASS 11.4.11-null-else"); else $display("FAIL 11.4.11-null-else");
    $finish;
  end
endmodule
