// Sequential constants: flops that never leave their initial value (enable tied off, reset 0),
// a hold register, wires tied to constants, and a reset-1 register that must stay a register.
module sub (
    input  logic       clk,
    input  logic       rst_n,
    input  logic       en,
    input  logic [7:0] d,
    output logic [7:0] q,
    output logic [7:0] z,
    output logic [7:0] one
);
  logic [7:0] held;
  logic [7:0] ones;
  always_ff @(posedge clk or negedge rst_n)
    if (!rst_n) begin
      q    <= 8'h00;
      held <= 8'h00;
      ones <= 8'h01;
    end else begin
      if (en) q <= d;
      held <= held;
      ones <= ones;
    end
  assign z   = held | 8'h00;
  assign one = ones;
endmodule

module top;
  logic clk = 0;
  logic rst_n = 0;
  logic [7:0] d = 0;
  logic [7:0] cnt = 0;
  logic [7:0] q0, z0, o0, q1, z1, o1;
  wire tied0 = 1'b0;
  wire tied1 = 1'b1;
  sub s0 (.clk, .rst_n, .en(tied0), .d, .q(q0), .z(z0), .one(o0));
  sub s1 (.clk, .rst_n, .en(tied1), .d, .q(q1), .z(z1), .one(o1));
  always #5 clk = ~clk;
  initial begin
    #12 rst_n = 1;
  end
  always @(posedge clk) begin
    d   <= d + 8'd3;
    cnt <= cnt + 8'd1;
  end
  initial begin
    #200;
    $display("%h %h %h %h %h %h %h", q0, z0, o0, q1, z1, o1, cnt);
    $finish;
  end
endmodule
