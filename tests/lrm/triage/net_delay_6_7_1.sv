// LRM 6.7.1: a delay in a net declaration applies to every driver of the net: "wire #3 v; assign v = x;" delays x by 3.
`timescale 1ns/1ns
module t;
  reg x;
  wire #3 v;
  assign v = x;
  initial begin
    x = 0; #10;
    x = 1; #2;
    if (v === 1'b0) $display("PASS 6.7.1-net-delay-before"); else $display("FAIL 6.7.1-net-delay-before v=%b", v);
    #2;
    if (v === 1'b1) $display("PASS 6.7.1-net-delay-after"); else $display("FAIL 6.7.1-net-delay-after v=%b", v);
    $finish;
  end
endmodule
