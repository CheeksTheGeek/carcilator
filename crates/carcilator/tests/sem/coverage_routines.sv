// The coverage-database routines (LRM 20.14): without coverage to query they report NOCOV (0),
// a merge of a database that does not exist is an error (-1).
module DUT; endmodule
module t;
  int unsigned i;
  int k;
  real r;
  DUT unit1();
  initial begin
    i = $coverage_control(`SV_COV_START, `SV_COV_TOGGLE, `SV_COV_HIER, "DUT");
    if (i !== 0) begin $display("FAIL control %0d", i); $stop; end
    i = $coverage_get_max(`SV_COV_TOGGLE, `SV_COV_HIER, "DUT");
    if (i !== 0) begin $display("FAIL max"); $stop; end
    r = $coverage_get(`SV_COV_TOGGLE, `SV_COV_HIER, "DUT");
    if (r != 0.0) begin $display("FAIL get"); $stop; end
    k = $coverage_merge(`SV_COV_TOGGLE, "some_name");
    if (k !== -1) begin $display("FAIL merge %0d", k); $stop; end
    k = $coverage_save(`SV_COV_TOGGLE, "some_name");
    if (k !== 0) begin $display("FAIL save"); $stop; end
    $set_coverage_db_name("coverage.db");
    $load_coverage_db("coverage.db");
    r = $get_coverage();
    // 19.11: no covergroup instance in the design -> 100.0
    if (r != 100.0) begin $display("FAIL get_coverage"); $stop; end
    $display("PASS");
    $finish;
  end
endmodule
