`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
// 6.6.4.1 capacitive networks: trireg nets joined by a conducting switch share charge and the
// larger one dominates; the nets keep the shared value when the switch opens again
module t;
  reg da = 1'bz, db = 1'bz, en = 0;
  trireg (large) ca;
  trireg (small) cb;
  assign ca = da;
  assign cb = db;
  tranif1 sw (ca, cb, en);
  initial begin
    #1;
    da = 1; db = 0; #1;
    `CHK("6.6.4.1.driven-separately", ca === 1'b1 && cb === 1'b0)
    da = 1'bz; db = 1'bz; #1;
    `CHK("6.6.4.1.isolated-hold-their-charge", ca === 1'b1 && cb === 1'b0)
    `CHK("28.15.2.isolated-charge-strengths", $sformatf("%v %v", ca, cb) == "La1 Sm0")
    en = 1; #1;
    `CHK("6.6.4.1.larger-capacitor-wins", ca === 1'b1 && cb === 1'b1)
    `CHK("6.6.4.1.shared-at-large", $sformatf("%v %v", ca, cb) == "La1 La1")
    en = 0; #1;
    `CHK("6.6.4.1.small-keeps-shared-value", cb === 1'b1 && ca === 1'b1)
    `CHK("28.15.2.small-back-to-its-size", $sformatf("%v %v", ca, cb) == "La1 Sm1")
  end
endmodule
