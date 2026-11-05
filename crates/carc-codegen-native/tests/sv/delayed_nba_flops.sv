// Flops with an intra-assignment delay (`q <= #d dnxt`, HummingbirdV2-E203's RTLMETER_FF_DELAY):
// the value is sampled at the edge, the update lands `d` time units later in the NBA region. The
// shapes: async reset + load enable, no reset, a wide register, a 1-bit flop, a delay as long as
// the half period (the landing coincides with the next edge: the next edge must read the OLD value
// and an immediate reset NBA queued later must win), a delay longer than a period (updates
// pending at once), and a part select. Combinational readers, flops reading flops and an
// independent undelayed flop observe the landing times.
module dly_dff #(parameter DW = 8, parameter D = 1) (
  input clk, input rst_n, input lden, input [DW-1:0] dnxt, output [DW-1:0] qout);
  reg [DW-1:0] q;
  always @(posedge clk or negedge rst_n) begin
    if (!rst_n) q <= {DW{1'b0}};
    else if (lden) q <= #D dnxt;
  end
  assign qout = q;
endmodule

module dly_plain #(parameter DW = 8, parameter D = 1) (
  input clk, input [DW-1:0] dnxt, output [DW-1:0] qout);
  reg [DW-1:0] q = 0;
  always @(posedge clk) q <= #D dnxt;
  assign qout = q;
endmodule

module top;
  logic clk = 0;
  always #2 clk = ~clk;
  logic rst_n = 0;
  logic [7:0] cnt = 0;
  logic [7:0] a, b, c, e;
  logic [0:0] f;
  logic [129:0] wd;
  logic [15:0] g;
  logic lden;
  always @(posedge clk) begin cnt <= cnt + 1; lden <= cnt[1]; end
  dly_dff  #(.DW(8), .D(1)) ua (.clk(clk), .rst_n(rst_n), .lden(lden), .dnxt(cnt + 8'd3), .qout(a));
  dly_plain #(.DW(8), .D(1)) ub (.clk(clk), .dnxt(a ^ cnt), .qout(b));
  dly_dff  #(.DW(8), .D(2)) uc (.clk(clk), .rst_n(rst_n), .lden(1'b1), .dnxt(b + 8'd1), .qout(c));
  dly_plain #(.DW(8), .D(5)) ue (.clk(clk), .dnxt(cnt), .qout(e));
  dly_dff  #(.DW(1), .D(1)) uf (.clk(clk), .rst_n(rst_n), .lden(1'b1), .dnxt(~f), .qout(f));
  dly_dff  #(.DW(130), .D(1)) uw (.clk(clk), .rst_n(rst_n), .lden(1'b1), .dnxt({wd[128:0], ~wd[129]}), .qout(wd));
  reg [15:0] gq = 16'h1234;
  always @(posedge clk) gq[11:4] <= #1 cnt;
  assign g = gq;
  // a variable with a delayed writer and a second (undelayed) writer in another unit: the second
  // writer must stay ordered with the landing by creation order
  logic [7:0] m = 0;
  always @(posedge clk) m <= #1 cnt;
  always @(negedge clk) m <= m + 8'd10;
  // a delayed counter that reads itself (its own landing is the input of its next run) and one
  // whose enable is held for several edges (unchanged inputs: the unit may be skipped)
  logic [7:0] k = 0, h = 0;
  always @(posedge clk) k <= #1 k + 8'd1;
  always @(posedge clk) if (cnt[2]) h <= #3 cnt;
  wire [7:0] sum = a + b + c + m + k + h;
  logic [7:0] snap;
  always @(posedge clk) snap <= sum;
  initial begin
    #9 rst_n = 1;
    #50 rst_n = 0;      // async reset while updates are pending
    #5 rst_n = 1;
    #3 rst_n = 0;       // reset exactly 1 after an edge: lands with a delayed update
    #1 rst_n = 1;
    #200;
    $display("a=%h b=%h c=%h e=%h f=%b wd=%h g=%h m=%h k=%h h=%h snap=%h cnt=%h", a, b, c, e, f, wd, g, m, k, h, snap, cnt);
    $finish;
  end
  always @(a or b or c or e or f or g or m) $display("%0t a=%h b=%h c=%h e=%h f=%b g=%h m=%h", $time, a, b, c, e, f, g, m);
endmodule
