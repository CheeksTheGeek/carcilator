`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
module t;
  string s; int rc; int v; reg [31:0] r; string fmt;
  initial begin
    `CHK("21.6.test-plusargs-absent", $test$plusargs("NOSUCHARG_XYZ") == 0)
    `CHK("21.6.test-plusargs-prefix", $test$plusargs("LRM_") != 0)
    rc = $value$plusargs("LRMV=%d", v);
    `CHK("21.6.value-plusargs-d", rc == 1 && v == 42)
    rc = $value$plusargs("NOPE=%d", v);
    `CHK("21.6.value-plusargs-absent", rc == 0)
    rc = $value$plusargs("LRMS=%s", s);
    `CHK("21.6.value-plusargs-s", rc == 1 && s == "hello")
    rc = $value$plusargs("LRMH=%h", r);
    `CHK("21.6.value-plusargs-h", rc == 1 && r == 32'hbeef)
    rc = $system("true");
    `CHK("20.17.system-ret0", rc == 0)
    rc = $system("exit 3");
    `CHK("20.17.system-retcode", rc == 3 || rc == 768)
    $sformat(s, "%0d-%s", 5, "x");
    `CHK("21.3.sformat", s == "5-x")
    s = $sformatf("%0d", 7);
    `CHK("21.3.sformatf", s == "7")
    $finish;
  end
endmodule
