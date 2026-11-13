// Lane v9-xbfix: an input port left unconnected (OpenPiton: `.sw()`, 8 bits) is driven with 'z by a unit of its own. When
// only an event-driven process reads it (an `initial` `$display` here), the variable is a local of its cluster function
// and the local was declared with the type of the packed two-plane field (u16 for an 8-bit net: E0308 against the u8
// value plane). Widths below and above the u8/u16/u32/u64 plane steps.
module mid(input k0, input [1:0] k1, input [7:0] sw8, input [15:0] sw16, input [4:0] sw5, input [8:0] sw9,
           input [31:0] sw32, input a, output [7:0] o);
  initial begin #7; $display("sw %b %b %b %b %b", sw8[7], sw16[15], sw5[4], sw9[8], sw32[31]); end
  assign o = {5'd0, k1, k0} + {7'd0, a};
endmodule

module tb;
  reg clk = 0;
  reg [3:0] n = 0;
  reg [7:0] r;
  wire [7:0] o;
  mid m(.k0(1'b1), .k1(2'b11), .sw8(), .sw16(), .sw5(), .sw9(), .sw32(), .a(n[0]), .o(o));
  always #5 clk = ~clk;
  always @(posedge clk) begin
    n <= n + 4'd1;
    r <= o;
  end
  initial begin
    repeat (10) #10 $display("t=%0t n=%0d o=%b r=%b", $time, n, o, r);
    $finish;
  end
endmodule
