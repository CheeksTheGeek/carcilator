// An edge term on a select of a four-state variable that is wider than 64 bits (PeakRDL register blocks:
// `always_ff @(posedge clk or negedge hwif_in.reset_b)`, `hwif_in` a packed struct of thousands of bits)
// samples the four-state value of the selected bit: 0 -> X/Z/1 and X/Z -> 1 are positive edges, 1 -> X/Z/0
// and X/Z -> 0 negative ones (LRM 9.4.2, table 9-2). The variable stays a native two-plane field, so the
// logic around it stays static; before, an edge on a select removed the variable from the native fields.
module t;
  logic clk = 0;
  always #5 clk = ~clk;
  logic rst_b;
  logic tick;
  logic [299:0] hw;
  logic [7:0] q, r, n;
  logic [3:0] cnt;
  always_comb hw[3] = rst_b;
  always_comb hw[100] = q[0];
  always_comb hw[299:292] = q ^ 8'h5a;
  always_comb hw[200 +: 8] = r;
  always_ff @(posedge clk or negedge hw[3]) begin
    if (!hw[3]) q <= 8'h00;
    else q <= q + 8'd1;
  end
  always_ff @(posedge hw[100] or negedge hw[3]) begin
    if (!hw[3]) r <= 8'h00;
    else r <= r + 8'd3;
  end
  always @(negedge hw[100]) n <= n + 8'd1;
  always @(posedge hw[3]) cnt <= cnt + 4'd1;
  initial begin
    q = 8'h00;
    r = 8'h00;
    n = 8'h00;
    cnt = 4'h0;
    rst_b = 1'bx;
    #12 rst_b = 1'b0;
    #7 rst_b = 1'b1;
    #42 rst_b = 1'bz;
    #11 rst_b = 1'b1;
    #23 rst_b = 1'b0;
    #14 rst_b = 1'bx;
    #9 rst_b = 1'b1;
    #60 $finish;
  end
  always @(posedge clk) $display("t=%0t rst_b=%b q=%h r=%h n=%h cnt=%h hw100=%b hw3=%b", $time, rst_b, q, r, n, cnt, hw[100], hw[3]);
endmodule
