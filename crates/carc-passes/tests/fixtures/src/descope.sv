module leaf(input logic clk, input logic [7:0] d, output logic [7:0] q);
  /*verilator no_inline_module*/
  logic [7:0] r;
  task automatic bump(input logic [7:0] v);
    /*verilator public*/
    r = r + v;
  endtask
  function automatic logic [7:0] peek(input logic [7:0] k);
    /*verilator public*/
    return r ^ k;
  endfunction
  always_ff @(posedge clk) begin
    bump(d);
    q <= peek(d);
  end
endmodule

module mid(input logic clk, input logic [7:0] d, output logic [7:0] q);
  /*verilator no_inline_module*/
  logic [7:0] q0, q1;
  leaf l0(.clk(clk), .d(d), .q(q0));
  leaf l1(.clk(clk), .d(d + 8'd1), .q(q1));
  always_ff @(posedge clk) q <= q0 + q1;
endmodule

module descope(input logic clk, input logic [7:0] d, output logic [7:0] q, output logic [7:0] p);
  mid m0(.clk(clk), .d(d), .q(q));
  mid m1(.clk(clk), .d(~d), .q(p));
  initial $display("%m");
endmodule
