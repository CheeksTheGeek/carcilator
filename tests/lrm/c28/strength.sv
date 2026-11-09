`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
module t;
  reg a1 = 1, a0 = 0;
  wire n1, n2, n3, n4, n6, n8;
  assign (strong1, weak0) n1 = 1'b1;
  assign (strong1, weak0) n1 = 1'b0;   // 0 from the weak0 drive: loses to strong1 -> 1 (conflict resolved by strength)
  assign (pull1, pull0) n2 = 1'b1;
  assign (pull1, strong0) n2 = 1'b0;   // strong0 beats pull1 -> 0
  assign (strong1, strong0) n3 = 1'b1;
  assign (strong1, strong0) n3 = 1'b0; // equal strength conflict -> x
  assign (weak1, weak0) n4 = 1'b1;
  assign (pull1, pull0) n4 = 1'b0;     // pull0 beats weak1 -> 0
  assign n6 = 1'bz;
  wire (pull1, pull0) n7 = 1'b1;
  assign (supply0, supply1) n8 = 1'b0;
  assign (weak1, weak0) n8 = 1'b1;
  wand wa; assign wa = 1'b1; assign wa = 1'b0;
  wor wo; assign wo = 1'b0; assign wo = 1'b1;
  wand wa2; assign wa2 = 1'b1; assign wa2 = 1'bz;
  tri0 t0; tri1 t1;
  wire w_x; assign w_x = 1'b1; assign w_x = 1'b0;
  wire sup0 = 1'b1; supply0 s0; supply1 s1;
  trireg (large) tr; reg tr_en = 1, tr_d = 1;
  assign tr = tr_en ? tr_d : 1'bz;
  wire v1, v2, v3;
  assign (strong1, strong0) v1 = 1'b1;
  assign (pull1, pull0) v2 = 1'b1;
  assign (weak1, weak0) v3 = 1'b1;
  initial begin
    #1;
    `CHK("28.11.strong1-beats-weak0", n1 === 1)
    `CHK("28.11.strong0-beats-pull1", n2 === 0)
    `CHK("28.12.equal-strength-conflict-x", n3 === 1'bx)
    `CHK("28.12.pull0-beats-weak1", n4 === 0)
    `CHK("28.12.z-resolves-to-other", n6 === 1'bz)
    `CHK("28.15.wand-0-wins", wa === 0)
    `CHK("28.15.wor-1-wins", wo === 1)
    `CHK("28.15.wand-z-1", wa2 === 1)
    `CHK("28.15.tri0-pulldown", t0 === 0)
    `CHK("28.15.tri1-pullup", t1 === 1)
    `CHK("28.15.wire-conflict-x", w_x === 1'bx)
    `CHK("28.15.supply0-supply1", s0 === 0 && s1 === 1)
    `CHK("28.15.trireg-charge-store", tr === 1)
    tr_en = 0; #1;
    `CHK("28.15.trireg-holds-after-z", tr === 1)
    `CHK("21.2.v-format-strong1", $sformatf("%v", v1) == "St1")
    `CHK("21.2.v-format-pull1", $sformatf("%v", v2) == "Pu1")
    `CHK("21.2.v-format-weak1", $sformatf("%v", v3) == "We1")
    $finish;
  end
endmodule
