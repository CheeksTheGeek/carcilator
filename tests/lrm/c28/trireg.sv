`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
// 28.15.2 / 6.6.4: a trireg that loses all its drivers keeps its value at its charge strength
// (small, medium (default) or large) and %v prints that strength; Table 21-4 mnemonics
module t;
  reg d = 1'bz;
  trireg tm; assign tm = d;
  trireg (small) ts; assign ts = d;
  trireg (large) tl; assign tl = d;
  trireg tu;
  initial begin
    #1;
    `CHK("28.15.2.undriven-initial-unknown-charge", $sformatf("%v", tu) == "MeX")
    d = 1; #1;
    `CHK("28.12.driven-trireg-is-strong", $sformatf("%v", tm) == "St1")
    d = 1'bz; #1;
    `CHK("6.6.4.holds-value", tm === 1'b1 && ts === 1'b1 && tl === 1'b1)
    `CHK("28.15.2.default-charge-medium", $sformatf("%v", tm) == "Me1")
    `CHK("28.15.2.charge-small", $sformatf("%v", ts) == "Sm1")
    `CHK("28.15.2.charge-large", $sformatf("%v", tl) == "La1")
    d = 0; #1; d = 1'bz; #1;
    `CHK("28.15.2.charge-of-zero", $sformatf("%v %v %v", tm, ts, tl) == "Me0 Sm0 La0")
  end
endmodule
