module decompose_ustruct(input logic clk, input logic [7:0] d, output logic [7:0] x, output logic y);
  typedef struct {
    logic [7:0] f;
    logic g;
  } us_t;
  us_t s [2];
  always_ff @(posedge clk) begin
    s[0].f <= d;
    s[1].f <= s[0].f + 8'd1;
    s[0].g <= d[0];
    s[1].g <= s[0].g;
  end
  assign x = s[1].f;
  assign y = s[1].g;
endmodule
