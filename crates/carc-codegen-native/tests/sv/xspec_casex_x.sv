// casex/casez/case/if with an X selector.
module tb;
  reg clk = 0;
  reg [3:0] sel;
  reg [3:0] n = 0;
  reg [3:0] rx, rz, rc;
  reg ri;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    n <= n + 4'd1;
    sel <= (n == 4'd3) ? 4'b1x0z : (n == 4'd5) ? 4'b10zz : n;
  end
  always @(posedge clk) begin
    casex (sel)
      4'b1xxx: rx <= 4'd1;
      4'b0x1x: rx <= 4'd2;
      default: rx <= 4'd3;
    endcase
    casez (sel)
      4'b1zzz: rz <= 4'd1;
      4'b0z1z: rz <= 4'd2;
      default: rz <= 4'd3;
    endcase
    case (sel)
      4'b1x0z: rc <= 4'd1;
      4'b0001: rc <= 4'd2;
      default: rc <= 4'd3;
    endcase
    if (sel[1]) ri <= 1'b1; else ri <= 1'b0;
  end
  initial begin
    repeat (9) begin
      #10 $display("t=%0t sel=%b rx=%0d rz=%0d rc=%0d ri=%b", $time, sel, rx, rz, rc, ri);
    end
    $finish;
  end
endmodule
