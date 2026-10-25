// Part-select bounds in an explicit sensitivity list.
module ev;
  localparam W = 4;
  reg [7:0] x = 0;
  reg [7:0] y = 0;
  reg [1:0] z = 0;
  integer n = 0;
  always @(x[W-1:1]) n = n + 1;
  always @(y[W-1 -: 2]) n = n + 10;
  always @(posedge z[W-3]) n = n + 100;
  initial begin
    #1 x = 8'h02;
    #1 x = 8'h10;
    #1 y = 8'h04;
    #1 y = 8'h20;
    #1 z = 2'b10;
    #1 $display("n=%0d", n);
    $finish;
  end
endmodule
