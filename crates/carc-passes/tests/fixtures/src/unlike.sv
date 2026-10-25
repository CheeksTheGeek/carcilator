module unlike(input logic clk, input logic c, input logic d, input logic [7:0] a, output logic [7:0] y);
  always_ff @(posedge clk) begin
    if (c) begin
      y <= a;
    end else begin
      $display("bad %d", a);
      $stop;
    end
    if (d) $finish; else y <= a + 8'd1;
  end
endmodule
