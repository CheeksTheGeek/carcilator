module deepp(input logic clk, input logic [31:0] a, input logic [31:0] b, input logic [31:0] c,
            output logic [31:0] y);
  logic [31:0] r;
  always_ff @(posedge clk)
    r <= ((((((a + b) ^ (b - c)) | (c & a)) + ((a ^ b) - (b | c))) ^ (((a + c) & b) | (a - b)))
          + ((((c + a) ^ (a - b)) | (b & c)) + ((c ^ a) - (a | b))));
  assign y = r;
endmodule
