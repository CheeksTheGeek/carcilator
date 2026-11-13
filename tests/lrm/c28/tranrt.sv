`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
// 28.8: bidirectional pass switches with run-time control; 28.13 / 28.14: strength reduction
module t;
  reg da = 1'bz, db = 1'bz, en = 0;
  wire a, b;
  assign a = da; assign b = db;
  tranif1 t1 (a, b, en);                     // 28.8: off, the nets stay apart
  reg dc = 1'bz, dd = 1'bz, en0 = 1;
  wire c, d;
  assign c = dc; assign d = dd;
  tranif0 t2 (c, d, en0);                    // control 1 turns tranif0 off
  // a chain of two switches through a middle net
  reg de = 1'bz, df = 1'bz, e1 = 0, e2 = 0;
  wire e, m, f;
  assign e = de; assign f = df;
  tranif1 t3 (e, m, e1);
  tranif1 t4 (m, f, e2);
  // 28.13: supply passes as strong; 28.14 Table 28-8: resistive gives pull
  wire s1, s2, s3, s4;
  assign (supply0, supply1) s1 = 1'b1;
  reg hi = 1;
  tranif1 t5 (s1, s2, hi);
  wire r1, r2, r3;
  assign (supply0, supply1) r1 = 1'b1;
  rtran t6 (r1, r2);
  rtran t7 (r2, r3);
  // contention across a conducting switch, and a stronger side winning over a weaker one
  reg g1 = 1, g2 = 0;
  wire g, h;
  assign g = g1;
  assign (weak0, weak1) h = g2;
  tran t8 (g, h);
  initial begin
    #1;
    da = 1; #1;
    `CHK("28.8.tranif1-off-isolates", b === 1'bz && a === 1'b1)
    en = 1; #1;
    `CHK("28.8.tranif1-on-passes-a-to-b", b === 1'b1)
    da = 1'bz; db = 0; #1;
    `CHK("28.8.tranif1-on-passes-b-to-a", a === 1'b0)
    en = 0; #1;
    `CHK("28.8.tranif1-turned-off-releases", a === 1'bz && b === 1'b0)
    en = 1'bx; db = 1'bz; da = 1; #1;
    `CHK("28.8.unknown-control-gives-unknown", b === 1'bx && $sformatf("%v", b) == "StH")
    dc = 1; #1;
    `CHK("28.8.tranif0-control-1-off", d === 1'bz)
    en0 = 0; #1;
    `CHK("28.8.tranif0-control-0-on", d === 1'b1)
    de = 1; #1;
    `CHK("28.8.chain-both-off", f === 1'bz && m === 1'bz)
    e1 = 1; #1;
    `CHK("28.8.chain-first-on", m === 1'b1 && f === 1'bz)
    e2 = 1; #1;
    `CHK("28.8.chain-both-on", f === 1'b1)
    `CHK("28.13.supply-passes-as-strong", $sformatf("%v", s2) == "St1")
    `CHK("28.14.rtran-supply-to-pull", $sformatf("%v", r2) == "Pu1")
    `CHK("28.14.two-rtran-pull-to-weak", $sformatf("%v", r3) == "We1")
    `CHK("28.12.strong-beats-weak-over-tran", h === 1'b1 && g === 1'b1)
    `CHK("28.12.weak-side-reports-strong", $sformatf("%v %v", g, h) == "St1 St1")
  end
endmodule
