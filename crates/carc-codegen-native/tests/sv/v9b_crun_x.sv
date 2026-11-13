// v9-bench trick 3 probe: the four-state clocked-unit wrapper (`crun`/`ccm`) around X-free flops in a design that holds X elsewhere.
// 300 enable flops whose cones never touch the X (`u` is never written, `ux` reads it); at the LRM default every output of every
// clocked unit is saved, tested for X (`xl`, `xld`) before and after the unit runs and compared plane by plane (E902: crun
// +98 G, EH1 default +296 G, EH1 hiperf +168 G over --two-state).
module tb;
  reg clk = 0;
  always #1 clk = ~clk;
  reg [7:0] u;            // never written
  reg ux = 0;
  reg [31:0] cnt = 0;
  always @(posedge clk) begin cnt <= cnt + 32'd1; ux <= u[0] & cnt[0]; end
  generate for (genvar i = 0; i < 300; i++) begin : g
    reg [15:0] r = 0;
    reg [3:0] s = 0;
    always @(posedge clk) begin
      if (cnt[3:0] == 4'(i)) r <= r + 16'd1;
      s <= {s[2:0], r[0]};
    end
  end endgenerate
  initial begin
    #1000000;
    $display("done %0d %0d", cnt, g[7].r);
    $finish;
  end
endmodule
