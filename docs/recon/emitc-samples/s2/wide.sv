module wide(input logic clk, input logic [127:0] a, b, output logic [127:0] s, output logic [199:0] m);
  function automatic logic [127:0] mix(input logic [127:0] x, y);
    return (x ^ {y[63:0], y[127:64]}) + (x >> 3);
  endfunction
  logic [127:0] r;
  always_ff @(posedge clk) begin r <= mix(a,b); m <= {r, a[71:0]} * 200'd3; end
  assign s = r;
endmodule
