// A zero-count replication inside a concatenation is void and contributes nothing (LRM 11.4.12.1).
module concat_zero_repl #(
    parameter W = 1,
    parameter B = W - 1
);
  logic        a = 1'b1;
  logic [3:0]  c = 4'h5;
  logic [W-1:0] x;
  logic [4:0]  y;
  logic [W-1:0] z;
  always_comb begin
    x = {a, {B{1'b0}}};
    y = {c, {B{a}}, a};
    z = a ? {1'b1, {B{1'b0}}} : {W{1'b0}};
  end
  initial begin
    #1;
    $display("x=%b y=%b z=%b", x, y, z);
    $finish;
  end
endmodule
