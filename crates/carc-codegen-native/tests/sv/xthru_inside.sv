// `inside` over four-state operands (LRM 11.4.13): `a inside {x, y, [lo:hi]}` is `a ==? x || a ==? y || (a >= lo &&
// a <= hi)` in four-state logic: X and Z bits of a set value are wildcards, an item that cannot be decided is X, and
// the result is 1 when some item surely matches. Before, a unit with an `inside` of four-state values had no native
// body and stayed on the event kernel with everything that reads it.
module t;
  logic clk = 0;
  always #5 clk = ~clk;
  logic [7:0] a, s;
  logic signed [7:0] sg;
  logic [11:0] cnt;
  logic r1, r2, r3, r4, r5;  // r5: a set that is all wildcards
  always_comb begin
    r1 = a inside {8'd3, 8'd5, 8'h1x};
    r2 = a inside {[8'd10:8'd20], 8'd99};
    r3 = (s inside {[8'd2:8'd4]}) ^ (a inside {8'b0000_00x1});
    r4 = sg inside {[-8'sd3:8'sd3], 8'sd100};
    r5 = a inside {8'bxxxx_xxxx};
  end
  always @(posedge clk) begin
    cnt <= cnt + 12'd1;
    a <= cnt[7:0] ^ 8'h0f;
    s <= cnt[10:3];
    sg <= cnt[7:0] - 8'sd6;
  end
  initial begin
    cnt = 12'h000;
    a = 8'h00;
    s = 8'd0;
    sg = 8'sd0;
    repeat (3) @(posedge clk);
    // unknown bits in the operand
    a = 8'b0000_0x01;
    s = 8'bx;
    sg = 8'sbxxxx_0000;
    #1 $display("t=%0t a=%b s=%b sg=%b r=%b%b%b%b%b", $time, a, s, sg, r1, r2, r3, r4, r5);
    a = 8'b0001_1111;
    s = 8'd3;
    sg = 8'sd2;
    #1 $display("t=%0t a=%b s=%b sg=%b r=%b%b%b%b%b", $time, a, s, sg, r1, r2, r3, r4, r5);
    a = 8'b0000_xxxx;
    #1 $display("t=%0t a=%b s=%b sg=%b r=%b%b%b%b%b", $time, a, s, sg, r1, r2, r3, r4, r5);
    repeat (40) @(posedge clk) $display("t=%0t cnt=%h a=%b s=%b sg=%b r=%b%b%b%b%b", $time, cnt, a, s, sg, r1, r2, r3, r4, r5);
    $finish;
  end
endmodule
