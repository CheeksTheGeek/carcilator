// Logic nothing observes: unread child outputs, an unread chain, a copy of the clock.
module leaf(input logic clk_in, input logic [7:0] x, output logic clk_out,
            output logic [7:0] y, output logic [7:0] dead_y);
  assign clk_out = clk_in;
  assign y = x + 8'd1;
  assign dead_y = y ^ 8'hff;
endmodule

module dead_logic;
  logic clk = 0;
  logic [7:0] cnt = 0;
  wire cko;
  wire [7:0] y, dy;
  leaf u (.clk_in(clk), .x(cnt), .clk_out(cko), .y(y), .dead_y(dy));
  wire [7:0] unused1 = cnt + 8'd3;
  wire [7:0] unused2 = unused1 << 1;
  wire [7:0] unused3 = unused2 ^ cnt;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    cnt <= cnt + 1;
    $display("cnt=%0d y=%0d", cnt, y);
    if (cnt == 20) $finish;
  end
endmodule
