// lane v8-xpers: the entry test of a unit that reads several four-state variables is one masked load of the bitmap word, not one masked
// byte load per variable. Eight inputs with X, Z and known values in turn; the result must stay what the interpreter computes.
module top;
  logic clk = 0;
  logic [7:0] a, b, c, d, e, f, g, h;
  logic [7:0] y, z;
  logic [3:0] n = 0;
  always_comb y = a ^ b ^ c ^ d ^ e ^ f ^ g ^ h;
  always_comb z = y & {8{clk}};
  always #5 clk = ~clk;
  always @(posedge clk) begin
    n <= n + 4'd1;
    case (n)
      4'd0: begin a <= 8'h01; b <= 8'h02; c <= 8'h04; d <= 8'h08; e <= 8'h10; f <= 8'h20; g <= 8'h40; h <= 8'h80; end
      4'd2: e <= 8'hxx;
      4'd3: e <= 8'h11;
      4'd4: h <= 8'hzz;
      4'd5: h <= 8'h81;
      4'd6: begin a <= 8'h0x; g <= 8'h4z; end
      4'd8: begin a <= 8'h02; g <= 8'h41; end
      default: ;
    endcase
    $display("n=%0d y=%b z=%b", n, y, z);
  end
  initial begin
    #200;
    $finish;
  end
endmodule
