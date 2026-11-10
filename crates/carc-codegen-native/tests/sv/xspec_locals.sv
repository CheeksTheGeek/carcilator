// Four-state locals of a combinational or clocked body: a loop variable (written first, so its
// initial X is dead), an automatic variable read before it is written (X, LRM 6.8), one written
// in parts (bits never written stay X), and one written under a condition. The units must stay
// static and equal the interpreter.
module tb;
  reg clk = 0;
  reg [7:0] cnt = 8'h01;
  reg [15:0] o1, o2, o4;
  reg [7:0] o3, o5;
  always #5 clk = ~clk;
  always_comb begin
    integer i;
    o1 = 16'h0;
    for (i = 0; i < 8; i = i + 1) o1[i*2 +: 2] = cnt[i] ? 2'b10 : 2'b01;
  end
  always_comb begin
    automatic logic [7:0] t;
    o2 = {t, cnt};
  end
  always_comb begin
    automatic logic [7:0] t;
    t[3:0] = cnt[3:0];
    o3 = t;
  end
  always_comb begin
    automatic logic [15:0] t;
    if (cnt[0]) t = {cnt, cnt};
    o4 = t;
  end
  always @(posedge clk) begin
    automatic logic [7:0] u;
    integer k;
    u = cnt;
    for (k = 0; k < 3; k = k + 1) u = u + (u >> 1);
    o5 <= u;
    cnt <= cnt + 8'd5;
  end
  initial begin
    repeat (8) begin
      #10 $display("t=%0t o1=%b o2=%b o3=%b o4=%b o5=%b", $time, o1, o2, o3, o4, o5);
    end
    $finish;
  end
endmodule
