`define CHK(ID, COND) begin if (COND) $display("PASS %s", ID); else $display("FAIL %s", ID); end
module drv(output wire o); assign o = 1'b1; endmodule
module inv(input wire i, output wire q); assign q = ~i; endmodule
module t;
  interconnect ic, ic2;
  wire y;
  drv u1(.o(ic));
  inv u2(.i(ic), .q(ic2));
  inv u3(.i(ic2), .q(y));
  nettype logic [3:0] nt4;
  nt4 nv;
  assign nv = 4'd6;
  initial begin
    #1;
    `CHK("6.6.8-interconnect-passes-value", y === 1'b1)
    `CHK("6.6.7-user-nettype-value", nv === 4'd6)
    $finish;
  end
endmodule
