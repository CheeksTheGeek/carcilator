module premit(input logic clk, input logic [127:0] a, input logic [127:0] b,
              input logic [5:0] sh, input logic sel, input logic signed [15:0] s,
              output logic [127:0] q, output logic [299:0] big, output logic [15:0] r,
              output logic [31:0] n);
  logic [127:0] t;
  string str;
  always_ff @(posedge clk) begin
    // wide Cond as rhs of simple assign and nested in an expression
    q <= sel ? a + b : a ^ b;
    t = (sel ? a : b) + {4{32'hdeadbeef}};
    // 300-bit constant goes to the constant pool
    big <= {a, b, 44'h123456789ab} ^ 300'hfedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210fedcba98765432;
    // variable shift on narrow value (needs Ovr), oversized constant shifts
    n <= (n << sh) ^ (n >> 40) ^ (n << 3);
    r <= (s >>> 20) ^ (s >>> sh);
    str = $sformatf("%0d", n);
    $display("n=%0d %s", n, str);
    $display("t=%h", t);
    $write("x");
  end
endmodule
