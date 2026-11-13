`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
module t;
  wire a, b, c, d, e, f, g, h;
  reg da = 1'bz, db = 1'bz, dc = 1'bz, dd = 1'bz, de = 1'bz, df = 1'bz;
  assign a = da; assign b = db;
  tran t1 (a, b);                        // always conducting: both sides are one net (28.8)
  assign c = dc; assign d = dd;
  tranif1 t2 (c, d, 1'b1);               // constant control: on
  assign e = de; assign f = df;
  tranif0 t3 (e, f, 1'b1);               // constant control: off, the nets stay separate
  wire [3:0] va, vb; reg [3:0] dva = 4'bz, dvb = 4'bz;
  assign va = dva; assign vb = dvb;
  tran t4 (va, vb);
  initial begin
    da = 1; #1;
    `CHK("28.8.tran-passes-a-to-b", b === 1'b1 && a === 1'b1)
    da = 1'bz; db = 0; #1;
    `CHK("28.8.tran-passes-b-to-a", a === 1'b0)
    da = 1; #1;
    `CHK("28.8.tran-conflict-x", a === 1'bx && b === 1'bx)
    dc = 1; #1;
    `CHK("28.8.tranif1-const-on", d === 1'b1)
    de = 1; #1;
    `CHK("28.8.tranif0-const-off-isolates", f === 1'bz && e === 1'b1)
    dva = 4'b1010; #1;
    `CHK("28.8.tran-vector", vb === 4'b1010)
    $finish;
  end
endmodule
