`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
package pa; int v = 1; int only_a = 11; endpackage
package pb; int v = 2; int only_b = 22; endpackage
int v = 9;   // $unit scope
module t;
  import pa::*;
  import pb::*;
  int v2;
  initial begin
    // 26.5: a wildcard import does not hide a $unit-scope name, but a local declaration does
    `CHK("26.5.wildcard-both-unambiguous", only_a == 11 && only_b == 22)
    `CHK("26.5.qualified-resolves-ambiguity", pa::v == 1 && pb::v == 2)
    begin
      int v = 5;   // local declaration shadows
      `CHK("26.5.local-shadows", v == 5)
    end
    `CHK("26.3.dollar-unit", $unit::v == 9)
    $finish;
  end
endmodule
