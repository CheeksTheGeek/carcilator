// `sel ? a : 1'bx` and `sel ? 8'bz : b`: with known inputs the fast body runs while the known arm
// is selected and hands over to the four-state body when the X or Z arm is (LRM 11.4.11: the
// selected arm is the result). Equal to the interpreter, X and Z included.
module tb;
  reg clk = 0;
  reg [7:0] cnt = 8'h01;
  reg [7:0] a = 8'h5a;
  wire sel = cnt[1];
  wire [7:0] y1 = sel ? a : 8'bx;
  wire [7:0] y2 = cnt[0] ? 8'bz : a ^ cnt;
  wire y3 = cnt[2] ? 1'b1 : 1'bx;
  reg [7:0] r1, r2, r3, r4;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    cnt <= cnt + 8'd1;
    r1 <= y1;
    r2 <= y2;
    r3 <= {7'b0, y3};
    r4 <= y1 & y2;
  end
  initial begin
    repeat (10) begin
      #10 $display("t=%0t r1=%b r2=%b r3=%b r4=%b", $time, r1, r2, r3, r4);
    end
    $finish;
  end
endmodule
