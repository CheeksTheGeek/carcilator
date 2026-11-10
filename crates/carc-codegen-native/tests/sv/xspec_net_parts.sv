// Wires whose drivers each drive their own bits (part selects, a generate loop of bit and element
// drivers), and an array of wires driven element by element: LRM 6.5 gives every bit its single
// driver's value, a bit nobody drives is Z. They must be two-plane fields beside their static
// drivers and readers (the same static units as with --two-state), with X and Z driven on some parts.
module sub(input [3:0] a, output [3:0] y);
  assign y = ~a;
endmodule
module tb;
  reg clk = 0;
  reg [7:0] cnt = 8'h01;
  reg [3:0] q = 4'h3;
  wire [15:0] bus;
  wire [7:0] pair;
  wire [3:0] el [0:3];
  wire [3:0] sy;
  assign bus[3:0] = cnt[3:0];
  assign bus[7:4] = cnt[7:4] ^ 4'ha;
  assign bus[11:8] = 4'bx1z0;
  // bus[15:12] is never driven: Z
  genvar i;
  generate
    for (i = 0; i < 8; i = i + 1) begin : g
      assign pair[i] = cnt[i] & q[i % 4];
    end
    for (i = 0; i < 4; i = i + 1) begin : e
      assign el[i] = cnt[3:0] + i;
    end
  endgenerate
  sub u(.a(q), .y(sy));
  reg [15:0] r1;
  reg [7:0] r2;
  reg [3:0] r3, r4, r5;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    cnt <= cnt + 8'd3;
    q <= q + 4'd1;
    r1 <= bus;
    r2 <= pair ^ 8'h5a;
    r3 <= el[1] ^ el[2];
    r4 <= sy;
    r5 <= el[3] + (bus[11:8] & 4'hf);
  end
  initial begin
    repeat (6) begin
      #10 $display("t=%0t r1=%b r2=%b r3=%b r4=%b r5=%b", $time, r1, r2, r3, r4, r5);
    end
    $finish;
  end
endmodule
