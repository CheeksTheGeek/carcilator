// LRM 7.9.11: the default of an associative array literal is returned by a read of a missing key.
module t;
  int a [string] = '{"x": 1, "y": 2, default: 7};
  logic [7:0] m [int] = '{3: 8'h33, default: 8'hAA};
  int b [string];
  int v, w, z;
  initial begin
    v = a["zz"]; w = m[99]; z = m[3];
    b = a;
    if (v == 7 && a.num() == 2 && w == 8'hAA && z == 8'h33 && !m.exists(99) && b["q"] == 7) begin
      a = '{"k": 3};
      if (a["q"] == 0) $display("PASS");
      else $display("FAIL replaced");
    end else $display("FAIL %0d %0d %0d %0d", v, w, z, a.num());
    $finish;
  end
endmodule
