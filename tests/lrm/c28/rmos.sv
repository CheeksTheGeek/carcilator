`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
// 28.14 Table 28-8: rnmos/rpmos/rcmos reduce the strength of the signal they pass; the device is
// unidirectional (data input to output), so the output side does not drive the input
module t;
  reg en = 0, nc = 0, pc = 1;
  wire i1, o1;
  assign (supply0, supply1) i1 = 1'b1;
  rnmos r1 (o1, i1, en);                    // supply to pull
  wire i2, o2;
  assign (pull0, pull1) i2 = 1'b0;
  rpmos r2 (o2, i2, en);                    // pull to weak
  wire i3, o3;
  assign (strong0, strong1) i3 = 1'b1;
  rcmos r3 (o3, i3, nc, pc);                // strong to pull
  wire i4, o4;
  assign (pull0, pull1) i4 = 1'b1;
  rnmos r4 (o4, i4, en);
  assign (strong0, strong1) o4 = 1'b0;      // drives the output side only
  initial begin
    #1;
    `CHK("28.14.rnmos-off-is-z", $sformatf("%v", o1) == "HiZ")
    `CHK("28.14.rpmos-control-0-is-on", $sformatf("%v", o2) == "We0")
    `CHK("28.14.rcmos-n0-p1-off", $sformatf("%v", o3) == "HiZ")
    en = 1; nc = 1; #1;
    `CHK("28.14.rnmos-supply-to-pull", $sformatf("%v", o1) == "Pu1")
    `CHK("28.14.rpmos-off", $sformatf("%v", o2) == "HiZ")
    `CHK("28.14.rcmos-strong-to-pull", $sformatf("%v", o3) == "Pu1")
    `CHK("28.14.input-keeps-its-strength", $sformatf("%v %v", i1, i3) == "Su1 St1")
    `CHK("28.14.unidirectional-output-does-not-drive-input", $sformatf("%v %v", i4, o4) == "Pu1 St0")
    en = 1'bx; #1;
    `CHK("28.8.unknown-control-supply-gives-PuH", $sformatf("%v", o1) == "PuH")
  end
endmodule
