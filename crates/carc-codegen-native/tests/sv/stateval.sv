// Flops that read each other (every one runs on every edge) in a design whose `initial` block
// writes them once: after the block only `clk` is stored to by event-driven code.
module tb;
  reg clk;
  reg [31:0] a, b, c, d;
  integer cycle;
  initial begin clk = 0; cycle = 0; a = 32'h1234; b = 32'h5678; c = 32'h9abc; d = 32'hdef0; end
  always #5 clk = ~clk;
  always @(posedge clk) a <= (b ^ c) + a;
  always @(posedge clk) b <= (c & d) | (b >> 1);
  always @(posedge clk) c <= ~(d | a) + 32'd1;
  always @(posedge clk) d <= (a == b) ? d : (a + d);
  always @(posedge clk) cycle <= cycle + 1;
  always @(posedge clk) if (cycle == 40) begin
    $display("a=%h b=%h c=%h d=%h", a, b, c, d);
    $finish;
  end
endmodule
