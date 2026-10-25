module counter(input logic clk, input logic rst_n, input logic en, output logic [7:0] q, output logic ovf);
  logic [7:0] nxt;
  always_comb nxt = q + 8'd1;
  always_ff @(posedge clk or negedge rst_n) if(!rst_n) q <= 0; else if(en) q <= nxt;
  assign ovf = (q == 8'hff);
endmodule
