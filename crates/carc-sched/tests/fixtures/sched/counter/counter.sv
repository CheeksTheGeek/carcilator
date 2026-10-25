module counter(input clk, input rst_n, input en, output reg [7:0] q, output ovf);
  logic [7:0] nxt;
  always_comb nxt = q + 8'd1;
  always_ff @(posedge clk or negedge rst_n)
    if (!rst_n) q <= 8'd0;
    else if (en) q <= nxt;
  assign ovf = (q == 8'hff);
endmodule
