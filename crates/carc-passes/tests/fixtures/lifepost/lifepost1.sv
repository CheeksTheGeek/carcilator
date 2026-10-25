// V3LifePost fixture: NBA shadow-variable pairs, plain and with repeated/partial writes.
module top(input logic clk, input logic [7:0] d, input logic [95:0] w, input logic sel,
           output logic [7:0] q, output logic [95:0] big, output logic [7:0] r, output logic [7:0] s,
           output logic [95:0] big2, output logic [7:0] t);
  always @(posedge clk) begin
    q <= d;
    if (sel) q <= d + 8'd1;
    r <= q;
    big[3:0] <= w[3:0];
    big[70:67] <= w[70:67];
    if (sel) big[3:0] <= w[7:4];
    s <= big[7:0] ^ d;
  end
  always @(posedge clk) begin
    big2[3:0] <= w[3:0];
    big2[70:67] <= w[70:67];
    if (sel) big2[3:0] <= w[7:4];
    t = big2[7:0];  // old-value read after the NBA writes: forces narrowing, not deletion
  end
endmodule
