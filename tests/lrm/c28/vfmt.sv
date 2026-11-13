`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
// 21.2.1.5 Table 21-3: %v prints the strength and the value (three characters per bit); nets with
// one driver show that driver's strength for the value it drives
module t;
  supply0 s0; supply1 s1;
  tri0 t0; tri1 t1;
  wire pu, pd;
  pullup (pu);
  pulldown (pd);
  wire gw; buf (weak1, weak0) gb (gw, 1'b1);
  wire gwp; and (pull1, pull0) ga (gwp, 1'b1, 1'b0);
  wire [1:0] vv; assign (pull1, pull0) vv = 2'b10;
  wire z1; assign (weak1, weak0) z1 = 1'bz;
  wire x1; assign (strong1, strong0) x1 = 1'bx;
  wire [2:0] w3 = 3'b101;
  wire sd = 1'b0;
  initial begin
    #1;
    `CHK("21.2.1.5.supply0", $sformatf("%v", s0) == "Su0")
    `CHK("21.2.1.5.supply1", $sformatf("%v", s1) == "Su1")
    `CHK("21.2.1.5.tri0-undriven-pull0", $sformatf("%v", t0) == "Pu0")
    `CHK("21.2.1.5.tri1-undriven-pull1", $sformatf("%v", t1) == "Pu1")
    `CHK("21.2.1.5.pullup-primitive", $sformatf("%v", pu) == "Pu1")
    `CHK("21.2.1.5.pulldown-primitive", $sformatf("%v", pd) == "Pu0")
    `CHK("21.2.1.5.weak-gate-output", $sformatf("%v", gw) == "We1")
    `CHK("21.2.1.5.pull-gate-output-value-0", $sformatf("%v", gwp) == "Pu0")
    `CHK("21.2.1.5.vector-blank-separated", $sformatf("%v", vv) == "Pu1 Pu0")
    `CHK("21.2.1.5.z-is-HiZ", $sformatf("%v", z1) == "HiZ")
    `CHK("21.2.1.5.x-with-strength", $sformatf("%v", x1) == "StX")
    `CHK("21.2.1.5.net-declaration-assignment", $sformatf("%v", w3) == "St1 St0 St1")
    `CHK("21.2.1.5.default-strong", $sformatf("%v", sd) == "St0")
    `CHK("21.2.1.5.width-and-text", $sformatf("[%v][%v]", s1, pu) == "[Su1][Pu1]")
  end
endmodule
