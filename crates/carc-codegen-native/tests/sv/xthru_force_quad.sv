// A `force` of a four-state variable (the testbench of Caliptra forces members of the register blocks'
// `hwif_in`) keeps the variable a native two-plane field with a force mask: the forced bits (value and
// unknown plane, also X and Z) survive every store of the logic that drives it, blocking or non-blocking,
// and a release lets the driven value come back at the driver's next store (LRM 10.6.2; the testbench stores the driver's input in the step of the release). The logic that
// reads the variable stays static. A variable up to 64 bits, one above it, a part select and an X value.
module t;
  logic clk = 0;
  always #5 clk = ~clk;
  logic [7:0] drv;
  logic [7:0] a, cnt, ra, rb;
  logic [99:0] w, rw;
  logic [15:0] acc;
  always_comb a = drv + 8'd1;
  always_comb w = {drv, drv, drv, drv, drv, drv, drv, drv, drv, drv, drv, drv, drv[3:0]};
  always_comb ra = a ^ 8'h55;
  always_comb rw = w ^ {w[49:0], w[99:50]};
  always @(posedge clk) begin
    cnt <= cnt + 8'd1;
    acc <= acc + ra + rw[7:0] + cnt;
    rb <= a;
  end
  initial begin
    drv = 8'd0;
    cnt = 8'd0;
    acc = 16'd0;
    #3 force a = 8'h3c;
    #10 drv = 8'd5;
    #10 force w[55:40] = 16'hbeef;
    #10 drv = 8'd9;
    force cnt[3:0] = 4'd5;
    #10 force a[3:0] = 4'bx;
    #10 drv = 8'd13;
    // a release and the next store of the driver in one step: the driven value comes back
    #10 release a;
    drv = 8'd3;
    force w[99:90] = 10'bz;
    #10 release w[55:40];
    release cnt;
    drv = 8'd4;
    #10 force w = 100'h123456789abcdef0123456789;
    #10 drv = 8'd6;
    #10 release w;
    drv = 8'd7;
    #20 $finish;
  end
  always @(posedge clk) $display("t=%0t drv=%h a=%b cnt=%h ra=%b rb=%b w=%h rw=%h acc=%h", $time, drv, a, cnt, ra, rb, w, rw, acc);
endmodule
