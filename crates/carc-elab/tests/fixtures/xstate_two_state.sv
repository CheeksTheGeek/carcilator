// Two-state semantics (Verilator): X/Z literal bits become 0, uninitialised is 0, X conditions are
// false, division by zero is 0. Wildcard operands (case items, ===, ==?, inside) keep their X/Z.
module xstate_two_state;
  logic [3:0] u, v, uninit, r;
  logic [7:0] m [4];
  logic [3:0] sel;
  logic one;
  integer i, z0;
  wire [3:0] wi;
  initial begin
    z0 = $time;
    i = 5 + z0;
    u = 4'bx01x;
    v = u + 1;
    $display("u=%b v=%b", u, v);
    $display("uninit=%b wi=%b", uninit, wi);
    $display("isunk=%0d", $isunknown(u));
    $display("eq3=%b ne3=%b", u === 4'bx01x, u !== 4'bx01x);
    $display("eq=%b", u == 4'bx010);
    $display("weq=%b wne=%b", u ==? 4'b0?10, u !=? 4'b0?10);
    m[0] = 8'h12; m[1] = 8'h34; m[2] = 8'h56; m[3] = 8'h78;
    sel = 4'b1010;
    u = 4'b0010;
    casez (u)
      4'b00?0: $display("casez hit");
      default: $display("casez miss");
    endcase
    casex (u)
      4'bx0x0: $display("casex miss-or-hit");
      default: $display("casex default");
    endcase
    case (u)
      4'bx010: $display("case x hit");
      default: $display("case x miss");
    endcase
    one = 1'bx;
    if (one) $display("if x true"); else $display("if x false");
    $display("tern=%b", one ? 4'b1111 : 4'b0000);
    $display("div=%0d mod=%0d", 4'd4 / z0[3:0], 4'd4 % z0[3:0]);
    r = 4'bx;
    $display("r=%b", r);
    $display("inside=%b", u inside {4'b00x0, 4'b1111});
  end
endmodule
