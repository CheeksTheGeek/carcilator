module func(input logic clk, input logic [7:0] a, input logic [7:0] b, output logic [7:0] y, output logic [7:0] m);
  function automatic logic [7:0] maxf(input logic [7:0] x, input logic [7:0] w);
    if (x > w) return x;
    return w;
  endfunction
  logic [7:0] acc;
  task automatic bump(input logic [7:0] v);
    acc <= acc + v;
  endtask
  always_comb m = maxf(a, b);
  always_ff @(posedge clk) begin
    bump(m);
    y <= acc ^ maxf(8'd3, a);
  end
endmodule
