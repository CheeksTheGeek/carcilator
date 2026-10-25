module pad(inout wire io, input wire oe, input wire v);
  assign io = oe ? v : 1'bz;
endmodule

module big (input wire clk, input wire [7:0] d, output reg [7:0] q);
  /*verilator inline_module*/
  reg [7:0] s0, s1, s2;
  always @(posedge clk) begin
    s0 <= d + 8'd1;
    s1 <= s0 ^ d;
    s2 <= s1 & s0;
    q <= s2 | s1;
  end
endmodule

module pubm (input wire clk, input wire a, output reg b);
  /*verilator public_module*/
  always @(posedge clk) b <= ~a;
endmodule

module top(input wire clk, input wire [7:0] d, output wire [7:0] q, output wire b, inout wire p);
  wire [7:0] q0, q1;
  big g0(.clk(clk), .d(d), .q(q0));
  big g1(.clk(clk), .d(q0), .q(q1));
  assign q = q1;
  pubm pm(.clk(clk), .a(d[0]), .b(b));
  pad pd(.io(p), .oe(d[1]), .v(d[2]));
endmodule
