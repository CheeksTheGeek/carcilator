// $countones, $onehot and $onehot0 of four-state operands count only the bits that are 1 (LRM
// 20.9: X and Z are not counted) and never return X.
module tb;
  reg clk = 0;
  reg [7:0] cnt = 8'h05;
  reg [7:0] ux;
  wire [7:0] mixed = {cnt[3:0], 4'b0};
  reg [31:0] c1, c2, c3;
  reg o1, o2, o3, z1;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    cnt <= cnt + 8'd1;
    ux[3:0] <= cnt[3:0];
    c1 <= $countones(ux);
    c2 <= $countones(mixed);
    c3 <= $countones(cnt);
    o1 <= $onehot(ux);
    o2 <= $onehot0(ux);
    o3 <= $onehot(cnt);
    z1 <= $isunknown(ux);
  end
  initial begin
    repeat (8) begin
      #10 $display("t=%0t c1=%0d c2=%0d c3=%0d o1=%b o2=%b o3=%b z1=%b", $time, c1, c2, c3, o1, o2, o3, z1);
    end
    $finish;
  end
endmodule
