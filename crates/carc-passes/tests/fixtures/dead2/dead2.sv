package pk;
  typedef struct packed { logic [3:0] hi; logic [3:0] lo; } pair_t;
  typedef logic [7:0] unused_t;
  function automatic logic [3:0] pkg_used(input logic [3:0] v); return v ^ 4'd5; endfunction
  function automatic logic [3:0] pkg_unused(input logic [3:0] v); return v; endfunction
endpackage
module sub(input logic [3:0] i, output logic [3:0] o);
  function automatic logic [3:0] inc(input logic [3:0] v); return v + 4'd1; endfunction
  assign o = inc(i);
endmodule
module unused_mod(input logic x, output logic y);
  assign y = x;
endmodule
module top(input logic clk, input logic [3:0] a, output logic [3:0] q);
  function automatic logic [3:0] used(input logic [3:0] v); return v + 4'd1; endfunction
  function automatic logic [3:0] unused(input logic [3:0] v); return v - 4'd1; endfunction
  function automatic logic [3:0] chain_a(input logic [3:0] v); return chain_b(v); endfunction
  function automatic logic [3:0] chain_b(input logic [3:0] v); return v; endfunction
  function automatic logic [3:0] recur(input logic [3:0] v); return (v == 0) ? 4'd0 : recur(v - 4'd1); endfunction
  logic [3:0] dead_sig, s1;
  pk::pair_t p;
  sub u0(.i(a), .o(s1));
  always_ff @(posedge clk) begin
    q <= used(s1) + pk::pkg_used(a);
    dead_sig <= a;
    p <= '{hi: a, lo: s1};
  end
endmodule
