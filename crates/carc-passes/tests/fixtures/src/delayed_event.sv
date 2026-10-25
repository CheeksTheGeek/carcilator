module delayed_event(input logic clk, input logic [7:0] d, output logic [7:0] q);
  event e;
  always_ff @(posedge clk) begin
    q <= d;
    ->> e;
  end
  always @(e) $display("e");
endmodule
