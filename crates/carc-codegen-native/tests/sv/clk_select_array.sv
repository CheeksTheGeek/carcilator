// Clocked blocks whose event is a bit of a comb-driven clock vector (`posedge gclk[i]`,
// `negedge rst_b`), the PLIC claim registers of the XuanTie C906: flop arrays written by
// non-blocking assignments, read by combinational logic. Everything is static.
module tb;
  localparam N = 4;
  reg clk = 0;
  reg rst_b = 0;
  reg [N-1:0] en = 0;
  reg [3:0] sel = 0;
  reg [7:0] din = 0;
  wire [N-1:0] gclk = {N{clk}} & en;
  reg [7:0] claim [N-1:0];
  wire [N-1:0] hit;
  wire [7:0] rd = claim[sel[1:0]];
  wire [N-1:0] eq;
  reg [15:0] acc = 0;
  integer t;
  always #5 clk = ~clk;
  genvar i;
  generate for (i = 0; i < N; i = i + 1) begin : g
    always @(posedge gclk[i] or negedge rst_b)
      if (!rst_b) claim[i] <= 8'h00;
      else if (din[i]) claim[i] <= claim[i] ^ din;
      else claim[i] <= din + i[7:0];
    assign eq[i] = claim[i] == rd;
    reg h = 0;
    always @(posedge gclk[i]) h <= ~h;
    assign hit[i] = h;
  end endgenerate
  always @(posedge clk) acc <= acc + {8'h0, rd} + {12'h0, eq};
  initial begin
    #12 rst_b = 1;
    for (t = 0; t < 60; t = t + 1) begin
      @(negedge clk);
      en = t[5:2] ^ 4'hA; din = t[7:0] * 8'd37 + 8'd5; sel = t[3:0];
      if (t == 41) rst_b = 0;
      if (t == 44) rst_b = 1;
      #1 $display("t=%0d rd=%h eq=%b hit=%b acc=%h", t, rd, eq, hit, acc);
    end
    $finish;
  end
endmodule
