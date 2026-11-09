`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
module t;
  localparam int SV_COV_START = 1, SV_COV_STOP = 0, SV_COV_RESET = 2, SV_COV_CHECK = 3;
  localparam int SV_COV_MODULE = 1, SV_COV_HIER = 2, SV_COV_ASSERTION = 3, SV_COV_FSM_STATE = 4, SV_COV_STATEMENT = 5, SV_COV_TOGGLE = 6;
  localparam int SV_COV_OVERFLOW = -2, SV_COV_ERROR = -1, SV_COV_NOCOV = 0, SV_COV_OK = 1, SV_COV_PARTIAL = 2;
  int rc; real r; int mx;
  reg [3:0] a = 0;
  initial begin
    a = 1; a = 2;
    rc = $coverage_control(SV_COV_START, SV_COV_STATEMENT, SV_COV_MODULE, "t");
    `CHK("40.3.coverage_control-returns-defined-code", rc >= -2 && rc <= 2)
    rc = $coverage_control(SV_COV_CHECK, SV_COV_STATEMENT, SV_COV_MODULE, "t");
    `CHK("40.3.coverage_control-check-code", rc >= -2 && rc <= 2)
    mx = $coverage_get_max(SV_COV_STATEMENT, SV_COV_MODULE, "t");
    `CHK("40.3.coverage_get_max-code", mx >= -2)
    rc = $coverage_get(SV_COV_STATEMENT, SV_COV_MODULE, "t");
    `CHK("40.3.coverage_get-code", rc >= -2)
    rc = $coverage_merge(SV_COV_STATEMENT, "lrm_none");
    `CHK("40.3.coverage_merge-code", rc >= -2 && rc <= 2)
    rc = $coverage_save(SV_COV_STATEMENT, "lrm_cov_db");
    `CHK("40.3.coverage_save-code", rc >= -2 && rc <= 2)
    r = $get_coverage();
    `CHK("40.3.get_coverage-percentage-range", r >= 0.0 && r <= 100.0)
    $set_coverage_db_name("lrm_covdb");
    $load_coverage_db("lrm_covdb");
    rc = $coverage_control(SV_COV_STOP, SV_COV_STATEMENT, SV_COV_MODULE, "t");
    `CHK("40.3.coverage_control-stop", rc >= -2 && rc <= 2)
    $finish;
  end
endmodule
