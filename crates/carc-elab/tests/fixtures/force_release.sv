// force/release and procedural assign/deassign.
module t;
  reg [7:0] r;
  wire [7:0] w = 8'h11;
  reg [7:0] q;
  initial begin
    r = 8'h01;
    force r = 8'h55;
    $display("r=%h", r);
    r = 8'h02;
    $display("r=%h", r);
    release r;
    $display("r=%h", r);
    r = 8'h03;
    $display("r=%h", r);
    force w = 8'h99;
    #1 $display("w=%h", w);
    release w;
    #1 $display("w=%h", w);
    assign q = 8'hAB;
    $display("q=%h", q);
    deassign q;
    $display("q=%h", q);
    $finish;
  end
endmodule
