// One Z pad among many unrelated nets: only the pad and what it feeds keep four-state types.
module pad_drv(input logic en, input logic [3:0] d, output tri [3:0] pad);
  assign pad = en ? d : 4'bzzzz;
endmodule

module top;
  logic en;
  logic [3:0] d;
  logic [7:0] a;
  tri [3:0] pad;
  wire [3:0] seen = pad;          // reachable from the pad: four-state
  wire [3:0] seen2 = seen ^ 4'h1; // and so is this
  wire [7:0] u0 = a + 8'd1;
  wire [7:0] u1 = u0 ^ a;
  wire [7:0] u2 = u1 & 8'h7f;
  wire [7:0] u3 = u2 | 8'h01;
  wire [7:0] u4 = ~u3;
  wire [7:0] u5 = u4 + u0;
  pad_drv drv(.en(en), .d(d), .pad(pad));
  initial begin
    a = 8'h12; d = 4'ha; en = 1'b1;
    #1 $display("en=1 seen=%h seen2=%h u5=%h", seen, seen2, u5);
    en = 1'b0;
    #1 $display("en=0 seen=%h seen2=%h", seen, seen2);
    $finish;
  end
endmodule
